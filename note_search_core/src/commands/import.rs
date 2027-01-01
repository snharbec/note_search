use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Duration, Instant, SystemTime};

use crate::commands::browser_history;
use crate::code_parser;
use crate::commands::mapping::MappingConfig;
use crate::document_parser;
use crate::email_reader;
use crate::machines::is_left_out;
use crate::embeddings;
use crate::markdown_parser;
use crate::sources::Source;
use rusqlite::OptionalExtension;

pub fn handle_import(
    default_db: &str,
    sources: &[Source],
    output: Option<&str>,
    browser_history: bool,
    progress: bool,
) {
    let db_path = output.unwrap_or(default_db);
    require_any_source_dir(sources);

    // Track file modification times to detect changes
    let mut file_mtimes: std::collections::HashMap<std::path::PathBuf, SystemTime> =
        std::collections::HashMap::new();

    // A source that fails doesn't keep the others from being imported.
    let mut failed = false;
    for source in sources {
        println!(
            "Importing files from '{}' to database '{}'...",
            source.dir.display(),
            db_path
        );
        match do_import_with_tracking(source, Path::new(db_path), &mut file_mtimes, progress) {
            Ok(count) => {
                println!(
                    "Successfully imported {} files to database '{}'",
                    count, db_path
                );
            }
            Err(e) => {
                eprintln!(
                    "Error importing files from source '{}': {}",
                    source.name, e
                );
                failed = true;
            }
        }
    }
    if sources.iter().any(|s| s.code || s.mail) {
        add_missing_embeddings(Path::new(db_path), None);
    }
    if failed {
        process::exit(1);
    }

    if browser_history {
        println!("\nCreating browser history note...");
        let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| sources[0].dir.to_string_lossy().to_string());
        if let Err(e) = browser_history::do_browser_history(None, 1, Some(&note_dir), true) {
            eprintln!("Warning: Browser history failed: {}", e);
        }
    }
}

pub fn handle_watch_import(
    default_db: &str,
    sources: &[Source],
    output: Option<&str>,
    interval: u64,
    browser_history: bool,
    browser_history_interval: u64,
) {
    let db_path = output.unwrap_or(default_db);
    require_any_source_dir(sources);

    let interval_duration = Duration::from_secs(interval);
    let mut file_mtimes: std::collections::HashMap<std::path::PathBuf, SystemTime> =
        std::collections::HashMap::new();
    let mut last_browser_history = Instant::now();

    for source in sources {
        println!(
            "Starting watch mode for directory '{}' (checking every {} seconds)",
            source.dir.display(),
            interval
        );
    }
    if browser_history {
        println!(
            "Browser history will be created every {} seconds",
            browser_history_interval
        );
    }
    println!("Press Ctrl+C to stop watching...\n");

    // Do initial browser history if requested
    if browser_history {
        println!("\nCreating initial browser history note...");
        let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| sources[0].dir.to_string_lossy().to_string());
        if let Err(e) = browser_history::do_browser_history(None, 1, Some(&note_dir), true) {
            eprintln!("Warning: Browser history failed: {}", e);
        }
        last_browser_history = Instant::now();
    }

    // Do initial import - imports all files and replaces existing content
    for source in sources {
        match do_import_with_tracking(source, Path::new(db_path), &mut file_mtimes, false) {
            Ok(count) => {
                if count > 0 {
                    println!(
                        "Initial import of '{}': {} files imported/updated",
                        source.name, count
                    );
                }
            }
            Err(e) => {
                eprintln!("Error during initial import of '{}': {}", source.name, e);
            }
        }
    }

    // Watch loop
    let browser_history_duration = Duration::from_secs(browser_history_interval);
    loop {
        std::thread::sleep(interval_duration);

        for source in sources {
            match do_import_with_tracking(source, Path::new(db_path), &mut file_mtimes, false) {
                Ok(count) => {
                    if count > 0 {
                        println!(
                            "Watch update of '{}': {} files imported/updated at {}",
                            source.name,
                            count,
                            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Error during watch import of '{}': {}", source.name, e);
                }
            }
        }
        retry_missing_embeddings(Path::new(db_path));

        if browser_history && last_browser_history.elapsed() >= browser_history_duration {
            println!("\nCreating browser history note...");
            let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| sources[0].dir.to_string_lossy().to_string());
            if let Err(e) = browser_history::do_browser_history(None, 1, Some(&note_dir), true) {
                eprintln!("Warning: Browser history failed: {}", e);
            }
            last_browser_history = Instant::now();
        }
    }
}

