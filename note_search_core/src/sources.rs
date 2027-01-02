//! Data sources: the directories whose markdown files and documents
//! are indexed.
//!
//! `NOTE_SEARCH_DIR` is the built-in source `notes`. Others come from the
//! `[Sources]` section of the config file (`jira=~/Documents/jira`), and
//! from `[Code]` for directories with source code and `[Mail]` for mailboxes.
//! All of them share one database; `markdown_data.source` says which one a
//! note belongs to. Mail is only searched if its source is named.

use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Name of the source for `NOTE_SEARCH_DIR`.
pub const DEFAULT_SOURCE: &str = "notes";

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub dir: PathBuf,
    /// Index source code (see `code_parser`) instead of notes and documents.
    pub code: bool,
    /// Index the emails of a mail program (see `email_reader`) only.
    pub mail: bool,
}

impl Source {
    pub fn new(name: &str, dir: impl Into<PathBuf>) -> Self {
        Source {
            name: name.to_string(),
            dir: dir.into(),
            code: false,
            mail: false,
        }
    }

    pub fn code(name: &str, dir: impl Into<PathBuf>) -> Self {
        Source {
            code: true,
            ..Source::new(name, dir)
        }
    }

    pub fn mail(name: &str, dir: impl Into<PathBuf>) -> Self {
        Source {
            mail: true,
            ..Source::new(name, dir)
        }
    }

    /// The default source for `dir`.
    pub fn notes(dir: impl Into<PathBuf>) -> Self {
        Source::new(DEFAULT_SOURCE, dir)
    }

    pub fn is_default(&self) -> bool {
        self.name == DEFAULT_SOURCE
    }

    /// `markdown_data.filename` for the file at `relative` in this source:
    /// relative for the default source, absolute for all others. That keeps
    /// equal names in two sources apart, and joining the stored name onto
    /// `NOTE_SEARCH_DIR` gives the right file for either.
    pub fn stored_filename(&self, relative: &str) -> String {
        if self.is_default() {
            relative.to_string()
        } else {
            self.dir.join(relative).to_string_lossy().to_string()
        }
    }

    /// Short path for titles and breadcrumbs: `jira/ENG-1.md`.
    pub fn display_path(&self, relative: &str) -> String {
        if self.is_default() {
            relative.to_string()
        } else {
            format!("{}/{}", self.name, relative)
        }
    }

    /// Whether the note stored as `filename` still exists in this source.
    pub fn contains(&self, filename: &str) -> bool {
        let path = self.dir.join(filename);
        path.starts_with(&self.dir) && path.exists()
    }
}

/// All sources: `NOTE_SEARCH_DIR` (if set) first, then the config file's.
pub fn configured() -> Result<Vec<Source>, String> {
    let content =
        std::fs::read_to_string(crate::commands::mapping::config_path()).unwrap_or_default();
    let mut sources: Vec<Source> = std::env::var("NOTE_SEARCH_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map(Source::notes)
        .into_iter()
        .collect();
    sources.extend(parse_sources(&content)?);
    check_overlap(&sources)?;
    Ok(sources)
}

/// A source as entered by the user; `dir` may start with `~/`.
#[derive(Debug, Deserialize)]
pub struct SourceEntry {
    pub name: String,
    pub dir: String,
    #[serde(default)]
    pub code: bool,
    #[serde(default)]
    pub mail: bool,
}

/// The config file's sections with sources.
const SECTIONS: [&str; 3] = ["[Sources]", "[Code]", "[Mail]"];

fn section_of(code: bool, mail: bool) -> &'static str {
    SECTIONS[if code { 1 } else if mail { 2 } else { 0 }]
}

/// Make `entries` the sources of the config file and return those that are
/// new or have another directory. The rest of the file stays as it is.
pub fn save(entries: &[SourceEntry]) -> Result<Vec<Source>, String> {
    let path = crate::commands::mapping::config_path();
    let content = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("Cannot read {}: {}", path.display(), e))
        }
        content => content.unwrap_or_default(),
    };
    let old = parse_sources(&content)?;
    let content = replace_sources(&content, entries)?;
    let new = parse_sources(&content)?;

    let mut all = new.clone();
    if let Some(dir) = std::env::var("NOTE_SEARCH_DIR").ok().filter(|dir| !dir.is_empty()) {
        all.push(Source::notes(dir));
    }
    check_overlap(&all)?;
    let added: Vec<Source> = new.into_iter().filter(|s| !old.contains(s)).collect();
    if let Some(source) = added.iter().find(|s| !s.dir.is_dir()) {
        return Err(format!("'{}' is not an existing directory", source.dir.display()));
    }

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| format!("Cannot write {}: {}", path.display(), e))?;
    Ok(added)
}

