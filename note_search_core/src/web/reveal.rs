//! Opens files on the computer the server runs on: in the file manager, their
//! own program or Emacs.

use super::{preferences::is_local, preview};
use crate::database_service::DatabaseService;
use crate::document_parser::{find_program, is_document};
use crate::sources::named_filter_sql;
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
    line: Option<u32>,
}

/// Taking the body as `Json` keeps other sites out: browsers ask before
/// sending that type.
pub async fn handler(
    State(db): State<Arc<DatabaseService>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(file): Json<File>,
) -> Result<StatusCode, Failure> {
    open(db, client, headers, move |db| {
        let path = locate(db, &file.filename, true)?;
        let status = command(&path).status().map_err(|e| failed(e.to_string()))?;
        if !status.success() {
            return Err(failed("The folder could not be opened".to_string()));
        }
        Ok(())
    })
    .await
}

/// Opens a document or image in its own program. Other files are refused, as
/// opening a script could run it.
pub async fn open_handler(
    State(db): State<Arc<DatabaseService>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(file): Json<File>,
) -> Result<StatusCode, Failure> {
    open(db, client, headers, move |db| {
        let path = locate(db, &file.filename, false)?;
        if !is_document(&path) {
            return Err((StatusCode::BAD_REQUEST, "Not a document or image".to_string()));
        }
        let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let status = Command::new(program).arg(&path).status().map_err(|e| failed(e.to_string()))?;
        if !status.success() {
            return Err(failed("The file could not be opened".to_string()));
        }
        Ok(())
    })
    .await
}

/// Opens the file (for a converted note, the note) in the running Emacs.
pub async fn edit_handler(
    State(db): State<Arc<DatabaseService>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(file): Json<File>,
) -> Result<StatusCode, Failure> {
    open(db, client, headers, move |db| {
        let path = locate(db, &file.filename, false)?;
        let program = find_program("emacsclient")
            .ok_or_else(|| failed("emacsclient is not installed".to_string()))?;
        let run = |args: &[&std::ffi::OsStr]| {
            // Gives up after 5 seconds if Emacs is waiting for an answer.
            let output = Command::new(&program)
                .args(["--no-wait", "--timeout=5"])
                .args(args)
                .output()
                .map_err(|e| failed(e.to_string()))?;
            if !output.status.success() {
                let error = String::from_utf8_lossy(&output.stderr);
                return Err(failed(format!(
                    "Emacs doesn't answer. Is its server running (M-x server-start)? {}",
                    error.lines().next().unwrap_or_default()
                )));
            }
            Ok(())
        };
        let line = format!("+{}", file.line.unwrap_or(1));
        run(&[line.as_ref(), path.as_os_str()])?;
        run(&["--eval".as_ref(), "(select-frame-set-input-focus (selected-frame))".as_ref()])
    })
    .await
}

type Failure = (StatusCode, String);

fn failed(message: String) -> Failure {
    (StatusCode::INTERNAL_SERVER_ERROR, message)
}

async fn open(
    db: Arc<DatabaseService>,
    client: SocketAddr,
    headers: HeaderMap,
    work: impl FnOnce(&DatabaseService) -> Result<(), Failure> + Send + 'static,
) -> Result<StatusCode, Failure> {
    if !is_local(client, &headers) {
        return Err((
            StatusCode::FORBIDDEN,
            "Files can only be opened on the computer the server runs on (http://localhost)".to_string(),
        ));
    }
    super::blocking(move || work(&db).map(|()| StatusCode::NO_CONTENT)).await
}

fn locate(db: &DatabaseService, filename: &str, original: bool) -> Result<PathBuf, Failure> {
    // A conflict's copy isn't in the database.
    let copy = || {
        let copies = super::conflicts::all(db).ok()?;
        Some(copies.into_iter().find(|c| c.copy == filename)?.copy_path)
    };
    find(db, filename, original)
        .map_err(|e| failed(format!("Database error: {e}")))?
        .or_else(copy)
        .filter(|path| path.exists())
        .ok_or((StatusCode::NOT_FOUND, "The file is no longer there".to_string()))
}

/// The file of an entry in the served sources or, if `original`, the document
/// a note was converted from. Nothing else on this computer can be asked for.
fn find(db: &DatabaseService, filename: &str, original: bool) -> rusqlite::Result<Option<PathBuf>> {
    let fields: Option<Option<String>> = db
        .connect()?
        .query_row(
            &format!(
                "SELECT header_fields FROM markdown_data WHERE filename = ?1 AND {}",
                named_filter_sql("filename", &db.sources)
            ),
            [filename],
            |row| row.get(0),
        )
        .optional()?;
    Ok(fields.map(|fields| {
        let fields: Value = fields
            .and_then(|f| serde_json::from_str(&f).ok())
            .unwrap_or_default();
        let document = original.then(|| preview::original(filename, &fields)).flatten();
        document.unwrap_or_else(|| {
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
    fn test_find_only_finds_served_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::markdown_parser::init_database_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO markdown_data (filename, source) VALUES ('/jira/ENG-1.md', 'jira');",
        )
        .unwrap();
        let db = DatabaseService::new(path.to_str().unwrap());
        let found = |db: &DatabaseService, name: &str| find(db, name, true).unwrap();
        assert_eq!(found(&db, "/jira/ENG-1.md"), Some("/jira/ENG-1.md".into()));
        assert_eq!(found(&db, "/etc/passwd"), None);
        let other = db.with_sources(&["notes".to_string()]);
        assert_eq!(found(&other, "/jira/ENG-1.md"), None);
    }
}
