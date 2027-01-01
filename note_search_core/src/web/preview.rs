//! Pictures for the result list: the first page of a document, or the image.

use crate::commands::mapping::MappingConfig;
use crate::document_parser::{extension, is_document};
use crate::markdown_parser::stored_attribute_value;
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::IntoResponse,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::Value;
use std::error::Error;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::database_service::DatabaseService;

/// Pixels of the longer side of a rendered page.
const SIZE: &str = "1200";

#[derive(Deserialize)]
pub struct PreviewParams {
    filename: String,
}

/// Only files in the database are served, so the name can't lead elsewhere.
pub async fn handler(
    State(db): State<Arc<DatabaseService>>,
    Query(params): Query<PreviewParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    super::blocking(move || {
        let error = |e: rusqlite::Error| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"));
        let fields: Option<Option<String>> = db
            .connect()
            .map_err(error)?
            .query_row(
                "SELECT header_fields FROM markdown_data WHERE filename = ?1",
                [&params.filename],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        let fields: Value = fields
            .flatten()
            .and_then(|f| serde_json::from_str(&f).ok())
            .unwrap_or_default();
        let path = original(&params.filename, &fields)
            .ok_or((StatusCode::NOT_FOUND, "No preview for this file".to_string()))?;
        let (content_type, bytes) = picture(&path).map_err(|e| {
            eprintln!("web: no preview of {}: {}", path.display(), e);
            (StatusCode::NOT_FOUND, "No preview for this file".to_string())
        })?;
        Ok((
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "private, max-age=300"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        ))
    })
    .await
}

/// The document or image to show for the entry stored as `filename`: the file
/// itself, or the one next to a note that the note was converted from.
pub fn original(filename: &str, fields: &Value) -> Option<PathBuf> {
    let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string());
    let path = Path::new(&note_dir).join(filename);
    if is_document(&path) {
        return can_show(&path).then_some(path);
    }
    // Most notes have no source, or a URL.
    let source = fields[MappingConfig::load().get("source")].as_str()?;
    let name = Path::new(source).file_name()?.to_string_lossy().to_string();
    if source.contains("://") || !can_show(Path::new(&name)) {
        return None;
    }
    // The stored name may be spelled differently (umlauts).
    std::fs::read_dir(path.parent()?)
        .ok()?
        .filter_map(Result::ok)
        .find(|e| stored_attribute_value("source", &e.file_name().to_string_lossy()) == name)
        .map(|e| e.path())
}

/// All document types but mails.
fn can_show(path: &Path) -> bool {
    is_document(path) && !matches!(extension(path).as_str(), "eml" | "emlx" | "msg")
}

fn picture(path: &Path) -> Result<(&'static str, Vec<u8>), Box<dyn Error>> {
    match extension(path).as_str() {
        "jpg" | "jpeg" => Ok(("image/jpeg", std::fs::read(path)?)),
        "png" => Ok(("image/png", std::fs::read(path)?)),
        "webp" => Ok(("image/webp", std::fs::read(path)?)),
        _ => Ok(("image/png", first_page(path)?)),
    }
}

/// The first page of `path` as PNG, rendered again only after it changed.
fn first_page(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (path, std::fs::metadata(path)?.modified()?).hash(&mut hasher);
    let cache = dirs::cache_dir()
        .ok_or("no cache directory")?
        .join("note_search/previews");
    let cached = cache.join(format!("{:016x}.png", hasher.finish()));
    if let Ok(bytes) = std::fs::read(&cached) {
        return Ok(bytes);
    }

    std::fs::create_dir_all(&cache)?;
    // Inside the cache, so that the finished picture can be renamed into place.
    let temp = tempfile::tempdir_in(&cache)?;
    let page = render(path, temp.path())?;
    let bytes = std::fs::read(&page)?;
    std::fs::rename(&page, &cached)?;
    Ok(bytes)
}

fn render(path: &Path, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    // An absolute path can't be taken for an option.
    let path = path.canonicalize()?;
    let is_pdf = extension(&path) == "pdf";
    if is_pdf {
        if let Ok(page) = render_pdf(&path, dir) {
            return Ok(page);
        }
    }
    if cfg!(target_os = "macos") {
        return quick_look(&path, dir);
    }
    if is_pdf || crate::document_parser::is_image(&path) {
        return Err("no program to show it".into());
    }
    render_pdf(&office_to_pdf(&path, dir)?, dir)
}

fn render_pdf(path: &Path, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    run(Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-f", "1", "-l", "1", "-scale-to", SIZE])
        .arg(path)
        .arg(dir.join("page")))?;
    Ok(dir.join("page.png"))
}

/// macOS shows Office files and all image formats by itself.
fn quick_look(path: &Path, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    run(Command::new("qlmanage").args(["-t", "-s", SIZE, "-o"]).arg(dir).arg(path))?;
    only_file(dir, "png")
}

fn office_to_pdf(path: &Path, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    // A second LibreOffice with the same profile exits without doing anything.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    run(Command::new("soffice")
        .args(["--headless", "--convert-to", "pdf", "--outdir"])
        .arg(dir)
        .arg(path))?;
    only_file(dir, "pdf")
}

/// Both programs exit successfully without having written a file.
fn only_file(dir: &Path, wanted: &str) -> Result<PathBuf, Box<dyn Error>> {
    std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| extension(p) == wanted)
        .ok_or_else(|| "the program made no picture".into())
}

fn run(command: &mut Command) -> Result<(), Box<dyn Error>> {
    let program = command.get_program().to_string_lossy().to_string();
    let output = command
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!("{program}: {}", String::from_utf8_lossy(&output.stderr).trim()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_original() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "x").unwrap();
            path
        };
        let pdf = file("Größe.pdf");
        let mail = file("mail.eml");
        let note = file("note.md");
        let find = |path: &Path, fields: Value| original(path.to_str().unwrap(), &fields);

        assert_eq!(find(&pdf, json!({})), Some(pdf.clone()));
        assert_eq!(find(&mail, json!({})), None);
        assert_eq!(find(&note, json!({})), None);
        let stored = stored_attribute_value("source", "Größe.pdf");
        assert_eq!(
            find(&note, json!({ "source": format!("/tmp/{stored}") })),
            Some(pdf)
        );
        assert_eq!(find(&note, json!({ "source": "/tmp/other.pdf" })), None);
        assert_eq!(find(&note, json!({ "source": "http://x/other.pdf" })), None);
    }
}
