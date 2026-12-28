use crate::query_builder::{Parameter, QueryBuilder};
use crate::attribute_time::FILE_TIMES;
use crate::query_parser::{parse_query_with, QueryExpr};
use regex::Regex;
use std::sync::LazyLock;
use crate::search_criteria::SearchCriteria;
use chrono::{DateTime, Local};
use rusqlite::{Connection, Result};
use serde::Serialize;
use std::path::Path;

#[derive(Clone)]
pub struct DatabaseService {
    pub database_path: String,
    /// Names of the data sources to search; empty means all.
    pub sources: Vec<String>,
    /// Values of the `type` attribute to search; empty means all.
    pub types: Vec<String>,
    /// Further SQL condition on `markdown_data m` for searches.
    pub(crate) condition: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteResult {
    pub filename: String,
    pub title: Option<String>,
    pub header_fields: Option<String>,
    pub links: Option<String>,
    pub tags: Option<String>,
    pub todo_count: i32,
    pub link_count: i32,
    pub created: Option<i64>,
    pub updated: Option<i64>,
    /// First few non-empty lines of the note body, for a card preview -
    /// computed server-side so the search response stays small regardless
    /// of the note's actual length.
    pub body_preview: Option<String>,
    /// This note's todo entries, for expanding "N todos" inline in the web UI.
    pub todos: Vec<TodoSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TodoSummary {
    pub text: String,
    pub line_number: i32,
    pub priority: Option<String>,
    pub due: Option<String>,
}

/// Expands `{placeholder}` tokens in `format` via `resolve`. Shared by
/// TodoResult/SegmentResult/NoteResult::apply_format, which only differ in
/// which placeholders they support.
fn expand_placeholders(format: &str, resolve: impl Fn(&str) -> String) -> String {
    let mut result = String::new();
    let mut i = 0;
    let chars: Vec<char> = format.chars().collect();

    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end) = format[i + 1..].find('}') {
                let placeholder = &format[i + 1..i + 1 + end];
                result.push_str(&resolve(placeholder));
                i = i + 1 + end + 1;
            } else {
                result.push(chars[i]);
                i += 1;
            }
        } else {
            result.push(chars[i]);
            i += 1;
        }
    }

    result
}

/// Looks up `attr_name` in a note/todo's JSON-encoded `header_fields`
/// column, for the `{attr:X}` placeholder in TodoResult/NoteResult formats.
fn attribute_from_header(header_fields: &Option<String>, attr_name: &str) -> String {
    let header_fields = match header_fields {
        Some(h) => h,
        None => return String::new(),
    };

    if let Ok(map) =
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(header_fields)
    {
        if let Some(value) = map.get(attr_name) {
            match value {
                serde_json::Value::String(s) => return s.clone(),
                serde_json::Value::Array(arr) => {
                    let items: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect();
                    return format!("[{}]", items.join(", "));
                }
                _ => return value.to_string(),
            }
        }
    }
    String::new()
}

/// Returns the first `n` non-empty lines of `text`, joined with newlines.
fn first_n_lines(text: &str, n: usize) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(n)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, Serialize)]
pub struct SegmentResult {
    pub filename: String,
    pub start_line: i32,
    pub end_line: i32,
    pub heading_level: Option<i32>,
    pub text: String,
    pub breadcrumb: String,
    pub updated: Option<i64>,
    /// Cosine similarity to the phrase searched for, if compared by meaning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TodoResult {
    pub filename: String,
    pub line_number: i32,
    pub text: String,
    pub tags: Option<String>,
    pub links: Option<String>,
    pub priority: Option<String>,
    pub due_date: Option<String>,
    pub header_fields: Option<String>,
    pub updated: Option<i64>,
}

impl DatabaseService {
    pub fn new(database_path: &str) -> Self {
        DatabaseService {
            database_path: database_path.to_string(),
            sources: Vec::new(),
            types: Vec::new(),
            condition: None,
        }
    }

