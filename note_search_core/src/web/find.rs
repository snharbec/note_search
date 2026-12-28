//! The two searches of the web page, which work like the Emacs commands
//! `note-search-search` (content) and `note-search-open-note` (files).

use super::preview;
use crate::database_service::{is_short, DatabaseService, SegmentResult};
use crate::sources::filter_sql;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::LazyLock;

/// Sections a content search by meaning ranks; those of one file become one match.
const MAX_SECTIONS: usize = 60;
/// Files returned unless a request asks for more.
pub const FILES: usize = 50;
/// Files per category if all categories are shown.
const GROUP_FILES: usize = 3;
/// Characters of a section shown, and how many of them before the match.
const SNIPPET: usize = 320;
const SNIPPET_LEAD: usize = 80;
/// Characters that fill the small page of a text file in the result list.
const PAGE_START: usize = 1500;
/// Lines shown of a section of source code.
const CODE_LINES: usize = 3;

/// The `type`s with a category of their own; everything else is a note.
const CATEGORIES: [&str; 5] = ["document", "spreadsheet", "mail", "image", "code"];
const NOTES: &str = "note";

fn category(kind: Option<&str>) -> &'static str {
    CATEGORIES
        .into_iter()
        .find(|c| Some(*c) == kind)
        .unwrap_or(NOTES)
}

/// SQL on `markdown_data m` for the files of a category.
fn category_sql(name: &str) -> String {
    let kind = "COALESCE(json_extract(m.header_fields, '$.type'), '')";
    match CATEGORIES.into_iter().find(|c| *c == name) {
        Some(category) => format!("{kind} = '{category}'"),
        None => format!("{kind} NOT IN ('{}')", CATEGORIES.join("', '")),
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Found {
    pub matches: Vec<Match>,
    /// Matching files per category, also those not in `matches`.
    pub counts: BTreeMap<&'static str, usize>,
    /// Whether `matches` has the best files of each category, one after the other.
    pub grouped: bool,
    /// Whether no section has all the words, so that these have any of them.
    pub any_word: bool,
    /// Whether the search ranks sections and stops after the best ones. There
    /// is no number of matching files then, and `counts` is empty.
    pub best_only: bool,
}

#[derive(Debug, Serialize)]
pub struct Match {
    pub filename: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub source: String,
    pub updated: Option<i64>,
    /// Whether `/api/preview` can show the file.
    pub preview: bool,
    /// The start of the text, to draw as a page if there is no preview.
    pub start: Option<String>,
    pub hits: Vec<Hit>,
}

/// A place in the file that matches.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub line: i32,
    pub heading: Option<String>,
    pub text: String,
    /// Source code has these lines instead of a `text`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    pub similarity: Option<f32>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Line {
    pub line: i32,
    pub text: String,
}

/// What was typed, split into words and filters.
#[derive(Debug, Default, PartialEq)]
pub struct Input {
    pub words: Vec<String>,
    tags: Vec<String>,
    links: Vec<String>,
    /// `in:a,b`: these sources instead of the selected ones.
    pub sources: Vec<String>,
    types: Vec<String>,
}

impl Input {
    /// A filter without a value, as while typing it, is ignored.
    pub fn parse(input: &str) -> Self {
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\]]+)\]\]|\S+").unwrap());
        let mut parsed = Input::default();
        for token in TOKEN.captures_iter(input) {
            if let Some(link) = token.get(1) {
                parsed.links.push(link.as_str().to_string());
                continue;
            }
            let word = &token[0];
            let filters = [
                ("#", &mut parsed.tags),
                ("@", &mut parsed.links),
                ("in:", &mut parsed.sources),
                ("type:", &mut parsed.types),
            ];
            match filters
                .into_iter()
                .find_map(|(prefix, list)| Some((word.strip_prefix(prefix)?, list)))
            {
                Some((values, list)) => list.extend(
                    values.split(',').filter(|v| !v.is_empty()).map(str::to_string),
                ),
                None => parsed.words.push(word.to_string()),
            }
        }
        parsed
    }

    fn is_empty(&self) -> bool {
        *self == Input::default()
    }
}