/// Exit unless at least one of `sources` can be imported. Missing ones are
/// reported per source by `do_import_with_tracking`.
fn require_any_source_dir(sources: &[Source]) {
    if !sources.iter().any(|s| s.dir.is_dir()) {
        for source in sources {
            eprintln!(
                "Error: Input path '{}' is not an existing directory",
                source.dir.display()
            );
        }
        process::exit(1);
    }
}

/// Imports a source's markdown files and documents and tracks modification times
/// Returns count of files that were newly imported or modified
pub fn do_import_with_tracking(
    source: &Source,
    db_path: &Path,
    file_mtimes: &mut std::collections::HashMap<std::path::PathBuf, SystemTime>,
    progress: bool,
) -> Result<usize, Box<dyn std::error::Error>> {
    // Otherwise an unmounted directory would look like all its notes were deleted.
    if !source.dir.is_dir() {
        return Err(format!("'{}' is not an existing directory", source.dir.display()).into());
    }

    let mut conn = crate::commands::open_db_with_schema(db_path)?;
    crate::sources::mark_opt_in(&conn, source)?;
    if source.mail {
        return import_mail(source, &mut conn, progress);
    }

    // Before the "nothing changed" early return, so deleting a note alone
    // is noticed. Forget deleted files too: one restored with its old mtime
    // must be imported again.
    file_mtimes.retain(|path, _| path.exists());
    let removed = markdown_parser::remove_orphaned_notes(source, &conn)?;
    if removed > 0 {
        println!("Removed {} deleted notes from database", removed);
    }
    if source.code {
        return import_code(source, &mut conn, file_mtimes, progress);
    }

    let mut files_to_import: Vec<(std::path::PathBuf, SystemTime)> = Vec::new();
    let mut documents: Vec<std::path::PathBuf> = Vec::new();

    for entry in walkdir::WalkDir::new(&source.dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path().to_path_buf();
        if is_left_out(&path, &source.dir) {
            continue;
        }
        if !path.extension().is_some_and(|ext| ext == "md") {
            if document_parser::is_document(&path) {
                documents.push(path);
            }
            continue;
        }
        let current_mtime = fs::metadata(&path)?.modified()?;

        let should_import = match file_mtimes.get(&path) {
            Some(&last_mtime) => current_mtime != last_mtime,
            None => true,
        };

        if should_import {
            files_to_import.push((path, current_mtime));
        }
    }

    let tx = conn.transaction()?;
    let mut updated_count = 0;
    let mapping_config = crate::commands::mapping::MappingConfig::load();
    let jira_min_words = crate::commands::mapping::jira_segment_min_words();

    let bar = progress.then(|| progress_bar(files_to_import.len()));

    for (path, current_mtime) in files_to_import {
        let data = markdown_parser::process_markdown_file_with_config(
            &path,
            source,
            &mapping_config,
            jira_min_words,
        )?;
        markdown_parser::write_source_data_to_sqlite_with_conn(&data, &source.name, &tx)?;
        file_mtimes.insert(path, current_mtime);
        updated_count += 1;
        if let Some(bar) = &bar {
            bar.inc(1);
        }
    }

    // After the notes: which documents have a converted note is read from
    // the database.
    let documents = documents_to_import(source, documents, file_mtimes, &mapping_config, &tx)?;
    if let Some(bar) = &bar {
        bar.inc_length(documents.len() as u64);
    }
    for (path, current_mtime) in documents {
        let data = document_parser::parse_document(&path, source, &mapping_config)?;
        markdown_parser::write_document_to_sqlite_with_conn(&data, &source.name, &tx)?;
        file_mtimes.insert(path, current_mtime);
        updated_count += 1;
        if let Some(bar) = &bar {
            bar.inc(1);
        }
    }

    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }

    tx.commit()?;

    Ok(updated_count)
}

