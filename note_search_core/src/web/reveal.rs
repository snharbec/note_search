//! Shows a file in the file manager of the computer the server runs on.

use super::{preferences::is_local, preview};
use crate::database_service::DatabaseService;
use crate::sources::filter_sql;
use axum::{
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::Value;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct File {
    filename: String,
}

/// Taking the body as `Json` keeps other sites out: browsers ask before
/// sending that type.
pub async fn handler(
    State(db): State<Arc<DatabaseService>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(file): Json<File>,
) -> Result<StatusCode, (StatusCode, String)> {
    if !is_local(client, &headers) {
        return Err((
            StatusCode::FORBIDDEN,
            "Folders can only be opened on the computer the server runs on (http://localhost)".to_string(),
        ));
    }
    super::blocking(move || {
        let error = |e: String| (StatusCode::INTERNAL_SERVER_ERROR, e);
        let path = locate(&db, &file.filename)
            .map_err(|e| error(format!("Database error: {e}")))?
            .filter(|path| path.exists())
            .ok_or((StatusCode::NOT_FOUND, "The file is no longer there".to_string()))?;
        let status = command(&path).status().map_err(|e| error(e.to_string()))?;
        if !status.success() {
            return Err(error("The folder could not be opened".to_string()));
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// The file of an entry in the served sources, or the document a note was
/// converted from. Nothing else on this computer can be asked for.
fn locate(db: &DatabaseService, filename: &str) -> rusqlite::Result<Option<PathBuf>> {
    let fields: Option<Option<String>> = db
        .connect()?
        .query_row(
            &format!(
                "SELECT header_fields FROM markdown_data WHERE filename = ?1 AND {}",
                filter_sql("filename", &db.sources)
            ),
            [filename],
            |row| row.get(0),
        )
        .optional()?;
    Ok(fields.map(|fields| {
        let fields: Value = fields
            .and_then(|f| serde_json::from_str(&f).ok())
            .unwrap_or_default();
        preview::original(filename, &fields).unwrap_or_else(|| {
            let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string());
            Path::new(&note_dir).join(filename)
        })
    }))
}

/// Finder selects the file; elsewhere only its folder can be opened.
fn command(path: &Path) -> Command {
    if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg("-R").arg(path);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_locate_only_finds_served_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::markdown_parser::init_database_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO markdown_data (filename, source) VALUES ('/jira/ENG-1.md', 'jira');",
        )
        .unwrap();
        let db = DatabaseService::new(path.to_str().unwrap());
        let found = |db: &DatabaseService, name: &str| locate(db, name).unwrap();
        assert_eq!(found(&db, "/jira/ENG-1.md"), Some("/jira/ENG-1.md".into()));
        assert_eq!(found(&db, "/etc/passwd"), None);
        let other = db.with_sources(&["notes".to_string()]);
        assert_eq!(found(&other, "/jira/ENG-1.md"), None);
    }
}