    /// Parses a `--query`, in which `attribute:value` works for all attributes
    /// that a note has.
    pub fn parse_query(&self, query: &str) -> std::result::Result<QueryExpr, String> {
        parse_query_with(query, &self.attributes_in(query))
    }

    /// Only notes that match `query`, a `--query`.
    pub fn with_filter(self, query: &str) -> std::result::Result<Self, String> {
        let condition = QueryBuilder::note_condition(&self.parse_query(query)?);
        Ok(self.with_condition(Some(condition)))
    }

    /// The attributes named in `query` as `attribute:value` that notes have.
    pub(crate) fn attributes_in(&self, query: &str) -> Vec<String> {
        static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([\p{L}_][\w.-]*):").unwrap());
        let mut known: Vec<String> = FILE_TIMES.map(str::to_string).into();
        let mut names: Vec<String> = NAME.captures_iter(query).map(|c| c[1].to_lowercase()).collect();
        names.retain(|name| !known.contains(name));
        if names.is_empty() || !std::path::Path::new(&self.database_path).exists() {
            return known;
        }
        let found = self.connect().and_then(|conn| {
            let marks = vec!["?"; names.len()].join(", ");
            conn.prepare(&format!(
                "SELECT DISTINCT j.key FROM markdown_data m, json_each(m.header_fields) j
                 WHERE json_valid(m.header_fields) AND LOWER(j.key) IN ({marks})"
            ))?
            .query_map(rusqlite::params_from_iter(&names), |row| row.get(0))?
            .collect::<Result<Vec<String>>>()
        });
        match found {
            Ok(found) => known.extend(found),
            Err(e) => eprintln!("Could not read the attributes: {e}"),
        }
        known
    }

    pub(crate) fn with_condition(mut self, condition: Option<String>) -> Self {
        self.condition = condition;
        self
    }

    pub fn with_sources(mut self, sources: &[String]) -> Self {
        self.sources = sources.to_vec();
        self
    }

    pub fn with_types(mut self, types: &[String]) -> Self {
        self.types = types.to_vec();
        self
    }

    pub fn connect(&self) -> Result<Connection> {
        let conn = Connection::open(&self.database_path)?;
        // Ensures the tag/link junction tables (and their one-time backfill
        // from the JSON columns) exist even on a database that was only
        // ever touched by `import` before this schema was introduced.
        crate::markdown_parser::init_database_schema(&conn)?;
        register_unicode_lower(&conn)?;
        Ok(conn)
    }

    fn query_builder(&self) -> QueryBuilder {
        QueryBuilder::new()
            .with_tag_aliases(crate::commands::mapping::MappingConfig::load().tag_aliases)
            .with_sources(&self.sources)
            .with_types(&self.types)
            .with_condition(self.condition.as_deref())
    }

    /// Up to three words are searched by keyword only: segments with all of
    /// them or, if there are none, with any. So few words say little about
    /// the meaning, and the closest segments would mostly be unrelated.
    ///
    /// Longer phrases get a hybrid search: segments ranked by both keyword relevance (full-text
    /// index, any word) and - when `EMBEDDING_MODEL` is set - meaning
    /// (embedding similarity), merged with reciprocal rank fusion. A segment
    /// near the top of either list ranks high; one near the top of both
    /// ranks highest. If the embedding call fails, falls
    /// back to keyword ranking with a warning. Results matched by keyword get
    /// their `similarity` too.
    pub fn search_hybrid(
        &self,
        phrase: &str,
        tags: &[String],
        links: &[String],
        limit: usize,
    ) -> Result<Vec<(SegmentResult, f32)>> {
        const CANDIDATES: usize = 50;
        if is_short(phrase) {
            let (mut keyword, _) = self.search_words(phrase, tags, links)?;
            keyword.truncate(limit);
            return Ok(fuse_rankings(&[keyword]));
        }
        let keyword_criteria = SearchCriteria {
            database_path: self.database_path.clone(),
            text: Some(phrase.to_string()),
            text_match_any: true,
            tags: tags.to_vec(),
            links: links.to_vec(),
            ..Default::default()
        };
        let mut keyword = self.search_segments(&keyword_criteria)?;
        keyword.truncate(CANDIDATES);

        let mut semantic = Vec::new();
        if crate::embeddings::embeddings_enabled() {
            match crate::embeddings::embed_text(phrase) {
                Ok(v) => {
                    semantic = self
                        .search_similar_segments(&v, tags, links, usize::MAX)?
                        .into_iter()
                        .map(|(r, _)| r)
                        .collect();
                    copy_similarity(&semantic, &mut keyword);
                    semantic.truncate(CANDIDATES);
                }
                Err(e) => eprintln!("Warning: embedding failed, keyword ranking only: {}", e),
            }
        }

        let mut fused = fuse_rankings(&[keyword, semantic]);
        fused.truncate(limit);
        Ok(fused)
    }