/// `config` with `entries` as its only sources. Lines of sources that didn't
/// change are kept, as are comments and other sections.
fn replace_sources(config: &str, entries: &[SourceEntry]) -> Result<String, String> {
    let mut wanted: Vec<(Source, String)> = Vec::new();
    for entry in entries {
        let line = format!("{}={}", entry.name.trim(), entry.dir.trim());
        let section = section_of(entry.code, entry.mail);
        // Exactly one source: neither a comment nor several lines.
        match parse_sources(&format!("{section}\n{line}"))?.as_slice() {
            [source] if !line.contains(char::is_control) => wanted.push((source.clone(), line)),
            _ => return Err(format!("Invalid source '{line}'")),
        }
    }
    let expected: Vec<Source> = wanted.iter().map(|(source, _)| source.clone()).collect();

    let mut lines: Vec<String> = Vec::new();
    let mut section = "";
    for line in config.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed;
        } else if SECTIONS.contains(&section) {
            if let [source] = parse_sources(&format!("{section}\n{trimmed}"))?.as_slice() {
                match wanted.iter().position(|(s, _)| s == source) {
                    Some(index) => wanted.remove(index),
                    None => continue,
                };
            }
        }
        lines.push(line.to_string());
    }
    for (source, line) in wanted {
        let section = section_of(source.code, source.mail);
        match lines.iter().position(|l| l.trim() == section) {
            Some(start) => {
                // After the section's last line, before the blank ones.
                let end = lines[start + 1..]
                    .iter()
                    .position(|l| l.trim().starts_with('['))
                    .map_or(lines.len(), |n| start + 1 + n);
                let used = lines[..end].iter().rposition(|l| !l.trim().is_empty());
                lines.insert(used.map_or(end, |n| n + 1), line);
            }
            None => {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                lines.extend([section.to_string(), line]);
            }
        }
    }

    let config = lines.join("\n") + "\n";
    let result = parse_sources(&config)?;
    if result.len() != expected.len() || !expected.iter().all(|s| result.contains(s)) {
        return Err("The sources cannot be written to the config file".to_string());
    }
    Ok(config)
}

fn parse_sources(config: &str) -> Result<Vec<Source>, String> {
    let mut sources: Vec<Source> = Vec::new();
    let mut section = "";
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        if !SECTIONS.contains(&section) || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let Some((name, dir)) = line.split_once('=') else {
            continue;
        };
        let (name, dir) = (name.trim(), dir.trim());
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return Err(format!(
                "Invalid source name '{}' in {}: use letters, digits, '-' and '_'",
                name, section
            ));
        }
        if name == DEFAULT_SOURCE {
            return Err(format!(
                "Source name '{}' in {} is reserved for NOTE_SEARCH_DIR",
                name, section
            ));
        }
        if sources.iter().any(|s| s.name == name) {
            return Err(format!("Source '{}' is defined twice in the config file", name));
        }
        let expanded = match (dir.strip_prefix('~'), std::env::var("HOME")) {
            (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => home + rest,
            _ => dir.to_string(),
        };
        if !Path::new(&expanded).is_absolute() {
            return Err(format!(
                "Directory '{}' of source '{}' must be absolute or start with ~/",
                dir, name
            ));
        }
        sources.push(Source {
            code: section == "[Code]",
            mail: section == "[Mail]",
            ..Source::new(name, expanded)
        });
    }
    Ok(sources)
}

/// A directory inside another source would have its files indexed twice.
fn check_overlap(sources: &[Source]) -> Result<(), String> {
    let real: Vec<PathBuf> = sources.iter().map(|s| real_path(&s.dir)).collect();
    for (i, a) in real.iter().enumerate() {
        for (j, b) in real.iter().enumerate() {
            if i != j && a.starts_with(b) {
                return Err(format!(
                    "Source '{}' ({}) is inside source '{}' ({}); its files would be indexed twice",
                    sources[i].name,
                    sources[i].dir.display(),
                    sources[j].name,
                    sources[j].dir.display()
                ));
            }
        }
    }
    Ok(())
}

