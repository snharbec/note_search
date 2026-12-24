use std::path::Path;
use std::process;

pub fn handle_backlinks(
    database: &str,
    sources: &[String],
    filename: &str,
    markdown: bool,
    blocks: bool,
) {
    let db_path = Path::new(database);

    crate::commands::require_db_exists(db_path, database);

    if blocks {
        match get_backlink_blocks(db_path, filename, sources) {
            Ok(blocks) => println!(
                "{}",
                serde_json::to_string(&blocks).expect("backlink blocks serialize")
            ),
            Err(e) => {
                eprintln!("Error getting backlinks: {}", e);
                process::exit(1);
            }
        }
        return;
    }

    match get_backlinks(db_path, filename, sources) {
        Ok(backlinks) => {
            for doc in backlinks {
                if markdown {
                    println!("[{}]({})", doc, doc);
                } else {
                    println!("{}", doc);
                }
            }
        }
        Err(e) => {
            eprintln!("Error getting backlinks: {}", e);
            process::exit(1);
        }
    }
}

/// Decides whether a link (as stored in `note_links`) points at a target
/// note: by file name, stem, a near-identical spelling, or one of the
/// target's frontmatter aliases.
struct LinkMatcher {
    file: String,
    base: String,
    aliases: std::collections::HashSet<String>,
}

impl LinkMatcher {
    fn new(
        conn: &rusqlite::Connection,
        target_filename: &str,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        use std::collections::HashSet;

        let target_base = Path::new(target_filename)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| target_filename.to_string());

        // Normalized forms for matching: lowercase, underscores→spaces
        let file = target_filename.to_lowercase().replace('_', " ");
        let base = target_base.to_lowercase().replace('_', " ");

        // Other names the target is known by (frontmatter `aliases:`). Its
        // stem is stored alongside the aliases, so look the note up by stem.
        let mut alias_rows: Vec<(String, String)> = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT filename, alias FROM note_aliases")?;
            for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
                alias_rows.push(row?);
            }
        }
        let aliased_files: HashSet<&str> = alias_rows
            .iter()
            .filter(|(_, alias)| alias.to_lowercase().replace('_', " ") == base)
            .map(|(f, _)| f.as_str())
            .collect();
        let aliases: HashSet<String> = alias_rows
            .iter()
            .filter(|(f, _)| aliased_files.contains(f.as_str()))
            .map(|(_, alias)| alias.to_lowercase().replace('_', " "))
            .collect();

        Ok(LinkMatcher {
            file,
            base,
            aliases,
        })
    }

    fn matches(&self, link: &str) -> bool {
        // Fuzzy match threshold (0.0-1.0, higher = stricter)
        // Using 0.98 to require near-exact matches and avoid false positives
        // with names that share common prefixes like "Jürgen_"
        const FUZZY_THRESHOLD: f64 = 0.98;

        let normalized_link = link.to_lowercase().replace('_', " ");

        // Exact match
        if normalized_link == self.file || normalized_link == self.base {
            return true;
        }

        // Also try matching against the raw link (without lowering, for Unicode chars)
        let space_link = link.replace('_', " ");
        if space_link == self.file || space_link == self.base {
            return true;
        }

        // Fuzzy match using Jaro-Winkler similarity
        if strsim::jaro_winkler(&normalized_link, &self.file) >= FUZZY_THRESHOLD
            || strsim::jaro_winkler(&normalized_link, &self.base) >= FUZZY_THRESHOLD
        {
            return true;
        }

        self.aliases.contains(&normalized_link)
    }
}

/// Notes linking to `target_filename`, newest first, limited to the named
/// data sources (empty = all). The target may be in any source.
pub fn get_backlinks(
    db_path: &Path,
    target_filename: &str,
    sources: &[String],
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    use std::collections::HashSet;

    let conn = crate::commands::open_db_with_schema(db_path)?;
    let mut backlinks = HashSet::new();
    let matcher = LinkMatcher::new(&conn, target_filename)?;

    // note_links aggregates every link found in a note's body (which includes
    // todo lines, since todos are just regular body text), so a single scan
    // over it covers what previously required separately scanning
    // markdown_data.links and todo_entries.links.
    let mut stmt = conn.prepare(&format!(
        "SELECT filename, link FROM note_links WHERE {}",
        crate::sources::filter_sql("filename", sources)
    ))?;
    let rows = stmt.query_map([], |row| {
        let filename: String = row.get(0)?;
        let link: String = row.get(1)?;
        Ok((filename, link))
    })?;

    for row in rows {
        let (doc_filename, link) = row?;
        if matcher.matches(&link) {
            backlinks.insert(doc_filename);
        }
    }

    // The target document should never appear in its own backlink list
    backlinks.remove(target_filename);

    // Fetch updated timestamps and sort by modified time (newest first)
    let mut result: Vec<(i64, String)> = Vec::new();
    if !backlinks.is_empty() {
        let placeholders: Vec<String> = backlinks.iter().map(|_| "?".to_string()).collect();
        let query = format!(
            "SELECT filename, updated FROM markdown_data WHERE filename IN ({})",
            placeholders.join(",")
        );
        let mut stmt = conn.prepare(&query)?;
        let params: Vec<&dyn rusqlite::ToSql> = backlinks
            .iter()
            .map(|s| s as &dyn rusqlite::ToSql)
            .collect();

        let rows = stmt.query_map(params.as_slice(), |row| {
            let filename: String = row.get(0)?;
            let updated: i64 = row.get(1)?;
            Ok((updated, filename))
        })?;
        for row in rows {
            result.push(row?);
        }
    }

    result.sort_by(|a, b| b.0.cmp(&a.0));

    Ok(result.into_iter().map(|(_, f)| f).collect())
}

