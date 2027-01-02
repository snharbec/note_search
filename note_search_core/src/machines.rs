//! Notes that are written on several computers and kept in step by a program
//! like Syncthing: daily notes per machine, and copies made after a conflict.

use crate::commands::mapping::config_path;
use crate::sources::{filter_sql, Source};
use regex::Regex;
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// This computer's name for daily notes, `name` in the config's `[Machine]`
/// section. `None`: its daily notes are named by the day alone.
pub fn machine_name() -> Result<Option<String>, String> {
    parse_machine_name(&std::fs::read_to_string(config_path()).unwrap_or_default())
}

fn parse_machine_name(config: &str) -> Result<Option<String>, String> {
    let mut section = "";
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
        } else if let ("[Machine]", Some(("name", name))) =
            (section, line.split_once('=').map(|(key, value)| (key.trim(), value.trim())))
        {
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(format!(
                    "Invalid name '{name}' in [Machine]: use letters, digits, '-' and '_'"
                ));
            }
            return Ok(Some(name.to_string()).filter(|name| !name.is_empty()));
        }
    }
    Ok(None)
}

/// File name of the daily note for `date` on the computer `machine`.
pub fn day_file_name(date: &str, machine: Option<&str>) -> String {
    match machine {
        Some(machine) => format!("{date}-{machine}.md"),
        None => format!("{date}.md"),
    }
}

static DAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:.*/)?daily/(?:.*/)?(\d{4}-\d{2}-\d{2})(?:-[^/]*)?\.md$").unwrap()
});

/// The day of a daily note.
fn day_of(filename: &str) -> Option<&str> {
    Some(DAY.captures(filename)?.get(1)?.as_str())
}

