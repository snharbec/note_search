//! Reads PDF, Word, Excel, image and email files into the same [`MarkdownData`] a
//! note becomes, so every search works on them too.
//!
//! Their text is not markdown: a `#1`, `[ ]` or `[[x]]` in a PDF is no tag,
//! todo or link. Sections are therefore built here, and only the file's own
//! keywords become tags.

use crate::commands::mapping::MappingConfig;
use crate::email_reader;
use crate::image_metadata;
use crate::markdown_parser::{self, Header, MarkdownData, Segment};
use crate::sources::Source;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::Value;
use std::collections::HashMap;
use std::error::Error;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// Rows per section of a spreadsheet, so a hit points at a part of the sheet.
const SHEET_SECTION_ROWS: usize = 50;
/// Rows read per sheet. Beyond that it is data, not something to search.
const MAX_SHEET_ROWS: usize = 10_000;

/// Metadata by attribute name, each with one or more values.
pub(crate) type Metadata = HashMap<String, Vec<String>>;

/// A part of a document: its heading line (without `#`) and text.
type Section = (String, String);

/// Lowercase extension of `path`.
pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

/// The `type` attribute for files with this extension; `None` if they are
/// not indexed.
fn document_type(extension: &str) -> Option<&'static str> {
    match extension {
        "pdf" | "docx" | "doc" => Some("document"),
        "xlsx" | "xlsm" | "xls" | "ods" => Some("spreadsheet"),
        "jpg" | "jpeg" | "png" | "tif" | "tiff" | "heic" | "webp" => Some("image"),
        "eml" | "emlx" | "msg" => Some("mail"),
        _ => None,
    }
}

/// Whether `path` is a file [`parse_document`] reads. `~$x.docx` is Office's
/// lock file for an open document.
pub fn is_document(path: &Path) -> bool {
    document_type(&extension(path)).is_some()
        && !path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("~$"))
}

pub(crate) fn is_image(path: &Path) -> bool {
    document_type(&extension(path)) == Some("image")
}

/// Parse the document at `path`. One that can't be read is reported and
/// still returned with its name and whatever metadata was found.
pub fn parse_document(
    path: &Path,
    source: &Source,
    mapping_config: &MappingConfig,
) -> Result<MarkdownData, Box<dyn Error>> {
    let relative = path.strip_prefix(&source.dir)?.to_string_lossy().to_string();
    let display = source.display_path(&relative);
    let extension = extension(path);
    let kind = document_type(&extension).ok_or("not a supported document")?;

    let (mut metadata, sections) = if kind == "mail" {
        let (metadata, body) = guarded(path, "email", || email_reader::read(path, &extension));
        (metadata, vec![(String::new(), body)])
    } else {
        (
            guarded(path, "metadata", || Ok(read_metadata(path, &extension))),
            guarded(path, "text", || read_sections(path, &extension)),
        )
    };

    for values in metadata.values_mut() {
        for value in values.iter_mut() {
            *value = clean(value).trim().to_string();
        }
        values.retain(|v| !v.is_empty());
    }
    metadata.retain(|_, values| !values.is_empty());

    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let title = metadata
        .get("title")
        .map(|v| v.join(" "))
        .unwrap_or_else(|| name.clone());
    let tags = keyword_tags(metadata.get("keywords"));

    // File dates are the fallback, as for notes.
    let file = std::fs::metadata(path)?;
    let modified = seconds(file.modified().ok()).unwrap_or(0);
    let born = seconds(file.created().ok()).unwrap_or(modified);
    let mut date = |key: &str, fallback: u64| -> u64 {
        let parsed = metadata.get(key).and_then(|v| parse_date(&v[0]));
        match parsed {
            Some(date) => {
                metadata.insert(key.to_string(), vec![date.format("%Y-%m-%d %H:%M").to_string()]);
                Local
                    .from_local_datetime(&date)
                    .earliest()
                    .and_then(|d| u64::try_from(d.timestamp()).ok())
                    .unwrap_or(fallback)
            }
            None => {
                metadata.remove(key);
                fallback
            }
        }
    };
    let updated = date("updated", modified);
    let created = date("created", born);

    // The file name and metadata lead the text, so words, phrases and
    // similarity find the file by them.
    let mut about = vec![name];
    if title != about[0] {
        about.push(title.clone());
    }
    let mut keys: Vec<&String> = metadata.keys().collect();
    keys.sort();
    for key in keys {
        if !matches!(key.as_str(), "title" | "created" | "updated") {
            about.push(format!("{}: {}", key, metadata[key].join(", ")));
        }
    }

    let mut body = String::new();
    let mut segments = Vec::new();
    let mut line = 1;
    let first = (String::new(), about.join("\n"));
    for (heading, text) in std::iter::once(first).chain(sections) {
        let text = clean(&text);
        let (level, text) = if heading.is_empty() {
            (None, text.trim_end().to_string())
        } else {
            (Some(2), format!("## {}\n\n{}", clean(&heading), text.trim_end()))
        };
        if text.trim().is_empty() {
            continue;
        }
        let lines = text.lines().count();
        body.push_str(&text);
        body.push_str("\n\n");
        segments.push(Segment {
            start_line: line,
            end_line: line + lines - 1,
            heading_level: level,
            text,
            breadcrumb: display.clone(),
            tags: tags.clone(),
            links: Vec::new(),
        });
        line += lines + 1;
    }

    let mut fields: HashMap<String, Value> = metadata
        .into_iter()
        .map(|(key, mut values)| {
            let value = if values.len() == 1 && key != "keywords" {
                Value::String(values.remove(0))
            } else {
                values.into()
            };
            (key, value)
        })
        .collect();
    fields.insert("type".to_string(), kind.into());
    fields.insert("format".to_string(), extension.into());
    mapping_config.apply_to_attributes(&mut fields);
    markdown_parser::transliterate_attribute_values(&mut fields);

    Ok(MarkdownData {
        filename: source.stored_filename(&relative),
        created,
        updated,
        title,
        header: Header { fields },
        todo: Vec::new(),
        link: Vec::new(),
        body,
        segments,
        tags,
    })
}

