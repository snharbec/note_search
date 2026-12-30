//! Finds the file that a link in a note leads to.

use crate::commands::info::resolve_link;
use crate::database_service::DatabaseService;
use crate::sources::filter_sql;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
pub struct LinkParams {
    /// The file with the link.
    from: String,
    link: String,
}

pub async fn handler(
    State(db): State<Arc<DatabaseService>>,
    Query(params): Query<LinkParams>,
) -> Result<Json<Value>, (StatusCode, String)> {
    super::blocking(move || {
        let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string());
        target(&db, Path::new(&note_dir), &params.from, &params.link)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))?
            .map(|filename| Json(json!({ "filename": filename })))
            .ok_or((StatusCode::NOT_FOUND, format!("There is no note “{}”", params.link)))
    })
    .await
}

/// A path from the folder of `from`, otherwise the name or alias of a note.
fn target(
    db: &DatabaseService,
    note_dir: &Path,
    from: &str,
    link: &str,
) -> rusqlite::Result<Option<String>> {
    let link = link.split('#').next().unwrap_or_default().trim();
    if link.is_empty() {
        return Ok(None);
    }
    let conn = db.connect()?;
    let path = without_dots(&Path::new(from).parent().unwrap_or(Path::new("")).join(link));
    // Notes are stored relative to their folder.
    let path = path.strip_prefix(note_dir).unwrap_or(&path).to_string_lossy().to_string();
    let found = conn
        .query_row(
            &format!(
                "SELECT filename FROM markdown_data WHERE filename IN (?1, ?1 || '.md') AND {}
                 ORDER BY length(filename) LIMIT 1",
                filter_sql("filename", &db.sources)
            ),
            [path],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.or_else(|| resolve_link(&conn, link, &db.sources)))
}

fn without_dots(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            part => result.push(part),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::markdown_parser::init_database_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO markdown_data (filename, source) VALUES
               ('daily/2026-12-28.md', 'notes'), ('daily/2026-12-21.md', 'notes'),
               ('daily/2026-12-24-laptop.md', 'notes'),
               ('person/Jürgen_Haas.md', 'notes'), ('a/plan.md', 'notes'), ('a/b/plan.md', 'notes'),
               ('/jira/ENG-1.md', 'jira');
             INSERT INTO note_aliases VALUES ('person/Jürgen_Haas.md', 'JH');",
        )
        .unwrap();
        let db = DatabaseService::new(path.to_str().unwrap());
        let find = |db: &DatabaseService, from: &str, link: &str| {
            target(db, Path::new("/notes"), from, link).unwrap().unwrap_or_default()
        };
        for (from, link, expected) in [
            ("daily/2026-12-28.md", "2026-12-21", "daily/2026-12-21.md"),
            ("daily/2026-12-28.md", "2026-12-24", "daily/2026-12-24-laptop.md"),
            ("daily/2026-12-28.md", "2026-12-23", ""),
            ("daily/2026-12-28.md", "../a/plan.md", "a/plan.md"),
            ("daily/2026-12-28.md", "/notes/a/plan.md#goals", "a/plan.md"),
            ("daily/2026-12-28.md", "jürgen haas", "person/Jürgen_Haas.md"),
            ("/jira/ENG-1.md", "jh", "person/Jürgen_Haas.md"),
            ("a/b/x.md", "plan", "a/b/plan.md"),
            ("daily/2026-12-28.md", "plan", "a/plan.md"),
            ("a/plan.md", "eng-1", "/jira/ENG-1.md"),
            ("a/plan.md", "nowhere", ""),
            ("a/plan.md", "#top", ""),
        ] {
            assert_eq!(find(&db, from, link), expected, "{from} {link}");
        }
        // Only what the server offers.
        let jira = db.with_sources(&["jira".to_string()]);
        assert_eq!(find(&jira, "/jira/ENG-1.md", "plan"), "");
    }
}