/// The daily notes for `date`: the one without a machine's name first, then
/// `machine`'s.
pub fn day_notes(
    conn: &Connection,
    date: &str,
    machine: Option<&str>,
    sources: &[String],
) -> rusqlite::Result<Vec<String>> {
    let mut notes: Vec<String> = conn
        .prepare(&format!(
            "SELECT filename FROM markdown_data WHERE filename GLOB '*daily/*' || ?1 || '*.md' AND {}",
            filter_sql("filename", sources)
        ))?
        .query_map([date], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    notes.retain(|name| day_of(name) == Some(date));
    let own = day_file_name(date, machine);
    notes.sort_by_key(|name| {
        let file = name.rsplit('/').next().unwrap_or(name);
        (file != day_file_name(date, None), file != own, name.clone())
    });
    Ok(notes)
}

/// The other daily notes for the day of `filename`; none if it isn't one.
pub fn same_day(
    conn: &Connection,
    filename: &str,
    sources: &[String],
) -> rusqlite::Result<Vec<String>> {
    let Some(date) = day_of(filename) else {
        return Ok(Vec::new());
    };
    let mut notes = day_notes(conn, date, None, sources)?;
    // Another source may have daily notes of its own.
    let folder = Path::new(filename).parent();
    notes.retain(|name| name != filename && Path::new(name).parent() == folder);
    Ok(notes)
}

/// The name of the file that `name` is a copy of, if Syncthing made it
/// because the file was changed on two computers.
fn conflict_of(name: &str) -> Option<String> {
    static COPY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\.sync-conflict-\d{8}-\d{6}(?:-[A-Z0-9]{7})?").unwrap());
    let found = COPY.find(name)?;
    Some(format!("{}{}", &name[..found.start()], &name[found.end()..]))
}

/// Whether the file at `path` below `root` is no note or document of its own:
/// in a hidden directory like `.git` or `.stversions`, or a conflict's copy.
pub fn is_left_out(path: &Path, root: &Path) -> bool {
    let hidden = path
        .parent()
        .and_then(|dir| dir.strip_prefix(root).ok())
        .is_some_and(|dir| dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')));
    hidden || path.file_name().is_some_and(|name| conflict_of(&name.to_string_lossy()).is_some())
}

/// A copy made after a conflict. Names are as in `markdown_data.filename`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    pub copy: String,
    /// The file it is a copy of; it may have been deleted.
    pub original: String,
    pub source: String,
    /// When the copy was last changed.
    pub modified: u64,
    #[serde(skip)]
    pub copy_path: PathBuf,
    #[serde(skip)]
    pub original_path: PathBuf,
}

/// The copies in `sources`, the newest first. Not those of source code, which
/// has its own ways, nor of mail.
pub fn conflicts(sources: &[Source]) -> Vec<Conflict> {
    let mut found = Vec::new();
    for source in sources.iter().filter(|s| !s.code && !s.mail) {
        let files = walkdir::WalkDir::new(&source.dir)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file());
        for file in files {
            let Some(name) = conflict_of(&file.file_name().to_string_lossy()) else {
                continue;
            };
            let original_path = file.path().with_file_name(name);
            let stored = |path: &Path| {
                let relative = path.strip_prefix(&source.dir).unwrap_or(path);
                source.stored_filename(&relative.to_string_lossy())
            };
            let modified = file.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(SystemTime::now());
            found.push(Conflict {
                copy: stored(file.path()),
                original: stored(&original_path),
                source: source.name.clone(),
                modified: modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                copy_path: file.path().to_path_buf(),
                original_path,
            });
        }
    }
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.copy.cmp(&b.copy)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_machine_name() {
        let name = |config: &str| parse_machine_name(config);
        assert_eq!(name(""), Ok(None));
        assert_eq!(name("[Mapping]\nname=people\n"), Ok(None));
        assert_eq!(name("[Machine]\n; name = old\nname = laptop\n[Tags]\nname=x"), Ok(Some("laptop".into())));
        assert_eq!(name("[Machine]\nname=\n"), Ok(None));
        assert!(name("[Machine]\nname=../x\n").is_err());
        assert_eq!(day_file_name("2026-12-20", None), "2026-12-20.md");
        assert_eq!(day_file_name("2026-12-20", Some("laptop")), "2026-12-20-laptop.md");
    }

    #[test]
    fn test_day_notes() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("db")).unwrap();
        crate::markdown_parser::init_database_schema(&conn).unwrap();
        for name in [
            "daily/2026/Dec/2026-12-20-desktop.md", "daily/2026/Dec/2026-12-20-laptop.md",
            "daily/2026/Dec/2026-12-20.md", "daily/2026/Dec/2026-12-21-laptop.md",
            "daily/2026/Dec/images/2026-12-20-1.png", "project/2026-12-20-plan.md",
            "daily/2026-12-20-trip/list.md", "/other/daily/2026-12-20.md",
        ] {
            let source = if name.starts_with('/') { "other" } else { "notes" };
            conn.execute("INSERT INTO markdown_data (filename, source) VALUES (?1, ?2)", [name, source]).unwrap();
        }
        let notes = &["notes".to_string()];
        let short = |names: Vec<String>| -> Vec<String> {
            names.iter().map(|n| n.rsplit('/').next().unwrap().trim_end_matches(".md").to_string()).collect()
        };
        assert_eq!(
            short(day_notes(&conn, "2026-12-20", Some("laptop"), notes).unwrap()),
            ["2026-12-20", "2026-12-20-laptop", "2026-12-20-desktop"]
        );
        assert_eq!(
            short(same_day(&conn, "daily/2026/Dec/2026-12-20-laptop.md", &[]).unwrap()),
            ["2026-12-20", "2026-12-20-desktop"]
        );
        for alone in ["daily/2026/Dec/2026-12-21-laptop.md", "project/2026-12-20-plan.md", "/other/daily/2026-12-20.md"] {
            assert!(same_day(&conn, alone, &[]).unwrap().is_empty(), "{alone}");
        }
    }

    #[test]
    fn test_conflicts() {
        let copy = "a.sync-conflict-20261229-101112-ABCDEF7.md";
        assert_eq!(conflict_of(copy).as_deref(), Some("a.md"));
        assert_eq!(conflict_of("a.sync-conflict-20261229-101112.md").as_deref(), Some("a.md"));
        assert_eq!(conflict_of("about.sync-conflict-files.md"), None);

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join(".stversions")).unwrap();
        for name in ["a.md", "sub/b.md", ".stversions/a.md"] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        std::fs::write(root.join("sub").join(copy), "x").unwrap();
        std::fs::write(root.join(".stversions").join(copy), "x").unwrap();

        assert!(!is_left_out(&root.join("sub/b.md"), root));
        assert!(is_left_out(&root.join(".stversions/a.md"), root));
        assert!(is_left_out(&root.join("sub").join(copy), root));
        // The source itself may be in a hidden directory.
        assert!(!is_left_out(&root.join(".stversions/a.md"), &root.join(".stversions")));

        let found = conflicts(&[Source::notes(root)]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].copy.as_str(), found[0].original.as_str()), (&*format!("sub/{copy}"), "sub/a.md"));
        let found = conflicts(&[Source::new("x", root)]);
        assert_eq!(found[0].original, root.join("sub/a.md").to_string_lossy());
        assert!(conflicts(&[Source::code("x", root)]).is_empty());
    }
}