/// Run `read`, turning an error or a panic of a parser crate on a damaged
/// file into a warning: one bad file must not stop the import.
fn guarded<T: Default>(
    path: &Path,
    what: &str,
    read: impl FnOnce() -> Result<T, Box<dyn Error>>,
) -> T {
    let error = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)) {
        Ok(Ok(value)) => return value,
        Ok(Err(e)) => e.to_string(),
        Err(_) => "the file seems to be damaged".to_string(),
    };
    eprintln!("Warning: cannot read {} of {}: {}", what, path.display(), error);
    T::default()
}

/// Without control characters (form feeds, NULs, ...).
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

pub(crate) fn seconds(time: Option<SystemTime>) -> Option<u64> {
    time?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// `New York` -> `new-york`: keywords as tags.
fn keyword_tags(keywords: Option<&Vec<String>>) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for keyword in keywords.into_iter().flatten() {
        let tag = keyword
            .trim_start_matches('#')
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// Local time of a date as PDF (`D:20250707132555+02'00'`), Office
/// (`2025-07-07T11:25:55Z`), EXIF (`2025:07:07 13:25:55`) and IPTC
/// (`20250707`) write it.
fn parse_date(text: &str) -> Option<NaiveDateTime> {
    let text = text.trim();
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.with_timezone(&Local).naive_local());
    }
    let digits: String = text
        .trim_start_matches("D:")
        .chars()
        .take_while(|c| !matches!(c, '+' | 'Z' | '.'))
        .filter(char::is_ascii_digit)
        .take(14)
        .collect();
    let part = |from: usize, to: usize| digits.get(from..to).and_then(|s| s.parse::<u32>().ok());
    NaiveDate::from_ymd_opt(part(0, 4)? as i32, part(4, 6)?, part(6, 8)?)?.and_hms_opt(
        part(8, 10).unwrap_or(0),
        part(10, 12).unwrap_or(0),
        part(12, 14).unwrap_or(0),
    )
}

fn read_metadata(path: &Path, extension: &str) -> Metadata {
    match extension {
        "pdf" => pdf_metadata(path),
        "docx" | "xlsx" | "xlsm" => office_metadata(path).unwrap_or_default(),
        "doc" | "xls" | "ods" => Metadata::new(),
        _ => image_metadata::read(path),
    }
}