    /// Every segment with all words of `phrase`, best first, or, if there are
    /// none, with any of them (then the second value is `true`).
    pub fn search_words(
        &self,
        phrase: &str,
        tags: &[String],
        links: &[String],
    ) -> Result<(Vec<SegmentResult>, bool)> {
        let criteria = SearchCriteria {
            database_path: self.database_path.clone(),
            text: Some(phrase.to_string()),
            tags: tags.to_vec(),
            links: links.to_vec(),
            ..Default::default()
        };
        with_relaxed_fallback(&criteria, |c| self.search_segments(c))
    }

    pub fn search_todos(&self, criteria: &SearchCriteria) -> Result<Vec<TodoResult>> {
        let builder = self.query_builder().build_query(criteria);
        let query = builder.get_query();
        let parameters = builder.get_parameters();

        let conn = self.connect()?;

        let mut stmt = conn.prepare(query)?;

        // Convert parameters to rusqlite types
        let param_refs: Vec<Box<dyn rusqlite::ToSql>> = parameters
            .iter()
            .map(|p| -> Box<dyn rusqlite::ToSql> {
                match p {
                    Parameter::Text(s) => Box::new(s.clone()),
                    Parameter::Int(i) => Box::new(*i),
                }
            })
            .collect();

        let param_refs_slice: Vec<&dyn rusqlite::ToSql> =
            param_refs.iter().map(|p| p.as_ref()).collect();

        let rows = stmt.query_map(param_refs_slice.as_slice(), |row| {
            Ok(TodoResult {
                filename: row.get("filename")?,
                line_number: row.get("line_number")?,
                text: row.get("text")?,
                tags: row.get("tags").ok(),
                links: row.get("links").ok(),
                priority: row.get("priority").ok(),
                due_date: row.get("due").ok(),
                header_fields: row.get("header_fields").ok(),
                updated: row.get("updated").ok(),
            })
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }

        Ok(results)
    }

    pub fn search_notes(&self, criteria: &SearchCriteria) -> Result<Vec<NoteResult>> {
        let builder = self.query_builder().build_note_query(criteria);
        let query = builder.get_query();
        let parameters = builder.get_parameters();

        let conn = self.connect()?;

        let mut stmt = conn.prepare(query)?;

        // Convert parameters to rusqlite types
        let param_refs: Vec<Box<dyn rusqlite::ToSql>> = parameters
            .iter()
            .map(|p| -> Box<dyn rusqlite::ToSql> {
                match p {
                    Parameter::Text(s) => Box::new(s.clone()),
                    Parameter::Int(i) => Box::new(*i),
                }
            })
            .collect();

        let param_refs_slice: Vec<&dyn rusqlite::ToSql> =
            param_refs.iter().map(|p| p.as_ref()).collect();

        let rows = stmt.query_map(param_refs_slice.as_slice(), |row| {
            let body: Option<String> = row.get("body").ok();
            Ok(NoteResult {
                filename: row.get("filename")?,
                title: row.get("title").ok(),
                header_fields: row.get("header_fields").ok(),
                links: row.get("links").ok(),
                tags: row.get("tags").ok(),
                todo_count: row.get("todo_count")?,
                link_count: row.get("link_count")?,
                created: row.get("created").ok(),
                updated: row.get("updated").ok(),
                body_preview: body.as_deref().map(|b| first_n_lines(b, 3)),
                todos: Vec::new(),
            })
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        drop(stmt);

        // One extra batch query for todo entries across all matched notes,
        // rather than a query per note.
        if !results.is_empty() {
            let placeholders = results.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            let todo_query = format!(
                "SELECT filename, text, line_number, priority, due FROM todo_entries WHERE filename IN ({}) ORDER BY line_number",
                placeholders
            );
            let mut todo_stmt = conn.prepare(&todo_query)?;
            let filenames: Vec<&str> = results.iter().map(|n| n.filename.as_str()).collect();
            let todo_rows = todo_stmt.query_map(rusqlite::params_from_iter(filenames.iter()), |row| {
                Ok((
                    row.get::<_, String>("filename")?,
                    TodoSummary {
                        text: row.get("text")?,
                        line_number: row.get("line_number")?,
                        priority: row.get("priority").ok(),
                        due: row.get("due").ok(),
                    },
                ))
            })?;

            let mut todos_by_file: std::collections::HashMap<String, Vec<TodoSummary>> =
                std::collections::HashMap::new();
            for row in todo_rows {
                let (filename, summary) = row?;
                todos_by_file.entry(filename).or_default().push(summary);
            }

            for note in &mut results {
                if let Some(list) = todos_by_file.remove(&note.filename) {
                    note.todos = list;
                }
            }
        }

        Ok(results)
    }

    pub fn search_segments(&self, criteria: &SearchCriteria) -> Result<Vec<SegmentResult>> {
        let builder = self.query_builder().build_segment_query(criteria);
        let query = builder.get_query();
        let parameters = builder.get_parameters();

        let conn = self.connect()?;

        let mut stmt = conn.prepare(query)?;

        let param_refs: Vec<Box<dyn rusqlite::ToSql>> = parameters
            .iter()
            .map(|p| -> Box<dyn rusqlite::ToSql> {
                match p {
                    Parameter::Text(s) => Box::new(s.clone()),
                    Parameter::Int(i) => Box::new(*i),
                }
            })
            .collect();

        let param_refs_slice: Vec<&dyn rusqlite::ToSql> =
            param_refs.iter().map(|p| p.as_ref()).collect();

        let rows = stmt.query_map(param_refs_slice.as_slice(), |row| {
            Ok(SegmentResult {
                filename: row.get("filename")?,
                start_line: row.get("start_line")?,
                end_line: row.get("end_line")?,
                heading_level: row.get("heading_level").ok(),
                text: row.get("text")?,
                breadcrumb: row.get("breadcrumb")?,
                updated: row.get("updated").ok(),
                similarity: None,
            })
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }

        Ok(results)
    }

    /// Rank segments by cosine similarity of their stored embedding against
    /// `phrase_embedding`, optionally restricted to segments with the given
    /// tags/links (same AND-of-EXISTS semantics as `search_segments`'
    /// `--tags`/`--links`). Segments with no embedding yet are excluded, not
    /// scored as zero, and so are bare headings: with so little text they
    /// come out close to any short phrase. Ranking happens in Rust, not SQL - SQLite has no
    /// vector ops, and a brute-force scan is fine at note-vault scale.
    pub fn search_similar_segments(
        &self,
        phrase_embedding: &[f32],
        tags: &[String],
        links: &[String],
        limit: usize,
    ) -> Result<Vec<(SegmentResult, f32)>> {
        let builder = self.query_builder().build_segment_similarity_query(tags, links);
        let query = builder.get_query();
        let parameters = builder.get_parameters();

        let conn = self.connect()?;

        let mut stmt = conn.prepare(query)?;

        let param_refs: Vec<Box<dyn rusqlite::ToSql>> = parameters
            .iter()
            .map(|p| -> Box<dyn rusqlite::ToSql> {
                match p {
                    Parameter::Text(s) => Box::new(s.clone()),
                    Parameter::Int(i) => Box::new(*i),
                }
            })
            .collect();

        let param_refs_slice: Vec<&dyn rusqlite::ToSql> =
            param_refs.iter().map(|p| p.as_ref()).collect();

        let rows = stmt.query_map(param_refs_slice.as_slice(), |row| {
            let embedding_bytes: Vec<u8> = row.get("embedding")?;
            Ok((
                SegmentResult {
                    filename: row.get("filename")?,
                    start_line: row.get("start_line")?,
                    end_line: row.get("end_line")?,
                    heading_level: row.get("heading_level").ok(),
                    text: row.get("text")?,
                    breadcrumb: row.get("breadcrumb")?,
                    updated: row.get("updated").ok(),
                    similarity: None,
                },
                embedding_bytes,
            ))
        })?;

        let mut scored: Vec<(SegmentResult, f32)> = Vec::new();
        for row in rows {
            let (mut result, embedding_bytes) = row?;
            if is_bare_heading(&result) {
                continue;
            }
            let embedding = crate::embeddings::bytes_to_embedding(&embedding_bytes);
            let score = crate::embeddings::best_chunk_similarity(phrase_embedding, &embedding);
            result.similarity = Some(score);
            scored.push((result, score));
        }

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit);

        Ok(scored)
    }

    /// Parse an Obsidian-like query string and return matching notes.
    ///
    /// This is a convenience method that combines `parse_query` and `search_notes`
    /// into a single call. Each result includes the note's filename, title,
    /// created timestamp, and updated timestamp.
    ///
    /// # Arguments
    ///
    /// * `query_str` - An Obsidian-like query string supporting words, `[[links]]`,
    ///   `#tags`, `[attributes]`, and `(OR groups)`.
    ///
    /// # Returns
    ///
    /// * `Ok(Vec<NoteResult>)` - Matching notes with filename, title, created, updated
    /// * `Err(String)` - If the query is invalid or a database error occurs
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// let service = DatabaseService::new("notes.db");
    /// let notes = service.search_notes_by_query("#urgent [created:2026-01-01]")?;
    /// for note in notes {
    ///     println!("{} - {}", note.filename, note.title.unwrap_or_default());
    /// }
    /// ```
    pub fn search_notes_by_query(
        &self,
        query_str: &str,
    ) -> std::result::Result<Vec<NoteResult>, String> {
        let expr = self.parse_query(query_str).map_err(|e| format!("Query parse error: {}", e))?;
        let criteria = SearchCriteria {
            database_path: self.database_path.clone(),
            query_expr: Some(expr),
            ..Default::default()
        };
        self.search_notes(&criteria)
            .map_err(|e| format!("Database error: {}", e))
    }
}

/// Run `search`; if it finds nothing and the criteria hold a multi-word
/// text search, retry matching any of the words instead of all. Returns the
/// results and whether the looser search was used.
pub fn with_relaxed_fallback<T>(
    criteria: &SearchCriteria,
    search: impl Fn(&SearchCriteria) -> Result<Vec<T>>,
) -> Result<(Vec<T>, bool)> {
    let results = search(criteria)?;
    if results.is_empty() {
        if let Some(relaxed) = criteria.relaxed() {
            let results = search(&relaxed)?;
            let used = !results.is_empty();
            return Ok((results, used));
        }
    }
    Ok((results, false))
}

/// Whether `segment` is a heading with no words below it.
fn is_bare_heading(segment: &SegmentResult) -> bool {
    segment.heading_level.is_some()
        && !segment
            .text
            .trim_start()
            .lines()
            .skip(1)
            .any(|line| line.contains(char::is_alphanumeric))
}

/// Give each segment in `to` the similarity it has in `from`.
fn copy_similarity(from: &[SegmentResult], to: &mut [SegmentResult]) {
    let known: std::collections::HashMap<(&str, i32), Option<f32>> = from
        .iter()
        .map(|seg| ((seg.filename.as_str(), seg.start_line), seg.similarity))
        .collect();
    for seg in to {
        seg.similarity = known
            .get(&(seg.filename.as_str(), seg.start_line))
            .copied()
            .flatten();
    }
}

/// Whether `phrase` has at most three words, not counting punctuation.
pub fn is_short(phrase: &str) -> bool {
    phrase
        .split_whitespace()
        .filter(|w| w.contains(char::is_alphanumeric))
        .count()
        <= 3
}

/// Reciprocal rank fusion of several best-first segment lists: each list
/// contributes 1 / (60 + rank) for every segment in it. 60 is the usual
/// constant - it keeps one list's top hit from drowning out the others.
fn fuse_rankings(lists: &[Vec<SegmentResult>]) -> Vec<(SegmentResult, f32)> {
    const K: f32 = 60.0;
    let mut scores: std::collections::HashMap<(String, i32), (SegmentResult, f32)> =
        std::collections::HashMap::new();
    for list in lists {
        for (rank, seg) in list.iter().enumerate() {
            let entry = scores
                .entry((seg.filename.clone(), seg.start_line))
                .or_insert_with(|| (seg.clone(), 0.0));
            entry.1 += 1.0 / (K + rank as f32 + 1.0);
        }
    }
    let mut fused: Vec<(SegmentResult, f32)> = scores.into_values().collect();
    fused.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.filename.cmp(&b.0.filename))
            .then_with(|| a.0.start_line.cmp(&b.0.start_line))
    });
    fused
}

