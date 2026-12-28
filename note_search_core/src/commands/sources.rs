use crate::sources::Source;
use std::path::Path;
use std::process;

/// Print every data source as `name<TAB>directory<TAB>note count`. Sources
/// that only exist in the database (removed from the config) are listed too,
/// since their notes still show up in searches.
pub fn handle_sources(database: &str, configured: &[Source]) {
    let counts = match note_counts(Path::new(database)) {
        Ok(counts) => counts,
        Err(e) => {
            eprintln!("Error reading data sources: {}", e);
            process::exit(1);
        }
    };
    for source in configured {
        let count = counts
            .iter()
            .find(|(name, _)| *name == source.name)
            .map_or(0, |(_, n)| *n);
        let missing = if source.dir.is_dir() {
            ""
        } else {
            " (directory missing)"
        };
        println!(
            "{}\t{}{}\t{} notes",
            source.name,
            source.dir.display(),
            missing,
            count
        );
    }
    for (name, count) in counts {
        if !configured.iter().any(|s| s.name == name) {
            println!("{}\t(not configured)\t{} notes", name, count);
        }
    }
}

pub(crate) fn note_counts(db_path: &Path) -> Result<Vec<(String, i64)>, Box<dyn std::error::Error>> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = crate::commands::open_db_with_schema(db_path)?;
    let mut stmt =
        conn.prepare("SELECT source, COUNT(*) FROM markdown_data GROUP BY source ORDER BY source")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