fn read_sections(path: &Path, extension: &str) -> Result<Vec<Section>, Box<dyn Error>> {
    match extension {
        "pdf" => pdf_pages(path),
        "docx" => {
            let (markdown, _) = crate::converter::convert_docx(path)?;
            Ok(split_at_headings(&markdown))
        }
        "doc" => Ok(vec![(String::new(), doc_text(path)?)]),
        "xlsx" | "xlsm" | "xls" | "ods" => sheet_sections(path),
        _ => Ok(Vec::new()),
    }
}

/// Title, author, subject, keywords and dates of a PDF.
fn pdf_metadata(path: &Path) -> Metadata {
    let mut metadata = Metadata::new();
    let Ok(doc) = lopdf::Document::load(path) else {
        return metadata; // `pdf_pages` reports a broken file.
    };
    // Its strings are encrypted too.
    if doc.is_encrypted() {
        return metadata;
    }
    let info = match doc.trailer.get(b"Info") {
        Ok(lopdf::Object::Reference(id)) => doc.get_object(*id).and_then(|o| o.as_dict()),
        Ok(object) => object.as_dict(),
        Err(e) => Err(e),
    };
    let Ok(info) = info else {
        return metadata;
    };
    for (key, attribute) in [
        ("Title", "title"),
        ("Author", "author"),
        ("Subject", "subject"),
        ("Keywords", "keywords"),
        ("CreationDate", "created"),
        ("ModDate", "updated"),
    ] {
        let object = match info.get(key.as_bytes()) {
            Ok(lopdf::Object::Reference(id)) => doc.get_object(*id),
            other => other,
        };
        if let Ok(lopdf::Object::String(bytes, _)) = object {
            let text = pdf_string(bytes);
            let values = if attribute == "keywords" {
                split_keywords(&text)
            } else {
                vec![text]
            };
            metadata.insert(attribute.to_string(), values);
        }
    }
    metadata
}

/// A PDF text string: UTF-16 or UTF-8 with a byte order mark, else (nearly)
/// Latin-1.
fn pdf_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    image_metadata::decode(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes))
}

fn split_keywords(text: &str) -> Vec<String> {
    text.split([',', ';'])
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .collect()
}

/// One section per page.
pub(crate) fn pdf_pages(path: &Path) -> Result<Vec<Section>, Box<dyn Error>> {
    let pages: Vec<String> = match find_program("pdftotext") {
        Some(program) => run(Command::new(program).args(["-enc", "UTF-8"]).arg(path).arg("-"))?
            .split('\u{c}')
            .map(str::to_string)
            .collect(),
        None => lopdf_pages(path)?,
    };
    Ok(pages
        .into_iter()
        .enumerate()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(i, text)| (format!("Page {}", i + 1), text))
        .collect())
}

/// Page texts without `pdftotext`; it knows fewer fonts and encodings.
fn lopdf_pages(path: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let doc = lopdf::Document::load(path)?;
    Ok(doc
        .get_pages()
        .keys()
        .map(|page| doc.extract_text(&[*page]).unwrap_or_default())
        .collect())
}

/// `name` on `PATH` or where Homebrew puts it: launchd's `PATH` lacks that.
pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|program| program.is_file())
}