/// Replace SQLite's ASCII-only `LOWER()` with Unicode lowercasing, so
/// case-insensitive tag/link/attribute matching works for `Ü`, `Ä`, etc.
/// Non-text values keep the built-in behavior of becoming text.
fn register_unicode_lower(conn: &Connection) -> Result<()> {
    use rusqlite::functions::FunctionFlags;
    use rusqlite::types::{Value, ValueRef};
    conn.create_scalar_function(
        "lower",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            Ok(match ctx.get_raw(0) {
                ValueRef::Text(t) => Value::Text(
                    crate::markdown_parser::compose_umlauts(&String::from_utf8_lossy(t))
                        .to_lowercase(),
                ),
                ValueRef::Integer(i) => Value::Text(i.to_string()),
                ValueRef::Real(f) => Value::Text(format!("{:?}", f)),
                ValueRef::Null => Value::Null,
                ValueRef::Blob(b) => Value::Blob(b.to_vec()),
            })
        },
    )
}

impl TodoResult {
    pub fn formatted_string(
        &self,
        format: &Option<String>,
        absolute_path: bool,
        base_path: &str,
    ) -> String {
        let filename = if absolute_path {
            Path::new(base_path)
                .join(&self.filename)
                .to_string_lossy()
                .to_string()
        } else {
            self.filename.clone()
        };

        match format {
            Some(f) if !f.is_empty() => self.apply_format(f, &filename),
            _ => format!("\"{}\":{} {}", filename, self.line_number, self.text),
        }
    }