/// Files with sections that match the words, best first. Filters without words
/// list the matching files, newest first. `only` is the category to search.
/// Without one, a short search shows the best files of each category, so that
/// one with many matches doesn't hide the others.
pub fn search_content(
    db: &DatabaseService,
    input: &Input,
    only: Option<&str>,
    limit: usize,
) -> rusqlite::Result<Found> {
    if input.is_empty() {
        return Ok(Found::default());
    }
    if input.words.is_empty() {
        return search_files(db, input, only, limit);
    }
    let db = db.clone().with_types(&input.types);
    let conn = db.connect()?;
    let phrase = input.words.join(" ");
    let mut result = Found::default();
    let mut files;
    if is_short(&phrase) {
        let (sections, any_word) = db.search_words(&phrase, &input.tags, &input.links)?;
        result.any_word = any_word;
        files = by_file(sections);
        let mut stmt = conn.prepare(
            "SELECT json_extract(header_fields, '$.type') FROM markdown_data WHERE filename = ?1",
        )?;
        let mut categories = Vec::new();
        for (filename, _) in &files {
            // Not a text if a note has several types.
            let kind: Option<String> =
                stmt.query_row([filename], |row| Ok(row.get(0).unwrap_or_default()))?;
            let category = category(kind.as_deref());
            *result.counts.entry(category).or_default() += 1;
            categories.push(category);
        }
        result.grouped = only.is_none() && result.counts.len() > 1;
        if result.grouped {
            let mut groups: Vec<(&str, Vec<_>)> = Vec::new();
            for (file, category) in files.into_iter().zip(categories) {
                match groups.iter_mut().find(|(name, _)| *name == category) {
                    Some((_, group)) if group.len() == GROUP_FILES => {}
                    Some((_, group)) => group.push(file),
                    None => groups.push((category, vec![file])),
                }
            }
            // Code would often come first only because there is so much of it.
            groups.sort_by_key(|(name, _)| *name == "code");
            files = groups.into_iter().flat_map(|(_, group)| group).collect();
        } else {
            let mut categories = categories.into_iter();
            files.retain(|_| {
                let category = categories.next();
                only.is_none() || category == only
            });
            files.truncate(limit);
        }
    } else {
        result.best_only = true;
        let sections = db
            .with_condition(only.map(category_sql))
            .search_hybrid(&phrase, &input.tags, &input.links, MAX_SECTIONS)?;
        files = by_file(sections.into_iter().map(|(section, _)| section).collect());
    }

    for (filename, sections) in files {
        let Some(row) = conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM markdown_data WHERE filename = ?1"),
                [&filename],
                FileRow::read,
            )
            .optional()?
        else {
            continue;
        };
        let title = row.display_title(&conn)?;
        let mut found = row.into_match(title, &conn)?;
        let hit = if found.kind.as_deref() == Some("code") { code_hit } else { hit };
        found.hits = sections.iter().map(|s| hit(s, &input.words)).collect();
        result.matches.push(found);
    }
    Ok(result)
}

/// The sections of each file, in the order of the files' first ones.
fn by_file(sections: Vec<SegmentResult>) -> Vec<(String, Vec<SegmentResult>)> {
    let mut files: Vec<(String, Vec<SegmentResult>)> = Vec::new();
    let mut position: HashMap<String, usize> = HashMap::new();
    for section in sections {
        let index = *position.entry(section.filename.clone()).or_insert(files.len());
        if index == files.len() {
            files.push((section.filename.clone(), Vec::new()));
        }
        files[index].1.push(section);
    }
    files
}

