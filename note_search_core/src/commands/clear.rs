use std::io::{self, Write};
use std::path::Path;
use std::process;

pub fn handle_clear(database: &str, sources: &[String], yes: bool) {
    let db_path = Path::new(database);

    crate::commands::require_db_exists(db_path, database);

    let what = if sources.is_empty() {
        "all data".to_string()
    } else {
        format!("the notes of source {}", sources.join(", "))
    };

    // Confirm unless --yes flag is provided
    if !yes {
        print!(
            "Are you sure you want to clear {} from '{}'? [y/N]: ",
            what, database
        );
        io::stdout().flush().unwrap();

        let mut input = String::new();
        io::stdin().read_line(&mut input).unwrap();

        let input = input.trim().to_lowercase();
        if input != "y" && input != "yes" {
            println!("Clear operation cancelled.");
            return;
        }
    }

    if !sources.is_empty() {
        match clear_sources(db_path, sources) {
            Ok(count) => println!("Cleared {} notes from database '{}'", count, database),
            Err(e) => {
                eprintln!("Error clearing database: {}", e);
                process::exit(1);
            }
        }
        return;
    }

    match clear_database(db_path) {
        Ok(()) => {
            println!("Successfully cleared all data from database '{}'", database);
        }
        Err(e) => {
            eprintln!("Error clearing database: {}", e);
            process::exit(1);
        }
    }
}

pub fn clear_database(db_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use rusqlite::Connection;

    let conn = Connection::open(db_path)?;
    conn.busy_timeout(crate::markdown_parser::BUSY_TIMEOUT)?;

    // Delete all data from both tables
    conn.execute("DELETE FROM todo_entries", [])?;
    conn.execute("DELETE FROM markdown_data", [])?;

    // Vacuum to reclaim space
    conn.execute("VACUUM", [])?;

    Ok(())
}

/// Delete all notes of the named data sources. Returns how many.
pub fn clear_sources(
    db_path: &Path,
    sources: &[String],
) -> Result<usize, Box<dyn std::error::Error>> {
    let mut conn = crate::commands::open_db_with_schema(db_path)?;
    let tx = conn.transaction()?;
    let filenames: Vec<String> = tx
        .prepare(&format!(
            "SELECT filename FROM markdown_data WHERE {}",
            crate::sources::filter_sql("filename", sources)
        ))?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for filename in &filenames {
        crate::markdown_parser::delete_note_rows(&tx, filename)?;
    }
    tx.commit()?;
    Ok(filenames.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown_parser::{write_markdown_data_to_sqlite, Header, MarkdownData};
    use std::collections::HashMap;
    use tempfile::TempDir;

    #[test]
    fn test_clear_database() -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = TempDir::new()?;
        let db_path = temp_dir.path().join("test.db");

        // Insert some dummy data
        let data = MarkdownData {
            filename: "test.md".to_string(),
            created: 1234567890,
            updated: 1234567890,
            title: "Test".to_string(),
            header: Header {
                fields: HashMap::new(),
            },
            todo: vec![],
            link: vec![],
            body: "".to_string(),
            segments: vec![],
            tags: vec![],
        };
        write_markdown_data_to_sqlite(&data, &db_path)?;

        // Verify it exists
        let conn = rusqlite::Connection::open(&db_path)?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM markdown_data", [], |row| row.get(0))?;
        assert_eq!(count, 1);

        // Clear
        clear_database(&db_path)?;

        // Verify it is gone
        let count_after: i64 =
            conn.query_row("SELECT COUNT(*) FROM markdown_data", [], |row| row.get(0))?;
        assert_eq!(count_after, 0);

        Ok(())
    }
}