    fn apply_format(&self, format: &str, filename: &str) -> String {
        expand_placeholders(format, |placeholder| {
            self.resolve_placeholder(placeholder, filename)
        })
    }

    fn resolve_placeholder(&self, placeholder: &str, filename: &str) -> String {
        match placeholder.to_lowercase().as_str() {
            "filename" => filename.to_string(),
            "line_number" => self.line_number.to_string(),
            "text" => self.text.clone(),
            "priority" => self.priority.clone().unwrap_or_default(),
            "due_date" => self.due_date.clone().unwrap_or_default(),
            "tags" => self.tags.clone().unwrap_or_default(),
            "links" => self.links.clone().unwrap_or_default(),
            _ => {
                if placeholder.to_lowercase().starts_with("attr:") {
                    let attr_name = &placeholder[5..];
                    attribute_from_header(&self.header_fields, attr_name)
                } else {
                    format!("{{{}}}", placeholder)
                }
            }
        }
    }
}

impl SegmentResult {
    pub fn formatted_string(
        &self,
        format: &Option<String>,
        absolute_path: bool,
        base_path: &str,
    ) -> String {
        let filename = if absolute_path {
            Path::new(base_path)
                .join(&self.filename)
                .to_string_lossy()
                .to_string()
        } else {
            self.filename.clone()
        };

        match format {
            Some(f) if !f.is_empty() => self.apply_format(f, &filename),
            // Internal newlines (a segment's header plus its body text) are
            // joined with " / " for a scannable single line. The breadcrumb
            // is shown up front so nested segments are identifiable without
            // needing a custom --format.
            _ => format!(
                "\"{}\":{} [{}] {}",
                filename,
                self.start_line,
                self.breadcrumb,
                self.text.replace('\n', " / ")
            ),
        }
    }