/// Files where every word is part of the path, the title, a tag, a link or
/// another attribute (`key:value`), newest first. `!word` leaves files out.
pub fn search_files(
    db: &DatabaseService,
    input: &Input,
    only: Option<&str>,
    limit: usize,
) -> rusqlite::Result<Found> {
    let prefixed = |prefix: &str, values: &[String]| -> Vec<String> {
        values.iter().map(|v| format!("{prefix}{}", key(v))).collect()
    };
    let mut required = prefixed("#", &input.tags);
    required.extend(prefixed("@", &input.links));
    let types = prefixed("type:", &input.types);
    let mut excluded = Vec::new();
    for word in &input.words {
        match word.strip_prefix('!') {
            Some("") => {}
            Some(word) => excluded.push(word.to_lowercase()),
            None => required.push(word.to_lowercase()),
        }
    }

    let conn = db.connect()?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM markdown_data WHERE {} ORDER BY updated DESC, filename",
        filter_sql("filename", &db.sources)
    ))?;
    let mut result = Found::default();
    for row in stmt.query_map([], FileRow::read)? {
        let row = row?;
        let keys = row.keys();
        let title = row.display_title(&conn)?;
        let names = format!("{}\n{}", row.filename, title).to_lowercase();
        let contains = |word: &String| names.contains(word) || keys.iter().any(|k| k.contains(word));
        if !required.iter().all(contains)
            || excluded.iter().any(contains)
            || !(types.is_empty() || types.iter().any(contains))
        {
            continue;
        }
        let category = category(row.kind().as_deref());
        *result.counts.entry(category).or_default() += 1;
        if only.is_some_and(|only| only != category) || result.matches.len() >= limit {
            continue;
        }
        // What matched, where the name doesn't show it.
        let mut shown: Vec<String> = Vec::new();
        for word in required.iter().filter(|w| !names.contains(*w)) {
            if let Some(key) = keys.iter().find(|k| k.contains(word)) {
                if !shown.contains(key) {
                    shown.push(key.clone());
                }
            }
        }
        let mut found = row.into_match(title, &conn)?;
        if !shown.is_empty() {
            found.hits.push(Hit {
                line: 1,
                heading: None,
                text: shown.join("  "),
                lines: Vec::new(),
                similarity: None,
            });
        }
        result.matches.push(found);
    }
    Ok(result)
}

const COLUMNS: &str = "filename, title, source, updated, tags, links, header_fields";

struct FileRow {
    filename: String,
    title: Option<String>,
    source: String,
    updated: Option<i64>,
    tags: Value,
    links: Value,
    fields: Value,
}

impl FileRow {
    fn read(row: &rusqlite::Row) -> rusqlite::Result<Self> {
        let json = |index: usize| -> rusqlite::Result<Value> {
            let text: Option<String> = row.get(index)?;
            Ok(text
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default())
        };
        Ok(FileRow {
            filename: row.get(0)?,
            title: row.get(1)?,
            source: row.get(2)?,
            updated: row.get(3)?,
            tags: json(4)?,
            links: json(5)?,
            fields: json(6)?,
        })
    }

    /// `#tag`, `@link` and `key:value`, lowercase and with `_` for spaces.
    fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        keys.extend(texts(&self.tags).iter().map(|t| format!("#{}", key(t))));
        keys.extend(texts(&self.links).iter().map(|l| format!("@{}", key(l))));
        for (name, value) in self.fields.as_object().into_iter().flatten() {
            if !matches!(name.as_str(), "created" | "updated") {
                keys.extend(
                    texts(value)
                        .iter()
                        .map(|v| format!("{}:{}", name.to_lowercase(), key(v))),
                );
            }
        }
        keys
    }

    fn kind(&self) -> Option<String> {
        texts(&self.fields["type"]).into_iter().next()
    }

    fn into_match(self, title: String, conn: &Connection) -> rusqlite::Result<Match> {
        let preview = preview::original(&self.filename, &self.fields).is_some();
        let start = if preview {
            None
        } else {
            conn.query_row(
                "SELECT substr(body, 1, ?1) FROM markdown_data WHERE filename = ?2",
                rusqlite::params![PAGE_START as i64, self.filename],
                |row| row.get(0),
            )?
        };
        Ok(Match {
            title,
            kind: self.kind(),
            preview,
            start,
            filename: self.filename,
            source: self.source,
            updated: self.updated,
            hits: Vec::new(),
        })
    }

    /// Notes without a title of their own have their path as title. Show the
    /// file name instead, and for JIRA issues the heading with the summary.
    fn display_title(&self, conn: &Connection) -> rusqlite::Result<String> {
        let path = Path::new(&self.filename);
        let name = |part: Option<&std::ffi::OsStr>| {
            part.map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        };
        let stem = name(path.file_stem());
        let title = self.title.as_deref().unwrap_or("").trim();
        if !title.is_empty() && name(Path::new(title).file_name()) != stem {
            return Ok(title.to_string());
        }
        if !self.filename.ends_with(".md") {
            return Ok(name(path.file_name()));
        }
        static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]*-[0-9]+$").unwrap());
        if ISSUE.is_match(&stem) {
            let start: Option<String> = conn.query_row(
                "SELECT substr(body, 1, 3000) FROM markdown_data WHERE filename = ?1",
                [&self.filename],
                |row| row.get(0),
            )?;
            let start = start.unwrap_or_default();
            return Ok(match start.lines().find_map(|l| l.strip_prefix("# ")).map(str::trim) {
                Some(heading) if heading.starts_with(&stem) => heading.to_string(),
                Some(heading) => format!("{stem} {heading}"),
                None => stem,
            });
        }
        Ok(stem.replace('_', " "))
    }
}

