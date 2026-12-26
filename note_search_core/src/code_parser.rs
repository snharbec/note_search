//! Reads the files of a source marked as code (`[Code]` in the config) into
//! the same [`MarkdownData`] a note becomes.
//!
//! As for documents, nothing in them is a tag, todo or link, READMEs
//! included. Line numbers are those of the file, so results open in place.

use crate::commands::mapping::MappingConfig;
use crate::document_parser::{clean, extension, seconds};
use crate::markdown_parser::{self, Header, MarkdownData, Segment};
use crate::sources::Source;
use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};

/// Larger files are generated or data.
const MAX_FILE_BYTES: u64 = 500_000;
/// Average characters per line from which a file counts as minified.
const MAX_AVERAGE_LINE: usize = 300;

/// A section is cut at the next top-level definition once it has this many
/// lines, so short ones share a section,
const MIN_SECTION_LINES: usize = 10;
/// at any blank line once it has this many, e.g. inside a long class,
const LONG_SECTION_LINES: usize = 40;
/// and anywhere after this many.
const MAX_SECTION_LINES: usize = 80;

/// The `language` attribute for `path`; `None` if it is not indexed.
fn language(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    if name.contains(".min.") || name.ends_with("-lock.yaml") {
        return None;
    }
    match name {
        "Makefile" | "makefile" | "GNUmakefile" => return Some("make"),
        "Dockerfile" | "Containerfile" => return Some("dockerfile"),
        "CMakeLists.txt" => return Some("cmake"),
        "Jenkinsfile" => return Some("groovy"),
        _ => {}
    }
    Some(match extension(path).as_str() {
        "rs" => "rust",
        "py" | "pyi" => "python",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "vue" => "vue",
        "svelte" => "svelte",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "m" | "mm" => "objective-c",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "groovy" | "gradle" => "groovy",
        "scala" => "scala",
        "go" => "go",
        "swift" => "swift",
        "rb" => "ruby",
        "php" => "php",
        "pl" | "pm" => "perl",
        "lua" => "lua",
        "el" => "elisp",
        "clj" | "cljs" => "clojure",
        "hs" => "haskell",
        "ml" | "mli" => "ocaml",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "r" => "r",
        "jl" => "julia",
        "dart" => "dart",
        "zig" => "zig",
        "nix" => "nix",
        "vim" => "vim",
        "sh" | "bash" | "zsh" | "fish" => "shell",
        "ps1" => "powershell",
        "sql" => "sql",
        "proto" => "protobuf",
        "cmake" => "cmake",
        "mk" => "make",
        "tf" => "terraform",
        "html" | "htm" => "html",
        "css" | "scss" | "less" => "css",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" => "markdown",
        _ => return None,
    })
}

/// The files of `dir` to index, without hidden ones and those ignored by
/// `.gitignore`.
pub fn code_files(dir: &Path) -> Vec<PathBuf> {
    ignore::WalkBuilder::new(dir)
        .require_git(false)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter(|entry| language(entry.path()).is_some())
        .filter(|entry| entry.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES))
        .map(|entry| entry.into_path())
        .collect()
}

/// Parse the source file at `path`; `None` if it is binary or minified.
pub fn parse_code(
    path: &Path,
    source: &Source,
    mapping_config: &MappingConfig,
) -> Result<Option<MarkdownData>, Box<dyn Error>> {
    let language = language(path).ok_or("not a source file")?;
    let bytes = std::fs::read(path)?;
    let body = String::from_utf8_lossy(&bytes);
    if body.contains('\0') || body.len() > MAX_AVERAGE_LINE * (body.lines().count() + 1) {
        return Ok(None);
    }
    let body = clean(&body);

    let relative = path.strip_prefix(&source.dir)?.to_string_lossy().to_string();
    let display = source.display_path(&relative);
    let mut segments = if language == "markdown" {
        markdown_parser::extract_segments(&body, &display, &[], &[])
    } else {
        code_segments(&body, &display)
    };
    for segment in &mut segments {
        segment.tags.clear();
        segment.links.clear();
    }

    let mut fields: HashMap<String, serde_json::Value> = HashMap::from([
        ("type".to_string(), "code".into()),
        ("language".to_string(), language.into()),
        ("format".to_string(), extension(path).into()),
    ]);
    mapping_config.apply_to_attributes(&mut fields);

    let file = std::fs::metadata(path)?;
    let updated = seconds(file.modified().ok()).unwrap_or(0);
    Ok(Some(MarkdownData {
        filename: source.stored_filename(&relative),
        created: seconds(file.created().ok()).unwrap_or(updated),
        updated,
        title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
        header: Header { fields },
        todo: Vec::new(),
        link: Vec::new(),
        body,
        segments,
        tags: Vec::new(),
    }))
}

