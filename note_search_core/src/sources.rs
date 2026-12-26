//! Data sources: the directories whose markdown files and documents
//! are indexed.
//!
//! `NOTE_SEARCH_DIR` is the built-in source `notes`. Others come from the
//! `[Sources]` section of the config file (`jira=~/Documents/jira`). All of
//! them share one database; `markdown_data.source` says which one a note
//! belongs to.

use std::path::{Path, PathBuf};

/// Name of the source for `NOTE_SEARCH_DIR`.
pub const DEFAULT_SOURCE: &str = "notes";

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub dir: PathBuf,
}

impl Source {
    pub fn new(name: &str, dir: impl Into<PathBuf>) -> Self {
        Source {
            name: name.to_string(),
            dir: dir.into(),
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

fn parse_sources(config: &str) -> Result<Vec<Source>, String> {
    let mut sources: Vec<Source> = Vec::new();
    let mut in_section = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == "[Sources]";
            continue;
        }
        if !in_section || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let Some((name, dir)) = line.split_once('=') else {
            continue;
        };
        let (name, dir) = (name.trim(), dir.trim());
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return Err(format!(
                "Invalid source name '{}' in [Sources]: use letters, digits, '-' and '_'",
                name
            ));
        }
        if name == DEFAULT_SOURCE {
            return Err(format!(
                "Source name '{}' in [Sources] is reserved for NOTE_SEARCH_DIR",
                name
            ));
        }
        if sources.iter().any(|s| s.name == name) {
            return Err(format!("Source '{}' is defined twice in [Sources]", name));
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
        sources.push(Source::new(name, expanded));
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

/// SQL condition restricting filename column `col` to notes from the named
/// sources; always true when `sources` is empty (= all sources).
pub fn filter_sql(col: &str, sources: &[String]) -> String {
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
    fn test_overlapping_sources_are_rejected() {
        let notes = Source::notes("/data/notes");
        assert!(check_overlap(&[notes.clone(), Source::new("a", "/data/notes/a")]).is_err());
        assert!(check_overlap(&[notes.clone(), Source::new("a", "/data/notes")]).is_err());
        assert!(check_overlap(&[notes, Source::new("a", "/data/notes-a")]).is_ok());
    }
}