/// A section (segment) of a note that links to the target note.
#[derive(Debug, serde::Serialize)]
pub struct BacklinkBlock {
    pub filename: String,
    pub start_line: i64,
    pub end_line: i64,
    pub breadcrumb: String,
    pub text: String,
}

/// The sections of every backlinking note whose own text links to
/// `target_filename`, notes newest first, sections in file order. A note
/// whose link isn't in any section's text (e.g. only in its frontmatter)
/// gets one entry with empty text at line 1.
pub fn get_backlink_blocks(
    db_path: &Path,
    target_filename: &str,
    sources: &[String],
) -> Result<Vec<BacklinkBlock>, Box<dyn std::error::Error>> {
    use crate::markdown_parser::{convert_dates_to_wiki_links, extract_links};

    let files = get_backlinks(db_path, target_filename, sources)?;
    let conn = crate::commands::open_db_with_schema(db_path)?;
    let matcher = LinkMatcher::new(&conn, target_filename)?;
    let mut stmt = conn.prepare(
        "SELECT start_line, end_line, breadcrumb, text FROM segments
         WHERE filename = ?1 ORDER BY start_line",
    )?;

    let mut blocks = Vec::new();
    for file in files {
        let before = blocks.len();
        let rows = stmt.query_map([&file], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?))
        })?;
        for row in rows {
            let (start_line, end_line, breadcrumb, text) = row?;
            // Segment links cascade from the whole document, so look at the
            // section's own text to find where the link actually is.
            if extract_links(&convert_dates_to_wiki_links(&text))
                .iter()
                .any(|link| matcher.matches(link))
            {
                blocks.push(BacklinkBlock {
                    filename: file.clone(),
                    start_line,
                    end_line,
                    breadcrumb,
                    text,
                });
            }
        }
        if blocks.len() == before {
            blocks.push(BacklinkBlock {
                filename: file.clone(),
                start_line: 1,
                end_line: 1,
                breadcrumb: file.clone(),
                text: String::new(),
            });
        }
    }
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown_parser::{write_markdown_data_to_sqlite, Header, MarkdownData};
    use std::collections::HashMap;
    use tempfile::TempDir;

    #[test]
    fn test_get_backlinks() -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = TempDir::new()?;
        let db_path = temp_dir.path().join("test.db");

        // doc1 links to target
        let doc1 = MarkdownData {
            filename: "doc1.md".to_string(),
            created: 1234567890,
            updated: 1234567890,
            title: "Doc 1".to_string(),
            header: Header {
                fields: HashMap::new(),
            },
            todo: vec![],
            link: vec!["target".to_string()],
            body: "".to_string(),
            segments: vec![],
            tags: vec![],
        };

        // doc2 does not link to target
        let doc2 = MarkdownData {
            filename: "doc2.md".to_string(),
            created: 1234567890,
            updated: 1234567890,
            title: "Doc 2".to_string(),
            header: Header {
                fields: HashMap::new(),
            },
            todo: vec![],
            link: vec!["other".to_string()],
            body: "".to_string(),
            segments: vec![],
            tags: vec![],
        };

        // target note
        let target = MarkdownData {
            filename: "target.md".to_string(),
            created: 1234567890,
            updated: 1234567890,
            title: "Target".to_string(),
            header: Header {
                fields: HashMap::new(),
            },
            todo: vec![],
            link: vec![],
            body: "".to_string(),
            segments: vec![],
            tags: vec![],
        };

        write_markdown_data_to_sqlite(&doc1, &db_path)?;
        write_markdown_data_to_sqlite(&doc2, &db_path)?;
        write_markdown_data_to_sqlite(&target, &db_path)?;

        let backlinks = get_backlinks(&db_path, "target.md", &[])?;
        assert_eq!(backlinks.len(), 1);
        assert_eq!(backlinks[0], "doc1.md");

        Ok(())
    }

    #[test]
    fn test_get_backlink_blocks() -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = TempDir::new()?;
        let notes = temp_dir.path().join("notes");
        std::fs::create_dir_all(&notes)?;
        let db_path = temp_dir.path().join("test.db");

        std::fs::write(
            notes.join("meeting.md"),
            "---\ntitle: Meeting\n---\n# Intro\nNothing here\n## Topic\nTalked about [[target]]\n# Other\nNo link\n",
        )?;
        std::fs::write(
            notes.join("front.md"),
            "---\nproject: \"[[target]]\"\n---\nBody\n",
        )?;
        std::fs::write(notes.join("unrelated.md"), "# A\n[[other]]\n")?;
        crate::markdown_parser::parse_markdown_directory(&notes, &db_path)?;

        // Works for a target note that doesn't exist yet.
        let blocks = get_backlink_blocks(&db_path, "target.md", &[])?;
        let meeting: Vec<_> = blocks
            .iter()
            .filter(|b| b.filename == "meeting.md")
            .collect();
        assert_eq!(meeting.len(), 1);
        assert_eq!(meeting[0].start_line, 6);
        assert!(meeting[0].text.contains("Talked about [[target]]"));
        assert_eq!(meeting[0].breadcrumb, "meeting.md > Intro");

        let front: Vec<_> = blocks.iter().filter(|b| b.filename == "front.md").collect();
        assert_eq!(front.len(), 1);
        assert_eq!(front[0].start_line, 1);
        assert!(front[0].text.is_empty());

        assert!(blocks.iter().all(|b| b.filename != "unrelated.md"));
        Ok(())
    }
}