    fn apply_format(&self, format: &str, filename: &str) -> String {
        expand_placeholders(format, |placeholder| {
            self.resolve_placeholder(placeholder, filename)
        })
    }

    fn resolve_placeholder(&self, placeholder: &str, filename: &str) -> String {
        match placeholder.to_lowercase().as_str() {
            "filename" => filename.to_string(),
            "line" | "start_line" => self.start_line.to_string(),
            "end_line" => self.end_line.to_string(),
            "text" => self.text.replace('\n', " / "),
            "heading_level" => self
                .heading_level
                .map(|l| l.to_string())
                .unwrap_or_default(),
            "breadcrumb" => self.breadcrumb.clone(),
            "similarity" => self
                .similarity
                .map(|s| format!("{s:.2}"))
                .unwrap_or_default(),
            "updated" => self.updated.map(format_timestamp).unwrap_or_default(),
            _ => format!("{{{}}}", placeholder),
        }
    }
}

pub(crate) fn format_timestamp(unix_secs: i64) -> String {
    match DateTime::from_timestamp(unix_secs, 0) {
        Some(dt) => dt
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => unix_secs.to_string(),
    }
}

impl NoteResult {
    pub fn formatted_string(
        &self,
        format: &Option<String>,
        absolute_path: bool,
        base_path: &str,
    ) -> String {
        let filename = if absolute_path {
            Path::new(base_path)
                .join(&self.filename)
                .to_string_lossy()
                .to_string()
        } else {
            self.filename.clone()
        };

        match format {
            Some(f) if !f.is_empty() => self.apply_format(f, &filename),
            _ => format!(
                "{} [{} todos, {} links]",
                filename, self.todo_count, self.link_count
            ),
        }
    }