/// The text values of a JSON value: itself, or those of an array.
fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::Null | Value::Object(_) => Vec::new(),
        Value::String(s) => vec![s.clone()],
        Value::Array(values) => values.iter().flat_map(texts).collect(),
        other => vec![other.to_string()],
    }
}

fn key(value: &str) -> String {
    let value = value.to_lowercase().replace("[[", "").replace("]]", "");
    value.strip_suffix(".md").unwrap_or(&value).replace(' ', "_")
}

fn hit(section: &SegmentResult, words: &[String]) -> Hit {
    let markdown = section.filename.ends_with(".md");
    let (heading, text) = match section.text.split_once('\n').unwrap_or((&section.text, "")) {
        (first, rest) if section.heading_level.is_some() && first.starts_with('#') => {
            (Some(plain(first.trim_start_matches('#'))), rest)
        }
        _ => (None, section.text.as_str()),
    };
    let text = if markdown {
        plain(text)
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    Hit {
        line: section.start_line,
        heading,
        text: snippet(&text, words),
        lines: Vec::new(),
        similarity: section.similarity,
    }
}

/// The first lines with one of the words or, if there are none (as for a
/// match by meaning), the first lines, without indentation.
fn code_hit(section: &SegmentResult, words: &[String]) -> Hit {
    let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let lines: Vec<(i32, &str)> = (section.start_line..)
        .zip(section.text.lines())
        .filter(|(_, text)| !text.trim().is_empty())
        .collect();
    let matching = |(_, text): &&(i32, &str)| {
        let text = text.to_lowercase();
        words.iter().any(|w| text.contains(w))
    };
    let mut shown: Vec<_> = lines.iter().filter(matching).take(CODE_LINES).collect();
    if shown.is_empty() {
        shown = lines.iter().take(CODE_LINES).collect();
    }
    Hit {
        line: shown.first().map_or(section.start_line, |(line, _)| *line),
        heading: None,
        text: String::new(),
        lines: shown
            .into_iter()
            .map(|(line, text)| Line {
                line: *line,
                text: snippet(text.trim(), &words),
            })
            .collect(),
        similarity: section.similarity,
    }
}

/// Markdown without the markup, on one line.
fn plain(text: &str) -> String {
    static MARKUP: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"%%.*?%%", ""),
            (r"\[\[(?:[^\]|]*\|)?([^\]]*)\]\]", "$1"),
            (r"!?\[([^\]\[]*)\]\([^()]*\)", "$1"),
            (r"\*\*|```|~~~|`", ""),
            (r"\s+", " "),
        ]
        .map(|(re, new)| (Regex::new(re).unwrap(), new))
        .into()
    });
    let mut text = text.to_string();
    for (re, new) in MARKUP.iter() {
        text = re.replace_all(&text, *new).to_string();
    }
    text.trim().to_string()
}

