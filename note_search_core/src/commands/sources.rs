use crate::sources::Source;
use std::path::Path;
use std::process;

/// Print every data source as `name<TAB>directory<TAB>note count`, and
/// whether it is searched only if it is named. Sources that only exist in the
/// database (removed from the config) are listed too, since their notes still
/// show up in searches.
pub fn handle_sources(database: &str, configured: &[Source]) {
    let (counts, opt_in) = match counts_and_opt_in(Path::new(database)) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("Error reading data sources: {}", e);
            process::exit(1);
        }
    };
    let note = |opt_in| if opt_in { " (searched only with --source)" } else { "" };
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
            "{}\t{}{}\t{} notes{}",
            source.name,
            source.dir.display(),
            missing,
            count,
            note(source.mail)
        );
    }
    for (name, count) in counts {
        if !configured.iter().any(|s| s.name == name) {
            println!("{}\t(not configured)\t{} notes{}", name, count, note(opt_in.contains(&name)));
        }
    }
}

type Counts = Vec<(String, i64)>;

/// The number of notes of each source, and the names of the opt-in sources.
pub(crate) fn counts_and_opt_in(db_path: &Path) -> Result<(Counts, Vec<String>), Box<dyn std::error::Error>> {
    if !db_path.exists() {
        return Ok(Default::default());
    }
    let conn = crate::commands::open_db_with_schema(db_path)?;
    let mut stmt =
        conn.prepare("SELECT source, COUNT(*) FROM markdown_data GROUP BY source ORDER BY source")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((rows.collect::<rusqlite::Result<_>>()?, crate::sources::opt_in(&conn)?))
}