/// Split code at blank lines, preferably between top-level definitions.
/// Works by layout alone, so it needs no knowledge of the language.
fn code_segments(body: &str, breadcrumb: &str) -> Vec<Segment> {
    let lines: Vec<&str> = body.lines().collect();
    let mut segments = Vec::new();
    let mut start = 0;
    for i in 1..=lines.len() {
        let length = i - start;
        let cut = i == lines.len() || length >= MAX_SECTION_LINES || {
            let after_blank = lines[i - 1].trim().is_empty() && !lines[i].trim().is_empty();
            // Not a closing `}`, `)` or `end` of what came before.
            let top_level = lines[i].starts_with(|c: char| !c.is_whitespace() && !"})]".contains(c))
                && lines[i].trim() != "end";
            after_blank
                && (length >= LONG_SECTION_LINES || (top_level && length >= MIN_SECTION_LINES))
        };
        if !cut {
            continue;
        }
        let first = (start..i).find(|&n| !lines[n].trim().is_empty());
        if let Some(first) = first {
            let text = lines[first..i].join("\n").trim_end().to_string();
            segments.push(Segment {
                start_line: first + 1,
                end_line: first + text.lines().count(),
                heading_level: None,
                text,
                breadcrumb: breadcrumb.to_string(),
                tags: Vec::new(),
                links: Vec::new(),
            });
        }
        start = i;
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_code_segments() {
        let function = |name: &str, lines: usize| {
            format!("fn {name}() {{\n{}}}\n", "    x;\n".repeat(lines - 2))
        };
        // Two short ones share a section, the next starts its own.
        let body = format!(
            "\n{}\n{}\n{}",
            function("a", 4),
            function("b", 6),
            function("c", 12)
        );
        let segments = code_segments(&body, "src/a.rs");
        let lines: Vec<(usize, usize)> =
            segments.iter().map(|s| (s.start_line, s.end_line)).collect();
        assert_eq!(lines, [(2, 12), (14, 25)]);
        assert!(segments[0].text.starts_with("fn a()") && segments[0].text.contains("fn b()"));
        assert!(segments[1].text.starts_with("fn c()"));

        // A long class is cut at a blank line inside, a wall of text anywhere.
        let class = format!("class A {{\n{}}}\n", "  void m() {\n    x;\n  }\n\n".repeat(25));
        let starts: Vec<usize> = code_segments(&class, "A").iter().map(|s| s.start_line).collect();
        assert_eq!(starts, [1, 42, 82]);
        assert_eq!(code_segments(&"x;\n".repeat(200), "x").len(), 3);
        assert!(code_segments("\n\n", "x").is_empty());
    }

    #[test]
    fn test_code_files_respects_gitignore() {
        let dir = tempfile::TempDir::new().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".gitignore", "target\n");
        for name in ["src/main.rs", "Makefile", "README.md"] {
            write(name, "x");
        }
        for name in ["target/out.rs", ".git/x.py", "a.min.js", "logo.png", "data.json"] {
            write(name, "x");
        }
        write("big.sql", &"x\n".repeat(300_000));
        let mut files: Vec<String> = code_files(dir.path())
            .iter()
            .map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().to_string())
            .collect();
        files.sort();
        assert_eq!(files, ["Makefile", "README.md", "src/main.rs"]);
    }

    #[test]
    fn test_parse_code() {
        let dir = tempfile::TempDir::new().unwrap();
        let source = Source::code("src", dir.path());
        let config = MappingConfig {
            mappings: HashMap::new(),
            tag_aliases: HashMap::new(),
        };
        let parse = |name: &str, text: &str| {
            std::fs::write(dir.path().join(name), text).unwrap();
            parse_code(&dir.path().join(name), &source, &config).unwrap()
        };
        let data = parse("a.py", "#1 [[x]] #tag\n# - [ ] todo\ndef f():\r\n    pass\n").unwrap();
        assert_eq!(data.title, "a.py");
        assert_eq!(data.header.fields["type"], "code");
        assert_eq!(data.header.fields["language"], "python");
        assert_eq!(data.segments[0].breadcrumb, "src/a.py");
        assert!(data.segments[0].text.ends_with("def f():\n    pass"));

        let readme = parse("README.md", "---\na: b\n---\n# A\n#tag [[x]]\n## B\n- [ ] todo\n").unwrap();
        assert_eq!(readme.segments.last().unwrap().start_line, 6);
        for data in [data, readme] {
            assert!(data.tags.is_empty() && data.link.is_empty() && data.todo.is_empty());
            assert!(data.segments.iter().all(|s| s.tags.is_empty() && s.links.is_empty()));
        }

        assert!(parse("b.js", "a\0b").is_none());
        assert!(parse("c.js", &"x".repeat(5000)).is_none());
    }
}