/// The start of `text`, or the part around the first of `words` in it.
fn snippet(text: &str, words: &[String]) -> String {
    let chars: Vec<char> = text.chars().collect();
    // One character each, so positions stay the same.
    let lower = |c: &char| c.to_lowercase().next().unwrap_or(*c);
    let lowered: Vec<char> = chars.iter().map(lower).collect();
    let found = words
        .iter()
        .filter_map(|word| {
            let word: Vec<char> = word.chars().map(|c| lower(&c)).collect();
            Some((lowered.windows(word.len()).position(|w| w == word)?, word.len()))
        })
        .min();
    let start = match found {
        Some((at, length)) if at + length > SNIPPET => {
            let lead = at - SNIPPET_LEAD.min(at);
            // Start with a whole word.
            let space = chars[lead..at].iter().position(|c| *c == ' ');
            space.map_or(lead, |space| lead + space + 1)
        }
        _ => 0,
    };
    let end = (start + SNIPPET).min(chars.len());
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        chars[start..end].iter().collect::<String>(),
        if end < chars.len() { "…" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown_parser::init_database_schema;

    fn words(input: &str) -> Vec<String> {
        input.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn test_parse_input() {
        assert_eq!(
            Input::parse("ssh key #mac,os @my_note [[other note]] in:jira,notes type:mail # in:"),
            Input {
                words: words("ssh key"),
                tags: words("mac os"),
                links: vec!["my_note".into(), "other note".into()],
                sources: words("jira notes"),
                types: words("mail"),
            }
        );
        assert!(Input::parse(" # ").is_empty());
    }

    #[test]
    fn test_snippet_shows_the_match() {
        assert_eq!(snippet("short text", &words("text")), "short text");
        let long = format!("{}Ärger here{}", "word ".repeat(200), " tail".repeat(200));
        let part = snippet(&long, &words("ärger"));
        assert!(part.starts_with("…word") && part.contains("Ärger here") && part.ends_with('…'));
        assert!(snippet(&long, &words("missing")).starts_with("word"));
    }

    #[test]
    fn test_code_hit_shows_matching_lines() {
        let section = SegmentResult {
            filename: "a.c".into(),
            start_line: 10,
            end_line: 14,
            heading_level: None,
            text: "int a;\n\n    red();\n      Red = 1;\n".into(),
            breadcrumb: String::new(),
            updated: None,
            similarity: None,
        };
        let lines = |input: &str| -> Vec<(i32, String)> {
            let hit = code_hit(&section, &words(input));
            hit.lines.into_iter().map(|l| (l.line, l.text)).collect()
        };
        assert_eq!(lines("red"), [(12, "red();".into()), (13, "Red = 1;".into())]);
        assert_eq!(lines("blue").len(), 3);
        assert_eq!(lines("blue")[0], (10, "int a;".into()));
    }

    #[test]
    fn test_plain() {
        assert_eq!(plain("**a** [[x|b]]\n[c](http://d) `e`"), "a b c e");
    }

    fn database() -> (tempfile::TempDir, DatabaseService) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let conn = Connection::open(&path).unwrap();
        init_database_schema(&conn).unwrap();
        for (filename, title, source, updated, tags, fields, body) in [
            ("project/big_plan.md", "project/big_plan", "notes", 1, r#"["urgent"]"#,
             r#"{"type":"project","people":["Alex K"]}"#, ""),
            ("daily/today.md", "Big day", "notes", 3, "[]", r#"{"type":"daily"}"#, ""),
            ("/jira/ENG-1.md", "jira/ENG-1", "jira", 2, "[]", r#"{"type":"jira"}"#,
             "# ENG-1 Big outage\n"),
        ] {
            conn.execute(
                "INSERT INTO markdown_data (filename, title, source, updated, tags, header_fields, body, links, todo_count, link_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '[]', 0, 0)",
                rusqlite::params![filename, title, source, updated, tags, fields, body],
            )
            .unwrap();
        }
        (dir, DatabaseService::new(path.to_str().unwrap()))
    }

    #[test]
    fn test_categories() {
        let (_dir, db) = database();
        let conn = db.connect().unwrap();
        for (filename, kind) in [("big.pdf", "document"), ("big.png", "image")] {
            conn.execute(
                "INSERT INTO markdown_data (filename, title, source, header_fields, links, tags, todo_count, link_count)
                 VALUES (?1, ?1, 'notes', json_object('type', ?2), '[]', '[]', 0, 0)",
                [filename, kind],
            )
            .unwrap();
        }
        let found = search_files(&db, &Input::parse("big"), Some("image"), FILES).unwrap();
        assert_eq!(found.matches.len(), 1);
        assert_eq!(found.matches[0].filename, "big.png");
        let counts: Vec<_> = found.counts.into_iter().collect();
        assert_eq!(counts, [("document", 1), ("image", 1), ("note", 3)]);

        let names = |only: &str| -> Vec<String> {
            db.clone()
                .with_condition(Some(category_sql(only)))
                .search_notes(&Default::default())
                .unwrap()
                .into_iter()
                .map(|n| n.filename)
                .collect()
        };
        assert_eq!(names("document"), ["big.pdf"]);
        assert_eq!(names("note").len(), 3);
    }

    #[test]
    fn test_search_content_counts_and_groups() {
        let (_dir, db) = database();
        let conn = db.connect().unwrap();
        for i in 0..9 {
            let (name, kind) = if i < 5 { (format!("{i}.c"), "code") } else { (format!("{i}.pdf"), "document") };
            conn.execute(
                "INSERT INTO markdown_data (filename, title, source, header_fields, links, tags, todo_count, link_count)
                 VALUES (?1, ?1, 'notes', json_object('type', ?2), '[]', '[]', 0, 0)",
                [&name, kind],
            )
            .unwrap();
            for line in [1, 5] {
                conn.execute(
                    "INSERT INTO segments (filename, start_line, end_line, text, breadcrumb) VALUES (?1, ?2, ?2, 'red apple', '')",
                    rusqlite::params![name, line],
                )
                .unwrap();
            }
        }
        let search = |input: &str, only, limit| {
            let found = search_content(&db, &Input::parse(input), only, limit).unwrap();
            let names: Vec<_> = found.matches.iter().map(|m| m.filename.clone()).collect();
            (names, found)
        };
        let (names, found) = search("apple", None, FILES);
        assert!(found.grouped && !found.any_word && !found.best_only);
        assert_eq!(names, ["5.pdf", "6.pdf", "7.pdf", "0.c", "1.c", "2.c"]);
        assert_eq!(found.matches[0].hits.len(), 2);
        // All are counted, whatever is shown.
        let counts = BTreeMap::from([("code", 5), ("document", 4)]);
        assert_eq!(found.counts, counts);

        let (names, found) = search("apple", Some("document"), 2);
        assert_eq!((names, found.grouped), (words("5.pdf 6.pdf"), false));
        assert_eq!(found.counts, counts);
        assert_eq!(search("apple type:code", None, FILES).0.len(), 5);

        let (names, found) = search("green apple", None, FILES);
        assert!(found.any_word && names.len() == 6);
        assert!(search("pear", None, FILES).0.is_empty());
    }

    #[test]
    fn test_search_files() {
        let (_dir, db) = database();
        let titles = |db: &DatabaseService, input: &str| -> Vec<String> {
            search_files(db, &Input::parse(input), None, FILES)
                .unwrap()
                .matches
                .into_iter()
                .map(|m| m.title)
                .collect()
        };
        assert_eq!(titles(&db, ""), ["Big day", "ENG-1 Big outage", "big plan"]);
        assert_eq!(titles(&db, "BIG"), ["Big day", "ENG-1 Big outage", "big plan"]);
        assert_eq!(titles(&db, "plan project"), ["big plan"]);
        assert_eq!(titles(&db, "big !plan"), ["Big day", "ENG-1 Big outage"]);
        assert_eq!(titles(&db, "#urg"), ["big plan"]);
        assert_eq!(titles(&db, "type:daily,jira"), ["Big day", "ENG-1 Big outage"]);
        assert_eq!(titles(&db.clone().with_sources(&words("jira")), ""), ["ENG-1 Big outage"]);

        let found = search_files(&db, &Input::parse("alex_k"), None, FILES).unwrap();
        assert_eq!(found.matches[0].hits[0].text, "people:alex_k");

        let found = search_files(&db, &Input::parse("outage"), None, FILES).unwrap();
        assert_eq!(found.matches[0].start.as_deref(), Some("# ENG-1 Big outage\n"));
    }
}