fn progress_bar(length: usize) -> indicatif::ProgressBar {
    let bar = indicatif::ProgressBar::new(length as u64);
    bar.set_style(
        indicatif::ProgressStyle::with_template("{percent}% [{bar:40}] {pos}/{len}")
            .unwrap()
            .progress_chars("=> "),
    );
    bar
}

/// The part of `do_import_with_tracking` for a source with code.
fn import_code(
    source: &Source,
    conn: &mut rusqlite::Connection,
    file_mtimes: &mut HashMap<PathBuf, SystemTime>,
    progress: bool,
) -> Result<usize, Box<dyn std::error::Error>> {
    let files = code_parser::code_files(&source.dir);
    let tx = conn.transaction()?;

    // Still there, but e.g. added to .gitignore since the last import.
    let current: HashSet<&PathBuf> = files.iter().collect();
    let imported: Vec<String> = tx
        .prepare("SELECT filename FROM markdown_data WHERE source = ?1")?
        .query_map([&source.name], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for filename in imported {
        let path = source.dir.join(&filename);
        if !current.contains(&path) {
            markdown_parser::delete_note_rows(&tx, &filename)?;
            file_mtimes.remove(&path);
        }
    }

    let mapping_config = MappingConfig::load();
    let bar = progress.then(|| progress_bar(files.len()));
    let mut count = 0;
    for path in files {
        if let Some(bar) = &bar {
            bar.inc(1);
        }
        // Gone since the directory was read.
        let Ok(mtime) = fs::metadata(&path).and_then(|m| m.modified()) else {
            continue;
        };
        if file_mtimes.get(&path) == Some(&mtime) {
            continue;
        }
        match code_parser::parse_code(&path, source, &mapping_config) {
            Ok(Some(data)) => {
                markdown_parser::write_code_to_sqlite_with_conn(&data, &source.name, &tx)?;
                count += 1;
            }
            Ok(None) => markdown_parser::delete_note_rows(&tx, &path.to_string_lossy())?,
            Err(e) => eprintln!("Warning: cannot read {}: {}", path.display(), e),
        }
        file_mtimes.insert(path, mtime);
    }
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }
    tx.commit()?;
    Ok(count)
}

/// Mails written per transaction, so that a long first import can be stopped
/// and continued, and others can write to the database meanwhile.
const MAIL_BATCH: usize = 500;

/// The part of `do_import_with_tracking` for a source with mails. Only new
/// ones are read: a mailbox can have very many, and mails don't change.
fn import_mail(
    source: &Source,
    conn: &mut rusqlite::Connection,
    progress: bool,
) -> Result<usize, Box<dyn std::error::Error>> {
    let mut files: HashMap<String, PathBuf> = email_reader::mail_files(&source.dir)?
        .into_iter()
        .map(|path| (path.to_string_lossy().to_string(), path))
        .collect();
    let imported: Vec<String> = conn
        .prepare("SELECT filename FROM markdown_data WHERE source = ?1")?
        .query_map([&source.name], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let tx = conn.transaction()?;
    for filename in imported {
        if files.remove(&filename).is_none() {
            markdown_parser::delete_note_rows(&tx, &filename)?;
        }
    }
    tx.commit()?;

    let mapping_config = MappingConfig::load();
    let bar = progress.then(|| progress_bar(files.len()));
    let files: Vec<PathBuf> = files.into_values().collect();
    let mut count = 0;
    for batch in files.chunks(MAIL_BATCH) {
        let tx = conn.transaction()?;
        for path in batch {
            if let Some(bar) = &bar {
                bar.inc(1);
            }
            // Moved in the meantime, or not readable now: later, as what is
            // in the database isn't read again.
            if fs::File::open(path).is_err() {
                continue;
            }
            match document_parser::parse_document(path, source, &mapping_config) {
                Ok(data) => {
                    markdown_parser::write_code_to_sqlite_with_conn(&data, &source.name, &tx)?;
                    count += 1;
                }
                Err(e) => eprintln!("Warning: cannot read {}: {}", path.display(), e),
            }
        }
        tx.commit()?;
    }
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }
    Ok(count)
}