    fn apply_format(&self, format: &str, filename: &str) -> String {
        expand_placeholders(format, |placeholder| {
            self.resolve_placeholder(placeholder, filename)
        })
    }

    fn resolve_placeholder(&self, placeholder: &str, filename: &str) -> String {
        match placeholder.to_lowercase().as_str() {
            "filename" => filename.to_string(),
            "title" => self.title.clone().unwrap_or_default(),
            "todo_count" => self.todo_count.to_string(),
            "link_count" => self.link_count.to_string(),
            "links" => self.links.clone().unwrap_or_default(),
            "tags" => self.tags.clone().unwrap_or_default(),
            "fields" => self.header_fields.clone().unwrap_or_default(),
            "created" => self.created.map(format_timestamp).unwrap_or_default(),
            "updated" => self.updated.map(format_timestamp).unwrap_or_default(),
            _ => {
                if placeholder.to_lowercase().starts_with("attr:") {
                    let attr_name = &placeholder[5..];
                    attribute_from_header(&self.header_fields, attr_name)
                } else {
                    format!("{{{}}}", placeholder)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(filename: &str, text: &str) -> SegmentResult {
        SegmentResult {
            filename: filename.to_string(),
            start_line: 1,
            end_line: 2,
            heading_level: text.starts_with('#').then_some(1),
            text: text.to_string(),
            breadcrumb: String::new(),
            updated: None,
            similarity: None,
        }
    }

    #[test]
    fn test_is_bare_heading() {
        for text in ["# Title", "## Subtitle\n\n", "#\n- \n\n---\n", "# {{title}}\n"] {
            assert!(is_bare_heading(&seg("a.md", text)), "{text:?}");
        }
        for text in ["# Title\n\nText", "# T\n- ä", "no heading", "#include <x.h>\nint a;"] {
            assert!(!is_bare_heading(&seg("a.md", text)), "{text:?}");
        }
        // Code has no heading level, even if it starts with a `#`.
        let mut code = seg("a.c", "#define X 1");
        code.heading_level = None;
        assert!(!is_bare_heading(&code));
    }

    #[test]
    fn test_short_search_is_by_word_only() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::TempDir::new()?;
        let db_path = dir.path().join("test.db");
        let conn = Connection::open(&db_path)?;
        crate::markdown_parser::init_database_schema(&conn)?;
        conn.execute_batch(
            "INSERT INTO markdown_data (filename, updated) VALUES ('a.md', 0), ('b.md', 0);
             INSERT INTO segments (filename, start_line, end_line, text, breadcrumb)
             VALUES ('a.md', 1, 2, 'red apple', ''), ('b.md', 1, 2, 'green apple', '');",
        )?;
        let db = DatabaseService::new(db_path.to_str().unwrap());
        let found = |phrase: &str| -> Result<Vec<String>> {
            let results = db.search_hybrid(phrase, &[], &[], 10)?;
            assert!(results.iter().all(|(s, _)| s.similarity.is_none()));
            let mut names: Vec<_> = results.into_iter().map(|(s, _)| s.filename).collect();
            names.sort();
            Ok(names)
        };
        assert_eq!(found("dune")?, [""; 0]);
        assert_eq!(found("apple")?, ["a.md", "b.md"]);
        assert_eq!(found("red - apple")?, ["a.md"]);
        assert_eq!(found("red pear")?, ["a.md"]); // no section has both
        Ok(())
    }

    #[test]
    fn test_is_short() {
        assert!(is_short("dune"));
        assert!(is_short("one two - three"));
        assert!(!is_short("one two three four"));
    }

    #[test]
    fn test_similarity_of_keyword_results() {
        let mut close = seg("a.md", "x");
        close.similarity = Some(0.456);
        let mut keyword = [seg("a.md", "x"), seg("b.md", "x")];
        copy_similarity(&[close], &mut keyword);
        let shown = keyword.map(|s| s.formatted_string(&Some("<{similarity}>".into()), false, ""));
        assert_eq!(shown, ["<0.46>", "<>"]);
    }

    #[test]
    fn test_similar_segments_leaves_out_bare_headings() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::TempDir::new()?;
        let db_path = dir.path().join("test.db");
        let conn = Connection::open(&db_path)?;
        crate::markdown_parser::init_database_schema(&conn)?;
        conn.execute_batch(
            "INSERT INTO markdown_data (filename, updated) VALUES ('a.md', 0);
             INSERT INTO segments (filename, start_line, end_line, heading_level, text, breadcrumb)
             VALUES ('a.md', 1, 2, 1, '# Empty', ''), ('a.md', 3, 5, 1, '# Full' || char(10) || 'Text', '');",
        )?;
        let vector = [1.0, 0.0];
        conn.execute(
            "UPDATE segments SET embedding = ?1",
            [crate::embeddings::embedding_to_bytes(&vector)],
        )?;
        let results = DatabaseService::new(db_path.to_str().unwrap())
            .search_similar_segments(&vector, &[], &[], 10)?;
        let lines: Vec<i32> = results.iter().map(|(s, _)| s.start_line).collect();
        assert_eq!(lines, [3]);
        Ok(())
    }
}