/// Standard output of `command`.
fn run(command: &mut Command) -> Result<String, Box<dyn Error>> {
    let output = command.output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(message.lines().next().unwrap_or("conversion failed").into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Text of an old binary Word file.
fn doc_text(path: &Path) -> Result<String, Box<dyn Error>> {
    if let Some(program) = find_program("textutil") {
        return run(Command::new(program)
            .args(["-convert", "txt", "-encoding", "UTF-8", "-stdout"])
            .arg(path));
    }
    let program = find_program("soffice").ok_or("reading .doc files needs LibreOffice")?;
    let dir = tempfile::tempdir()?;
    run(Command::new(program)
        .args(["--headless", "--convert-to", "txt:Text (encoded):UTF8", "--outdir"])
        .arg(dir.path())
        .arg(path))?;
    let text = dir.path().join(path.file_name().unwrap_or_default());
    Ok(std::fs::read_to_string(text.with_extension("txt"))?)
}

/// `docProps/core.xml` of a docx/xlsx file.
fn office_metadata(path: &Path) -> Result<Metadata, Box<dyn Error>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut xml = String::new();
    archive.by_name("docProps/core.xml")?.read_to_string(&mut xml)?;
    let mut metadata = Metadata::new();
    for (element, attribute) in [
        ("dc:title", "title"),
        ("dc:creator", "author"),
        ("dc:subject", "subject"),
        ("cp:keywords", "keywords"),
        ("dcterms:created", "created"),
        ("dcterms:modified", "updated"),
    ] {
        let mut values = image_metadata::xml_values(&xml, element);
        if attribute == "keywords" {
            values = values.iter().flat_map(|v| split_keywords(v)).collect();
        }
        if !values.is_empty() {
            metadata.insert(attribute.to_string(), values);
        }
    }
    Ok(metadata)
}

/// Sections of the markdown `convert_docx` writes.
fn split_at_headings(markdown: &str) -> Vec<Section> {
    let mut sections: Vec<Section> = vec![Default::default()];
    for line in markdown.lines() {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            sections.push((line[hashes..].trim().to_string(), String::new()));
        } else if let Some((_, text)) = sections.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    sections
}

/// The sheets of a workbook as `a | b | c` rows, every
/// `SHEET_SECTION_ROWS` rows a section that starts with the header row.
fn sheet_sections(path: &Path) -> Result<Vec<Section>, Box<dyn Error>> {
    use calamine::Reader;

    let mut workbook = calamine::open_workbook_auto(path)?;
    let mut sections = Vec::new();
    for name in workbook.sheet_names() {
        // Chart sheets have no cells.
        let Ok(range) = workbook.worksheet_range(&name) else {
            continue;
        };
        let mut rows: Vec<String> = range
            .rows()
            .map(|row| {
                let cells: Vec<String> = row
                    .iter()
                    .map(cell_text)
                    .filter(|cell| !cell.is_empty())
                    .collect();
                cells.join(" | ")
            })
            .filter(|row| !row.is_empty())
            .collect();
        if rows.is_empty() {
            continue;
        }
        if rows.len() > MAX_SHEET_ROWS {
            eprintln!(
                "Warning: only the first {} of {} rows of sheet '{}' in {} are searchable",
                MAX_SHEET_ROWS,
                rows.len(),
                name,
                path.display()
            );
            rows.truncate(MAX_SHEET_ROWS);
        }
        let header = rows.remove(0);
        if rows.is_empty() {
            sections.push((name, header));
            continue;
        }
        for chunk in rows.chunks(SHEET_SECTION_ROWS) {
            sections.push((name.clone(), format!("{}\n{}", header, chunk.join("\n"))));
        }
    }
    Ok(sections)
}

fn cell_text(cell: &calamine::Data) -> String {
    let text = match cell {
        // Displayed as a day count otherwise. Durations stay numbers.
        calamine::Data::DateTime(date) if date.is_datetime() => match date.as_datetime() {
            Some(date) => date.format("%Y-%m-%d %H:%M").to_string().replace(" 00:00", ""),
            None => date.to_string(),
        },
        other => other.to_string(),
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn parse(dir: &Path, name: &str) -> MarkdownData {
        let config = MappingConfig {
            mappings: HashMap::new(),
            tag_aliases: HashMap::new(),
        };
        parse_document(&dir.join(name), &Source::notes(dir), &config).unwrap()
    }

    /// A PDF with one line of text per page.
    fn write_pdf(path: &Path, pages: &[&str]) {
        use lopdf::content::{Content, Operation};
        use lopdf::{dictionary, Document, Object, Stream};

        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let kids: Vec<Object> = pages
            .iter()
            .map(|text| {
                let content = Content {
                    operations: vec![
                        Operation::new("BT", vec![]),
                        Operation::new("Tf", vec!["F1".into(), 12.into()]),
                        Operation::new("Td", vec![50.into(), 600.into()]),
                        Operation::new("Tj", vec![Object::string_literal(*text)]),
                        Operation::new("ET", vec![]),
                    ],
                };
                let content = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => pages_id, "Contents" => content,
                })
                .into()
            })
            .collect();
        let count = kids.len() as i64;
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => kids, "Count" => count, "Resources" => resources,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let info = doc.add_object(dictionary! {
            "Title" => Object::string_literal("Antenna Manual"),
            "Author" => Object::String(
                vec![0xFE, 0xFF, 0, b'M', 0, 0xFC, 0, b'l', 0, b'l', 0, b'e', 0, b'r'],
                lopdf::StringFormat::Hexadecimal,
            ),
            "Keywords" => Object::string_literal("Radio, Direction Finding"),
            "CreationDate" => Object::string_literal("D:20250707132555+02'00'"),
        });
        doc.trailer.set("Info", info);
        doc.save(path).unwrap();
    }

    #[test]
    fn test_pdf_pages_and_metadata() {
        let dir = tempfile::TempDir::new().unwrap();
        write_pdf(
            &dir.path().join("a.pdf"),
            &["Ticket #42 [[not a link]] 2024-01-02", "Second page status:: open"],
        );
        let pages = lopdf_pages(&dir.path().join("a.pdf")).unwrap();
        assert!(pages.len() == 2 && pages[1].contains("Second page"));
        let data = parse(dir.path(), "a.pdf");

        assert_eq!(data.filename, "a.pdf");
        assert_eq!(data.title, "Antenna Manual");
        assert_eq!(data.header.fields["author"], "Mueller");
        assert_eq!(data.header.fields["type"], "document");
        assert_eq!(data.header.fields["format"], "pdf");
        assert_eq!(data.header.fields["created"], "2025-07-07 13:25");
        assert_eq!(data.tags, ["radio", "direction-finding"]);
        // Nothing in the text is taken for markdown.
        assert!(data.link.is_empty() && data.todo.is_empty());
        assert!(!data.header.fields.contains_key("status"));

        assert_eq!(data.segments.len(), 3);
        assert!(data.segments[0].text.starts_with("a\nAntenna Manual"));
        assert!(data.segments[1].text.starts_with("## Page 1"));
        assert!(data.segments[2].text.contains("Second page"));
        let lines: Vec<&str> = data.body.lines().collect();
        for segment in &data.segments {
            assert_eq!(segment.tags, data.tags);
            assert!(segment.links.is_empty());
            assert_eq!(
                lines[segment.start_line - 1..segment.end_line].join("\n"),
                segment.text
            );
        }
    }

    #[test]
    fn test_docx_headings_and_tables() {
        use docx_rs::{Docx, Paragraph, Run, Table, TableCell, TableRow};

        let text = |t: &str| Paragraph::new().add_run(Run::new().add_text(t));
        let cell = |t: &str| TableCell::new().add_paragraph(text(t));
        let dir = tempfile::TempDir::new().unwrap();
        Docx::new()
            .add_paragraph(text("Preface"))
            .add_paragraph(text("Scope").style("Heading1"))
            .add_paragraph(text("- [ ] no todo"))
            .add_table(Table::new(vec![
                TableRow::new(vec![cell("Part"), cell("Price")]),
                TableRow::new(vec![cell("Receiver"), cell("1200")]),
            ]))
            .build()
            .pack(std::fs::File::create(dir.path().join("a.docx")).unwrap())
            .unwrap();
        let data = parse(dir.path(), "a.docx");

        let texts: Vec<&str> = data.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert!(texts[1].contains("Preface"));
        assert!(texts[2].starts_with("## Scope"));
        assert!(texts[2].contains("| Receiver | 1200 |"));
        assert!(data.todo.is_empty());
    }

    /// The smallest workbook Excel would open, with `rows` in sheet "Costs".
    fn write_xlsx(path: &Path, rows: &[&[&str]]) {
        let mut data = String::new();
        for row in rows {
            data.push_str("<row>");
            for cell in *row {
                data.push_str(&format!("<c t=\"inlineStr\"><is><t>{cell}</t></is></c>"));
            }
            data.push_str("</row>");
        }
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let package = "http://schemas.openxmlformats.org/package/2006";
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, xml) in [
            (
                "_rels/.rels",
                format!("<Relationships xmlns=\"{package}/relationships\"><Relationship Id=\"r1\" Type=\"{rel}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"),
            ),
            (
                "xl/workbook.xml",
                format!("<workbook xmlns=\"{main}\" xmlns:r=\"{rel}\"><sheets><sheet name=\"Costs\" sheetId=\"1\" r:id=\"r1\"/></sheets></workbook>"),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!("<Relationships xmlns=\"{package}/relationships\"><Relationship Id=\"r1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ),
            (
                "xl/worksheets/sheet1.xml",
                format!("<worksheet xmlns=\"{main}\"><sheetData>{data}</sheetData></worksheet>"),
            ),
            (
                "docProps/core.xml",
                "<cp:coreProperties><dc:creator>A &amp; B</dc:creator><cp:keywords>budget; 2025</cp:keywords><dcterms:created xsi:type=\"dcterms:W3CDTF\">2025-01-15T12:00:00Z</dcterms:created></cp:coreProperties>".to_string(),
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn test_xlsx_sections_repeat_the_header() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut rows: Vec<&[&str]> = vec![&["Item", "Price"]];
        rows.extend(std::iter::repeat_n(&["Cable", "7"][..], SHEET_SECTION_ROWS));
        rows.push(&["Mast", "900"]);
        write_xlsx(&dir.path().join("a.XLSX"), &rows);
        let data = parse(dir.path(), "a.XLSX");

        assert_eq!(data.header.fields["type"], "spreadsheet");
        assert_eq!(data.header.fields["format"], "xlsx");
        assert_eq!(data.header.fields["author"], "A & B");
        assert_eq!(data.tags, ["budget", "2025"]);
        assert!(data.header.fields["created"].as_str().unwrap().starts_with("2025-01-15"));
        assert_eq!(data.segments.len(), 3);
        assert_eq!(data.segments[2].text, "## Costs\n\nItem | Price\nMast | 900");
    }

    #[test]
    fn test_damaged_files_keep_their_name() {
        let dir = tempfile::TempDir::new().unwrap();
        for name in ["x.pdf", "x.docx", "x.xlsx", "x.xls", "x.ods", "x.jpg", "x.png", "x.tif", "x.heic", "x.msg"] {
            std::fs::write(dir.path().join(name), "garbage").unwrap();
            let data = parse(dir.path(), name);
            assert_eq!(data.title, "x", "{name}");
            assert_eq!(data.segments.len(), 1, "{name}");
        }
    }

    #[test]
    fn test_email() {
        let dir = tempfile::TempDir::new().unwrap();
        let eml = "From: Ann <ann@example.com>\r\nSubject: Mast #7\r\n\
            Date: Tue, 3 Mar 2026 14:05:00 +0000\r\n\r\nSee #42.\r\n- [ ] call [[Bob]]\r\n";
        std::fs::write(dir.path().join("a.eml"), eml).unwrap();
        let data = parse(dir.path(), "a.eml");
        assert_eq!(data.title, "Mast #7");
        assert_eq!(data.header.fields["type"], "mail");
        assert_eq!(data.header.fields["from"], serde_json::json!(["Ann", "ann@example.com"]));
        assert_eq!((data.created, data.updated), (1772546700, 1772546700));
        assert!(data.tags.is_empty() && data.link.is_empty() && data.todo.is_empty());
        assert_eq!(data.segments.len(), 2);
        assert!(data.segments[0].text.contains("from: Ann, ann@example.com"));
        assert!(data.segments[1].text.starts_with("See #42."));
    }

    #[test]
    fn test_is_document() {
        for name in ["a.pdf", "a.PDF", "a.doc", "a.jpeg"] {
            assert!(is_document(Path::new(name)), "{name}");
        }
        for name in ["a.md", "a.txt", "pdf", "~$a.docx"] {
            assert!(!is_document(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn test_parse_date() {
        let text = |s: &str| parse_date(s).map(|d| d.format("%Y-%m-%d %H:%M").to_string());
        assert_eq!(text("D:20250707132555+02'00'").unwrap(), "2025-07-07 13:25");
        assert_eq!(text("2025:07:07 13:25:55").unwrap(), "2025-07-07 13:25");
        assert_eq!(text("20250707").unwrap(), "2025-07-07 00:00");
        assert_eq!(text("0000:00:00 00:00:00"), None);
        assert_eq!(text("last week"), None);
    }
}