/// Longest time a watch loop spends on embeddings before it looks for
/// changed files again.
const EMBEDDING_TIME: Duration = Duration::from_secs(120);

/// Compute the embeddings an import left out: those of code and mail, and any it
/// couldn't get, e.g. because Ollama was unreachable. For watch loops: the
/// files themselves are not imported again until they change.
pub fn retry_missing_embeddings(db_path: &Path) {
    add_missing_embeddings(db_path, Some(EMBEDDING_TIME));
}

/// Compute missing embeddings, for at most about `limit`.
fn add_missing_embeddings(db_path: &Path, limit: Option<Duration>) {
    if !embeddings::embeddings_enabled() {
        return;
    }
    if limit.is_none() {
        println!("Computing embeddings of new sections...");
    }
    let deadline = limit.map(|limit| Instant::now() + limit);
    let filled = crate::commands::open_db_with_schema(db_path)
        .and_then(|conn| Ok(fill_missing_embeddings(&conn, deadline, embeddings::embed_chunked)?));
    match filled {
        Ok(0) => {}
        Ok(count) => println!("Added {} missing embeddings", count),
        Err(e) => eprintln!("Error adding missing embeddings: {}", e),
    }
}

/// Returns the number of embeddings added. Not one transaction, so other
/// processes can write while `embed` is running.
fn fill_missing_embeddings(
    conn: &rusqlite::Connection,
    deadline: Option<Instant>,
    embed: impl Fn(&str) -> Result<Vec<f32>, String>,
) -> rusqlite::Result<usize> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM segments WHERE embedding IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut count = 0;
    for id in ids {
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            break;
        }
        // Gone if its note was imported again in the meantime.
        let Some(text) = conn
            .query_row("SELECT text FROM segments WHERE id = ?1", [id], |row| {
                row.get::<_, String>(0)
            })
            .optional()?
        else {
            continue;
        };
        match embed(&text) {
            Ok(vector) => {
                count += conn.execute(
                    "UPDATE segments SET embedding = ?1 WHERE id = ?2",
                    rusqlite::params![embeddings::embedding_to_bytes(&vector), id],
                )?;
            }
            // Only this text fails, or the server is still down?
            Err(_) if embed("test").is_ok() => {}
            Err(_) => break,
        }
    }
    Ok(count)
}