fn real_path(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

/// The source to import `input` as: the configured one for that directory,
/// else the default source (standing in for `NOTE_SEARCH_DIR`).
pub fn for_input(input: &str, configured: &[Source]) -> Source {
    configured
        .iter()
        .find(|s| !s.is_default() && real_path(&s.dir) == real_path(Path::new(input)))
        .cloned()
        .unwrap_or_else(|| Source::notes(input))
}

/// SQL condition on `markdown_data` leaving out source code: `main.rs` is no
/// note that others link to by name.
pub const NOT_CODE_SQL: &str =
    "(json_extract(header_fields, '$.type') IS NOT 'code' OR json_extract(header_fields, '$.language') IS NULL)";

/// Note in the database whether `source` is searched only if it is named. Kept
/// there as its mails stay after it is removed from the config file.
pub fn mark_opt_in(conn: &rusqlite::Connection, source: &Source) -> rusqlite::Result<()> {
    if opt_in(conn)?.contains(&source.name) != source.mail {
        let sql = if source.mail {
            "INSERT OR IGNORE INTO opt_in_sources (name) VALUES (?1)"
        } else {
            "DELETE FROM opt_in_sources WHERE name = ?1"
        };
        conn.execute(sql, [&source.name])?;
    }
    Ok(())
}

/// The names of the sources that are searched only if they are named.
pub fn opt_in(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT name FROM opt_in_sources")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// SQL condition restricting filename column `col` to notes from the named
/// sources; when `sources` is empty, to those of all but the opt-in ones.
pub fn filter_sql(col: &str, sources: &[String]) -> String {
    if sources.is_empty() {
        return format!(
            "{col} NOT IN (SELECT filename FROM markdown_data WHERE source IN (SELECT name FROM opt_in_sources))"
        );
    }
    named_filter_sql(col, sources)
}

/// Like [`filter_sql`], for files that are asked for by name: really all
/// sources when `sources` is empty.
pub fn named_filter_sql(col: &str, sources: &[String]) -> String {
    if sources.is_empty() {
        return "1 = 1".to_string();
    }
    let names: Vec<String> = sources
        .iter()
        .map(|s| format!("'{}'", s.replace('\'', "''")))
        .collect();
    format!(
        "{col} IN (SELECT filename FROM markdown_data WHERE source IN ({}))",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sources() {
        let config = "[Mapping]\nprojects=project\n\n[Sources]\n; comment\njira = /data/jira\nwork-2=~/work\n[Tags]\nmtg=meeting\n";
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            parse_sources(config).unwrap(),
            vec![
                Source::new("jira", "/data/jira"),
                Source::new("work-2", format!("{home}/work")),
            ]
        );
        assert!(parse_sources("[Mapping]\na=b\n").unwrap().is_empty());
        for bad in ["notes=/x", "a b=/x", "jira=relative/dir", "a=/x\na=/y"] {
            assert!(parse_sources(&format!("[Sources]\n{bad}\n")).is_err(), "{}", bad);
        }
    }

    #[test]
    fn test_parse_code_sources() {
        let config = "[Sources]\na=/a\n[Code]\nb=/b\n[Tags]\nc=/c\n";
        assert_eq!(
            parse_sources(config).unwrap(),
            vec![Source::new("a", "/a"), Source::code("b", "/b")]
        );
        assert!(parse_sources("[Sources]\na=/a\n[Code]\na=/b\n").is_err());
    }

    #[test]
    fn test_mail_sources() {
        let config = "[Mail]\nmail=/m\n\n[Sources]\na=/a\n";
        assert_eq!(parse_sources(config).unwrap(), vec![Source::mail("mail", "/m"), Source::new("a", "/a")]);
        let entry = |name: &str, dir: &str, mail: bool| SourceEntry {
            name: name.to_string(),
            dir: dir.to_string(),
            code: false,
            mail,
        };
        let entries = [entry("mail", "/m", true), entry("work", "/w", true)];
        assert_eq!(replace_sources(config, &entries).unwrap(), "[Mail]\nmail=/m\nwork=/w\n\n[Sources]\n");
    }

    #[test]
    fn test_replace_sources() {
        let entry = |name: &str, dir: &str, code: bool| SourceEntry {
            name: name.to_string(),
            dir: dir.to_string(),
            code,
            mail: false,
        };
        let home = std::env::var("HOME").unwrap();
        let config = "[Mapping]\na=b\n\n[Sources]\n; mine\njira = ~/jira\nold=/old\n\n[Tags]\nx=y\n";
        assert_eq!(
            replace_sources(
                config,
                &[
                    entry("jira", &format!("{home}/jira"), false),
                    entry("new", "/new", false),
                    entry("src", "~/src", true),
                ]
            )
            .unwrap(),
            "[Mapping]\na=b\n\n[Sources]\n; mine\njira = ~/jira\nnew=/new\n\n[Tags]\nx=y\n\n[Code]\nsrc=~/src\n"
        );
        assert_eq!(replace_sources("", &[entry("a", "/a", false)]).unwrap(), "[Sources]\na=/a\n");
        for bad in [
            entry("notes", "/x", false),
            entry("", "/x", false),
            entry("#a", "/x", false),
            entry("a", "relative", false),
            entry("a", "/x\n[Tags]\nb=c", false),
        ] {
            assert!(replace_sources(config, &[bad]).is_err());
        }
        assert!(replace_sources("", &[entry("a", "/a", false), entry("a", "/b", false)]).is_err());
    }

    #[test]
    fn test_overlapping_sources_are_rejected() {
        let notes = Source::notes("/data/notes");
        assert!(check_overlap(&[notes.clone(), Source::new("a", "/data/notes/a")]).is_err());
        assert!(check_overlap(&[notes.clone(), Source::new("a", "/data/notes")]).is_err());
        assert!(check_overlap(&[notes, Source::new("a", "/data/notes-a")]).is_ok());
    }
}