/// The new or changed ones of `documents`. Those with a converted note next
/// to them (its `source:` names the file) are left out, and removed from the
/// database if they were imported before that note existed.
fn documents_to_import(
    source: &Source,
    documents: Vec<PathBuf>,
    file_mtimes: &mut HashMap<PathBuf, SystemTime>,
    mapping_config: &MappingConfig,
    conn: &rusqlite::Connection,
) -> Result<Vec<(PathBuf, SystemTime)>, Box<dyn std::error::Error>> {
    if documents.is_empty() {
        return Ok(Vec::new());
    }

    // (directory, file name as stored in an attribute)
    let mut converted: HashSet<(PathBuf, String)> = HashSet::new();
    let mut imported: HashSet<String> = HashSet::new();
    let source_attribute = format!("$.\"{}\"", mapping_config.get("source"));
    let mut stmt = conn.prepare(
        "SELECT filename, json_extract(header_fields, ?1) FROM markdown_data WHERE source = ?2",
    )?;
    let mut rows = stmt.query(rusqlite::params![source_attribute, source.name])?;
    while let Some(row) = rows.next()? {
        let filename: String = row.get(0)?;
        if !filename.ends_with(".md") {
            imported.insert(filename);
        } else if let Ok(original) = row.get::<_, String>(1) {
            let note = source.dir.join(&filename);
            if let (Some(dir), Some(name)) = (note.parent(), Path::new(&original).file_name()) {
                converted.insert((dir.to_path_buf(), name.to_string_lossy().to_string()));
            }
        }
    }
    drop(rows);

    let mut changed = Vec::new();
    for path in documents {
        let dir = path.parent().unwrap_or(&source.dir).to_path_buf();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = markdown_parser::stored_attribute_value("source", &name);
        if converted.contains(&(dir, name)) {
            file_mtimes.remove(&path);
            let relative = path.strip_prefix(&source.dir)?.to_string_lossy().to_string();
            let filename = source.stored_filename(&relative);
            if imported.contains(&filename) {
                markdown_parser::delete_note_rows(conn, &filename)?;
            }
            continue;
        }
        // Gone since the directory was read.
        let Ok(mtime) = fs::metadata(&path).and_then(|m| m.modified()) else {
            continue;
        };
        if file_mtimes.get(&path) != Some(&mtime) {
            changed.push((path, mtime));
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_count(db: &Path) -> i64 {
        rusqlite::Connection::open(db)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM markdown_data", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn test_deleted_note_is_removed_without_other_changes() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let notes = dir.path().join("notes");
        fs::create_dir(&notes).unwrap();
        fs::write(notes.join("a.md"), "# A\n").unwrap();
        fs::write(notes.join("b.md"), "# B\n").unwrap();
        let source = Source::notes(&notes);
        let mut mtimes = std::collections::HashMap::new();

        assert_eq!(do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap(), 2);
        let backup = fs::read(notes.join("b.md")).unwrap();
        let mtime = fs::metadata(notes.join("b.md")).unwrap().modified().unwrap();
        fs::remove_file(notes.join("b.md")).unwrap();

        // Nothing else changed: the deleted note still goes.
        assert_eq!(do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap(), 0);
        assert_eq!(note_count(&db), 1);

        // Restored with its old mtime (e.g. from the trash): imported again.
        fs::write(notes.join("b.md"), backup).unwrap();
        fs::File::options()
            .write(true)
            .open(notes.join("b.md"))
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        assert_eq!(do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap(), 1);
        assert_eq!(note_count(&db), 2);
    }

    #[test]
    fn test_copies_of_syncthing_are_left_out() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let notes = dir.path().join("notes");
        let source = Source::notes(&notes);
        let copy = "a.sync-conflict-20261229-101112-ABCDEF7";
        fs::create_dir_all(notes.join(".stversions")).unwrap();
        fs::write(notes.join("a.md"), "# A\n").unwrap();
        let import =
            || do_import_with_tracking(&source, &db, &mut HashMap::new(), false).unwrap();
        assert_eq!(import(), 1);
        // As if imported by an earlier version.
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute("INSERT INTO markdown_data (filename, source) VALUES (?1, 'notes')", [format!("{copy}.md")])
            .unwrap();

        fs::write(notes.join(".stversions/a~20261228-101112.md"), "# Old\n").unwrap();
        fs::write(notes.join(format!("{copy}.md")), "# Copy\n").unwrap();
        fs::write(notes.join(format!("{copy}.png")), "x").unwrap();
        import();
        assert_eq!(note_count(&db), 1);
    }

    #[test]
    fn test_mail() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let mail = dir.path().join("Mail");
        let write = |file: &str, subject: &str| {
            let path = mail.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let message = format!("From: Ann <ann@example.com>\r\nSubject: {subject}\r\n\r\nalarm #tag\r\n");
            fs::write(path, format!("{}\n{message}<plist/>", message.len())).unwrap();
        };
        write("V10/A/INBOX.mbox/B/Data/Messages/1.emlx", "First");
        write("V10/A/INBOX.mbox/B/Data/Messages/2.partial.emlx", "Second");
        write("V10/A/INBOX.mbox/B/Data/Attachments/1/2/offer.pdf", "x");
        write("V10/A/Junk.mbox/B/Data/Messages/3.emlx", "Junk");
        write("V10/A/Deleted Messages.mbox/B/Data/Messages/4.emlx", "Deleted");
        let source = Source::mail("mail", &mail);
        let import = || do_import_with_tracking(&source, &db, &mut HashMap::new(), false);
        let titles = |sources: &[&str]| {
            let sources: Vec<String> = sources.iter().map(|s| s.to_string()).collect();
            let criteria = crate::SearchCriteria {
                database_path: db.to_str().unwrap().to_string(),
                text: Some("alarm".to_string()),
                ..Default::default()
            };
            let service = crate::DatabaseService::new(db.to_str().unwrap()).with_sources(&sources);
            let mut titles: Vec<String> =
                service.search_notes(&criteria).unwrap().into_iter().filter_map(|n| n.title).collect();
            titles.sort();
            titles
        };

        assert_eq!(import().unwrap(), 2);
        assert_eq!(titles(&["mail"]), ["First", "Second"]);
        // Only searched if it is named, also if it is no longer configured.
        assert!(titles(&[]).is_empty());
        assert!(titles(&["notes"]).is_empty());

        // Only new ones are read, e.g. not one that was marked as read.
        write("V10/A/INBOX.mbox/B/Data/Messages/1.emlx", "Changed");
        write("V10/A/INBOX.mbox/B/Data/Messages/5.emlx", "Third");
        assert_eq!(import().unwrap(), 1);
        assert_eq!(titles(&["mail"]), ["First", "Second", "Third"]);

        // Deleted in the mail program.
        let messages = mail.join("V10/A/INBOX.mbox/B/Data/Messages");
        fs::rename(messages.join("5.emlx"), mail.join("V10/A/Junk.mbox/B/Data/Messages/5.emlx")).unwrap();
        assert_eq!(import().unwrap(), 0);
        assert_eq!(titles(&["mail"]), ["First", "Second"]);

        // Without the permission to read them, they don't count as deleted.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let allow = |mode| fs::set_permissions(&messages, fs::Permissions::from_mode(mode)).unwrap();
            allow(0o000);
            let result = import();
            allow(0o755);
            assert!(result.is_err());
            assert_eq!(titles(&["mail"]), ["First", "Second"]);
        }

        // Moved to [Sources]: like any other.
        do_import_with_tracking(&Source::new("mail", &mail), &db, &mut HashMap::new(), false).unwrap();
        assert!(!titles(&[]).is_empty());
    }

    #[test]
    fn test_documents_are_imported_updated_and_removed() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let files = dir.path().join("files");
        fs::create_dir_all(files.join(".git")).unwrap();
        fs::write(files.join("a.md"), "# A\n").unwrap();
        fs::write(files.join(".git/hidden.png"), "x").unwrap();
        // Not readable as a PDF: imported by name, the rest still is too.
        fs::write(files.join("broken #1.pdf"), "x").unwrap();
        fs::write(files.join("z.png"), "x").unwrap();
        let source = Source::new("files", &files);
        let mut mtimes = std::collections::HashMap::new();
        let mut import = || do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap();

        assert_eq!(import(), 3);
        assert_eq!(note_count(&db), 3);
        let conn = rusqlite::Connection::open(&db).unwrap();
        let tags: i64 = conn
            .query_row("SELECT COUNT(*) FROM note_tags", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tags, 0);
        let source_name: String = conn
            .query_row(
                "SELECT source FROM markdown_data WHERE filename = ?1",
                [files.join("z.png").to_string_lossy()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(source_name, "files");
        // Unchanged, the broken one included.
        assert_eq!(import(), 0);

        fs::File::options()
            .write(true)
            .open(files.join("z.png"))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        assert_eq!(import(), 1);

        fs::remove_file(files.join("z.png")).unwrap();
        assert_eq!(import(), 0);
        assert_eq!(note_count(&db), 2);
    }

    #[test]
    fn test_document_with_converted_note_is_skipped() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let notes = dir.path().join("notes");
        fs::create_dir_all(notes.join("other")).unwrap();
        fs::write(notes.join("Prüfung.png"), "x").unwrap();
        fs::write(notes.join("other/Prüfung.png"), "x").unwrap();
        let source = Source::notes(&notes);
        let mut mtimes = std::collections::HashMap::new();
        let mut import = || do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap();
        let names = || -> Vec<String> {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let mut stmt = conn
                .prepare("SELECT filename FROM markdown_data ORDER BY filename")
                .unwrap();
            let rows = stmt.query_map([], |r| r.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };

        assert_eq!(import(), 2);

        // Only the file next to the note is dropped.
        let note = "---\ntype: document\nsource: \"/elsewhere/Prüfung.png\"\n---\n\nText\n";
        fs::write(notes.join("converted.md"), note).unwrap();
        assert_eq!(import(), 1);
        assert_eq!(names(), ["converted.md", "other/Prüfung.png"]);

        fs::remove_file(notes.join("converted.md")).unwrap();
        assert_eq!(import(), 1);
        assert_eq!(names(), ["Prüfung.png", "other/Prüfung.png"]);
    }

    #[test]
    fn test_code_source() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let repo = dir.path().join("repo");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
        fs::write(repo.join("gen.rs"), "fn gen() {}\n").unwrap();
        fs::write(repo.join("logo.png"), "x").unwrap();
        let source = Source::code("repo", &repo);
        let mut mtimes = HashMap::new();
        let mut import = || do_import_with_tracking(&source, &db, &mut mtimes, false).unwrap();

        assert_eq!(import(), 2);
        assert_eq!(import(), 0);
        // No notes that others would link to.
        assert!(crate::commands::list_names::get_note_names(&db, &[]).unwrap().is_empty());
        let conn = rusqlite::Connection::open(&db).unwrap();
        assert!(crate::commands::orphans::find_orphans(&conn, &[], false).unwrap().is_empty());

        // Ignored later: removed, and back once it is not ignored any more.
        fs::write(repo.join(".gitignore"), "gen.rs\n").unwrap();
        assert_eq!(import(), 0);
        assert_eq!(note_count(&db), 1);
        fs::remove_file(repo.join(".gitignore")).unwrap();
        assert_eq!(import(), 1);
        fs::remove_file(repo.join("main.rs")).unwrap();
        assert_eq!(import(), 0);
        assert_eq!(note_count(&db), 1);
    }

    #[test]
    fn test_missing_embeddings_are_filled() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        markdown_parser::init_database_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO segments (filename, start_line, end_line, text, breadcrumb, embedding)
             VALUES ('a.md', 1, 1, 'done', '', x'00'), ('a.md', 2, 2, 'bad', '', NULL),
                    ('a.md', 3, 3, 'good', '', NULL);",
        )
        .unwrap();
        let missing = || -> Vec<String> {
            conn.prepare("SELECT text FROM segments WHERE embedding IS NULL")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };

        // Server down: gives up after the first text and the probe.
        let calls = std::cell::Cell::new(0);
        let down = |_: &str| {
            calls.set(calls.get() + 1);
            Err("unreachable".to_string())
        };
        assert_eq!(fill_missing_embeddings(&conn, None, down).unwrap(), 0);
        assert_eq!(calls.get(), 2);
        assert_eq!(missing(), ["bad", "good"]);

        // One text that can't be embedded doesn't keep the others back.
        let up = |text: &str| match text {
            "bad" => Err("status 400".to_string()),
            _ => Ok(vec![1.0]),
        };
        assert_eq!(fill_missing_embeddings(&conn, Some(Instant::now()), up).unwrap(), 0);
        assert_eq!(fill_missing_embeddings(&conn, None, up).unwrap(), 1);
        assert_eq!(missing(), ["bad"]);
        let done: Vec<u8> = conn
            .query_row("SELECT embedding FROM segments WHERE text = 'done'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(done, [0]);
    }

    #[test]
    fn test_two_sources_share_a_database() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("db.sqlite");
        let (notes, jira) = (dir.path().join("notes"), dir.path().join("jira"));
        fs::create_dir(&notes).unwrap();
        fs::create_dir(&jira).unwrap();
        // Same file name in both directories.
        fs::write(notes.join("A-1.md"), "# Mine\n\napple #mine [[target]]\n").unwrap();
        fs::write(notes.join("target.md"), "# Target\n").unwrap();
        let words = "apple ".repeat(25);
        fs::write(jira.join("A-1.md"), format!("# Issue\n\n{words}#issue [[target]]\n- [ ] do it\n"))
            .unwrap();
        let notes = Source::notes(&notes);
        let jira = Source::new("jira", &jira);
        let jira_file = jira.dir.join("A-1.md").to_string_lossy().to_string();
        let mut mtimes = std::collections::HashMap::new();
        for source in [&notes, &jira, &notes, &jira] {
            do_import_with_tracking(source, &db, &mut mtimes, false).unwrap();
        }
        assert_eq!(note_count(&db), 3);

        let only = |name: &str| vec![name.to_string()];
        let find = |sources: &[String]| -> Vec<String> {
            let criteria = crate::SearchCriteria {
                text: Some("apple".to_string()),
                sort_order: Some(crate::SortOrder::Filename),
                ..Default::default()
            };
            let service = crate::DatabaseService::new(db.to_str().unwrap()).with_sources(sources);
            let notes = service.search_notes(&criteria).unwrap();
            let segments = service.search_segments(&criteria).unwrap();
            let names: Vec<String> = notes.into_iter().map(|n| n.filename).collect();
            let segment_names: Vec<String> = segments.into_iter().map(|s| s.filename).collect();
            assert_eq!(names, segment_names);
            names
        };
        assert_eq!(find(&[]), [jira_file.clone(), "A-1.md".to_string()]);
        assert_eq!(find(&only("notes")), ["A-1.md"]);
        assert_eq!(find(&only("jira")), [jira_file.clone()]);

        let todos = |sources: &[String]| {
            crate::DatabaseService::new(db.to_str().unwrap())
                .with_sources(sources)
                .search_todos(&Default::default())
                .unwrap()
                .len()
        };
        assert_eq!((todos(&only("jira")), todos(&only("notes"))), (1, 0));

        use crate::commands::{backlinks::get_backlinks, metadata::get_unique_values};
        assert_eq!(get_backlinks(&db, "target.md", &[]).unwrap().len(), 2);
        assert_eq!(get_backlinks(&db, "target.md", &only("jira")).unwrap(), [jira_file]);
        assert_eq!(get_unique_values(&db, "tag", &only("jira")).unwrap(), ["issue"]);

        // A directory that is gone (e.g. unmounted) keeps its notes; a file
        // that is gone only affects its own source.
        let moved = dir.path().join("moved");
        fs::rename(&jira.dir, &moved).unwrap();
        assert!(do_import_with_tracking(&jira, &db, &mut mtimes, false).is_err());
        assert_eq!(note_count(&db), 3);
        fs::rename(&moved, &jira.dir).unwrap();
        fs::remove_file(jira.dir.join("A-1.md")).unwrap();
        do_import_with_tracking(&jira, &db, &mut mtimes, false).unwrap();
        assert_eq!(note_count(&db), 2);

        assert_eq!(crate::commands::clear::clear_sources(&db, &only("notes")).unwrap(), 2);
        assert_eq!(note_count(&db), 0);
    }
}
