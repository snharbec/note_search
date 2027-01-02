mod assets;
mod conflicts;
mod find;
mod preferences;
mod links;
mod preview;
mod reveal;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Html,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use crate::database_service::{DatabaseService, NoteResult, TodoResult};
use crate::search_criteria::SearchCriteria;
use crate::sources::{filter_sql, Source, NOT_CODE_SQL};
use crate::commands::backlinks::get_backlinks;
use std::path::Path;

#[derive(Deserialize)]
struct SearchParams {
    /// Legacy plain-text search (full-text for notes, substring for todos).
    text: Option<String>,
    /// Obsidian-like query string (e.g. `@orchard`, `#tag`, `[[link]]`, `word`,
    /// `[attr:val]`, `(A OR B)`). When present, takes precedence over `text`.
    q: Option<String>,
    attributes: Option<String>,
    /// Which results to return: `all` (default), `notes`, or `todos`.
    kind: Option<String>,
    /// Data sources to search (comma-separated); all if missing.
    sources: Option<String>,
}
#[derive(Deserialize)]
struct FindParams {
    /// How many files to return.
    limit: Option<usize>,
    /// Only files changed in the last days.
    days: Option<u32>,
    /// Only files with these (see `find::restriction`).
    filter: Option<String>,
    /// `newest` instead of the best match first.
    sort: Option<String>,
    q: String,
    /// `content` (default) or `files`.
    mode: Option<String>,
    /// `note`, `document`, `spreadsheet`, `mail`, `image` or `code`.
    category: Option<String>,
    sources: Option<String>,
}
#[derive(Deserialize)]
struct NoteParams {
    filename: String,
}
#[derive(Deserialize)]
struct AttributeValuesParams {
    key: String,
    /// The sources that are searched, as for `/api/find`.
    sources: Option<String>,
}

#[derive(Serialize)]
struct SearchResponse {
    notes: Vec<NoteResult>,
    todos: Vec<TodoResult>,
}

#[derive(Serialize)]
struct NoteViewResponse {
    filename: String,
    title: String,
    content: String,
    backlinks: Vec<String>,
    /// Whether `/api/preview` can show the file.
    preview: bool,
    #[serde(rename = "type")]
    kind: Option<String>,
    /// The programming language, for source code.
    language: Option<String>,
    /// For a daily note: the others of its day, from other machines.
    same_day: Vec<String>,
}

#[derive(Serialize)]
struct GraphNode {
    id: String,
    title: String,
    kind: Option<String>,
}

#[derive(Serialize)]
struct GraphEdge {
    source: String,
    target: String,
}

#[derive(Serialize)]
struct GraphResponse {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
}

/// Serves the notes of `selected` data sources (empty = all). With `watch`,
/// `import` is what gets re-imported periodically.
pub async fn start_server(
    addr: SocketAddr,
    database: String,
    selected: Vec<String>,
    watch: bool,
    import: Vec<Source>,
) {
    let note_dir = std::env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string());
    let db_service = Arc::new(DatabaseService::new(&database).with_sources(&selected));

    // One-line startup banner so the user can confirm the binary they're
    // running is the one that's serving and which DB it is reading.
    eprintln!("note_search web: serving on http://{addr}");
    eprintln!("  database: {}", db_service.database_path);
    eprintln!("  note_dir: {note_dir}");

    if watch {
        let watch_db_path = database.clone();
        for source in &import {
            eprintln!("  watch: re-importing '{}' every 60s", source.dir.display());
        }
        let selected = selected.clone();
        std::thread::spawn(move || watch_and_reimport(import, &selected, &watch_db_path));
    }

    let preferences = Router::new()
        .route(
            "/api/sources",
            get(preferences::list_handler).put(preferences::save_handler),
        )
        .with_state(preferences::Preferences::new(&database, &selected));

    let app = Router::new()
        .route("/", get(index_handler))
        .route("/static/{name}", get(assets::handler))
        .route("/api/search", get(search_handler))
        .route("/api/find", get(find_handler))
        .route("/api/start", get(start_handler))
        .route("/api/preview", get(preview::handler))
        .route("/api/reveal", axum::routing::post(reveal::handler))
        .route("/api/open", axum::routing::post(reveal::open_handler))
        .route("/api/edit", axum::routing::post(reveal::edit_handler))
        .route("/api/tags", get(tags_handler))
        .route("/api/links", get(links_handler))
        .route("/api/link", get(links::handler))
        .route("/api/conflicts", get(conflicts::list_handler))
        .route("/api/conflict", get(conflicts::text_handler))
        .route("/api/attributes", get(attributes_handler))
        .route("/api/attribute-values", get(attribute_values_handler))
        .route("/api/graph", get(graph_handler))
        .route("/api/note", get(move |state, query| note_handler(state, query, note_dir)))
        .with_state(db_service)
        .merge(preferences);

    println!("Web server running on http://{}", addr);
    
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
}

/// Periodically re-imports `sources` into `db_path`, mirroring `import --watch`.
/// Runs on its own OS thread for the lifetime of the web server. Follows
/// changes of the sources in the config file (`selected`: names, empty = all).
fn watch_and_reimport(mut sources: Vec<Source>, selected: &[String], db_path: &str) {
    let db_path = std::path::Path::new(db_path);
    let mut file_mtimes = std::collections::HashMap::new();

    loop {
        for source in &sources {
            if let Err(e) =
                crate::commands::import::do_import_with_tracking(source, db_path, &mut file_mtimes, false)
            {
                eprintln!("web watch: import of '{}' failed: {}", source.name, e);
            }
        }
        crate::commands::import::retry_missing_embeddings(db_path);
        std::thread::sleep(std::time::Duration::from_secs(60));

        match crate::sources::configured() {
            Ok(mut configured) => {
                configured.retain(|s| selected.is_empty() || selected.contains(&s.name));
                if !configured.is_empty() {
                    sources = configured;
                }
            }
            Err(e) => eprintln!("web watch: {e}"),
        }
    }
}

/// Runs `work` where it may block: on the database, a program or Ollama.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, (StatusCode, String)> + Send + 'static,
) -> Result<T, (StatusCode, String)> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))
}

/// `db` limited to those of the `requested` sources (comma-separated, `None`
/// = all) that the server offers. `None` if there are none.
fn limit_sources(db: &DatabaseService, requested: Option<&str>) -> Option<DatabaseService> {
    let Some(requested) = requested else {
        return Some(db.clone());
    };
    let sources: Vec<String> = requested
        .split(',')
        .filter(|s| !s.is_empty() && (db.sources.is_empty() || db.sources.iter().any(|d| d == s)))
        .map(str::to_string)
        .collect();
    (!sources.is_empty()).then(|| db.clone().with_sources(&sources))
}

async fn find_handler(
    State(db_service): State<Arc<DatabaseService>>,
    Query(params): Query<FindParams>,
) -> Result<Json<find::Found>, (StatusCode, String)> {
    blocking(move || {
        let input = find::Input::parse(&params.q, &db_service.attributes_in(&params.q));
        let files = params.mode.as_deref() == Some("files");
        // `in:` replaces the selected sources.
        let typed = (!input.sources.is_empty()).then(|| input.sources.join(","));
        let Some(db) = limit_sources(&db_service, typed.as_deref().or(params.sources.as_deref())) else {
            return Ok(Json(find::Found::default()));
        };
        let db = db.with_condition(find::restriction(params.days, params.filter.as_deref().unwrap_or(""), &input.conditions(files)));
        let newest = params.sort.as_deref() == Some("newest");
        let category = params.category.as_deref();
        let limit = params.limit.unwrap_or(find::FILES);
        let found = if files {
            find::search_files(&db, &input, category, limit)
        } else {
            find::search_content(&db, &input, category, limit, newest)
        };
        found
            .map(Json)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))
    })
    .await
}

#[derive(Deserialize)]
struct StartParams {
    sources: Option<String>,
}

/// What the page shows before a search.
#[derive(Default, Serialize)]
struct StartResponse {
    notes: Vec<find::Match>,
    documents: Vec<find::Match>,
    /// All open ones: those with a due date first, then the newest.
    todos: Vec<TodoResult>,
}

async fn start_handler(
    State(db_service): State<Arc<DatabaseService>>,
    Query(params): Query<StartParams>,
) -> Result<Json<StartResponse>, (StatusCode, String)> {
    blocking(move || {
        let Some(db) = limit_sources(&db_service, params.sources.as_deref()) else {
            return Ok(Json(StartResponse::default()));
        };
        let error = |e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"));
        let mut todos = db
            .search_todos(&SearchCriteria { open: Some(true), ..Default::default() })
            .map_err(error)?;
        todos.sort_by_key(|t| {
            let due = t.due_date.clone().filter(|due| !due.is_empty());
            (due.is_none(), due, std::cmp::Reverse(t.updated))
        });
        Ok(Json(StartResponse {
            notes: find::newest(&db, "note").map_err(error)?,
            documents: find::newest(&db, "document").map_err(error)?,
            todos,
        }))
    })
    .await
}

async fn index_handler() -> Html<&'static str> {
    Html(include_str!("static/index.html"))
}

async fn search_handler(
    State(db_service): State<Arc<DatabaseService>>,
    Query(params): Query<SearchParams>,
) -> Result<Json<SearchResponse>, (StatusCode, String)> {
    let Some(db_service) = limit_sources(&db_service, params.sources.as_deref()) else {
        return Ok(Json(SearchResponse { notes: Vec::new(), todos: Vec::new() }));
    };
    let mut criteria = SearchCriteria::default();

    // Prefer the Obsidian-like `q` query string (it supports links, tags, attrs,
    // OR-groups). Fall back to legacy `text` for plain-word search.
    if let Some(q) = params.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match db_service.parse_query(q) {
            Ok(expr) => criteria.query_expr = Some(expr),
            Err(e) => {
                eprintln!("web: failed to parse query {:?}: {}", q, e);
            }
        }
    } else {
        // Full-text search over title, body and frontmatter.
        criteria.text = params.text;
    }

    // Simple attribute parsing: assume "key=value"
    if let Some(attr_str) = params.attributes {
        let parts: Vec<&str> = attr_str.split('=').collect();
        if parts.len() == 2 {
            criteria.attributes.push(crate::attribute_pair::AttributePair::new(parts[0], parts[1]));
        }
    }

    let db_error = |e: rusqlite::Error| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"));

    let kind = params.kind.as_deref().unwrap_or("all");
    let search_notes = || {
        crate::database_service::with_relaxed_fallback(&criteria, |c| db_service.search_notes(c))
            .map(|(notes, _)| notes)
            .map_err(db_error)
    };
    let (notes, todos) = match kind {
        "notes" => (search_notes()?, Vec::new()),
        "todos" => (Vec::new(), db_service.search_todos(&criteria).map_err(db_error)?),
        _ => (search_notes()?, db_service.search_todos(&criteria).map_err(db_error)?),
    };

    Ok(Json(SearchResponse { notes, todos }))
}

/// Normalize a note name/link for cross-matching: lowercase, underscores as
/// spaces. Same scheme `agenda.rs`'s `projects_map` and `backlinks.rs`'s
/// `is_match` use, so graph edges resolve link targets the same way
/// `--links` search and `agenda` already do.
fn normalize_graph_name(s: &str) -> String {
    s.to_lowercase().replace('_', " ")
}

/// Build the node list plus a normalized-name -> filename lookup table
/// (covering each note's full filename and its basename) used to resolve
/// link targets to actual notes.
fn build_graph_nodes(
    notes: &[(String, Option<String>, Option<String>)],
) -> (Vec<GraphNode>, std::collections::HashMap<String, String>) {
    let mut nodes = Vec::with_capacity(notes.len());
    let mut lookup = std::collections::HashMap::new();

    for (filename, title, header_fields) in notes {
        let kind = header_fields.as_deref().and_then(|h| {
            serde_json::from_str::<serde_json::Value>(h).ok().and_then(|v| {
                v.get("type")
                    .and_then(|t| t.as_str())
                    .map(|s| s.to_string())
            })
        });

        let basename = Path::new(filename)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| filename.clone());

        lookup.insert(normalize_graph_name(filename), filename.clone());
        lookup.insert(normalize_graph_name(&basename), filename.clone());

        nodes.push(GraphNode {
            id: filename.clone(),
            title: title.clone().unwrap_or_else(|| filename.clone()),
            kind,
        });
    }

    (nodes, lookup)
}

/// Resolve `(filename, link)` pairs into deduplicated edges between notes
/// that actually exist in the vault. A link that doesn't resolve to a known
/// note is skipped - no placeholder nodes for nonexistent targets.
fn resolve_graph_edges(
    links: &[(String, String)],
    lookup: &std::collections::HashMap<String, String>,
) -> Vec<GraphEdge> {
    let mut seen = std::collections::HashSet::new();
    let mut edges = Vec::new();

    for (filename, link) in links {
        let Some(target) = lookup.get(&normalize_graph_name(link)) else {
            continue;
        };
        if target == filename {
            continue;
        }
        let pair = if filename < target {
            (filename.clone(), target.clone())
        } else {
            (target.clone(), filename.clone())
        };
        if seen.insert(pair.clone()) {
            edges.push(GraphEdge {
                source: pair.0,
                target: pair.1,
            });
        }
    }

    edges
}

async fn graph_handler(
    State(db_service): State<Arc<DatabaseService>>,
) -> Result<Json<GraphResponse>, (StatusCode, String)> {
    let db_error =
        |e: rusqlite::Error| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"));
    let conn = db_service.connect().map_err(db_error)?;

    let source_filter = filter_sql("filename", &db_service.sources);
    let mut notes_stmt = conn
        .prepare(&format!(
            "SELECT filename, title, header_fields FROM markdown_data WHERE {NOT_CODE_SQL} AND {source_filter}"
        ))
        .map_err(db_error)?;
    let notes: Vec<(String, Option<String>, Option<String>)> = notes_stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(db_error)?
        .filter_map(Result::ok)
        .collect();
    drop(notes_stmt);

    let (nodes, lookup) = build_graph_nodes(&notes);

    let mut links_stmt = conn
        .prepare(&format!("SELECT filename, link FROM note_links WHERE {source_filter}"))
        .map_err(db_error)?;
    let links: Vec<(String, String)> = links_stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db_error)?
        .filter_map(Result::ok)
        .collect();
    drop(links_stmt);

    let edges = resolve_graph_edges(&links, &lookup);

    Ok(Json(GraphResponse { nodes, edges }))
}

async fn note_handler(
    State(db_service): State<Arc<DatabaseService>>,
    Query(params): Query<NoteParams>,
    note_dir: String,
) -> Json<NoteViewResponse> {
    let conn = db_service.connect().expect("Failed to connect to database");
    
    let full_path = Path::new(&note_dir).join(&params.filename);
    
    let (title, body, fields): (Option<String>, String, Option<String>) = conn
        .query_row(
            "SELECT title, body, header_fields FROM markdown_data WHERE filename = ?",
            [&params.filename],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap_or_else(|_| (Some("Not found".to_string()), format!("Could not find: {} (Path: {})", params.filename, full_path.display()), None));
    // No fields: not found.
    let fields: Option<serde_json::Value> = fields.and_then(|f| serde_json::from_str(&f).ok());
    let preview = fields
        .as_ref()
        .is_some_and(|f| preview::original(&params.filename, f).is_some());
    let field = |name: &str| fields.as_ref().and_then(|f| f[name].as_str().map(str::to_string));
    let (kind, language) = (field("type"), field("language"));

    let backlinks = get_backlinks(Path::new(&db_service.database_path), &params.filename, &db_service.sources).unwrap_or_default();
    
    let content = body;
    let same_day = crate::machines::same_day(&conn, &params.filename, &db_service.sources).unwrap_or_default();

    Json(NoteViewResponse {
        filename: params.filename,
        title: title.unwrap_or_default(),
        content,
        backlinks,
        preview,
        kind,
        language,
        same_day,
    })
}

#[derive(Debug, serde::Serialize)]
struct ValuesResponse {
    values: Vec<String>,
}

async fn tags_handler(
    State(db_service): State<Arc<DatabaseService>>,
) -> Result<Json<ValuesResponse>, (StatusCode, String)> {
    let values = crate::commands::metadata::get_unique_values(
        Path::new(&db_service.database_path),
        "tag",
        &db_service.sources,
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))?;
    Ok(Json(ValuesResponse { values }))
}

async fn links_handler(
    State(db_service): State<Arc<DatabaseService>>,
) -> Result<Json<ValuesResponse>, (StatusCode, String)> {
    let values = crate::commands::metadata::get_unique_values(
        Path::new(&db_service.database_path),
        "link",
        &db_service.sources,
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))?;
    Ok(Json(ValuesResponse { values }))
}

async fn attributes_handler(
    State(db_service): State<Arc<DatabaseService>>,
) -> Result<Json<ValuesResponse>, (StatusCode, String)> {
    let values =
        crate::commands::metadata::get_all_attributes(Path::new(&db_service.database_path), &db_service.sources)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))?;
    Ok(Json(ValuesResponse { values }))
}

async fn attribute_values_handler(
    State(db_service): State<Arc<DatabaseService>>,
    Query(params): Query<AttributeValuesParams>,
) -> Result<Json<ValuesResponse>, (StatusCode, String)> {
    let Some(db_service) = limit_sources(&db_service, params.sources.as_deref()) else {
        return Ok(Json(ValuesResponse { values: Vec::new() }));
    };
    let field = format!("attr:{}", params.key);
    let values =
        crate::commands::metadata::get_unique_values(Path::new(&db_service.database_path), &field, &db_service.sources)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")))?;
    Ok(Json(ValuesResponse { values }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_limit_sources() {
        let sources = |served: &[&str], requested: Option<&str>| {
            let served: Vec<String> = served.iter().map(|s| s.to_string()).collect();
            limit_sources(&DatabaseService::new("x").with_sources(&served), requested)
                .map(|db| db.sources.join(","))
        };
        assert_eq!(sources(&[], None).as_deref(), Some(""));
        assert_eq!(sources(&[], Some("a,b")).as_deref(), Some("a,b"));
        // Never "all" when nothing is left.
        assert_eq!(sources(&[], Some("")), None);
        assert_eq!(sources(&["a"], Some("a,b")).as_deref(), Some("a"));
        assert_eq!(sources(&["a"], Some("b")), None);
    }

    #[test]
    fn test_graph_edges_resolve_by_basename_and_filename_skip_unresolved() {
        let notes = vec![
            ("a.md".to_string(), Some("Note A".to_string()), None),
            ("sub/b.md".to_string(), Some("Note B".to_string()), None),
        ];
        let (nodes, lookup) = build_graph_nodes(&notes);
        assert_eq!(nodes.len(), 2);

        let links = vec![
            ("a.md".to_string(), "b".to_string()), // resolves by basename
            ("a.md".to_string(), "sub/b.md".to_string()), // resolves by full filename, same edge -> deduped
            ("a.md".to_string(), "Nonexistent".to_string()), // unresolved -> skipped
            ("a.md".to_string(), "a".to_string()), // self-link -> skipped
        ];
        let edges = resolve_graph_edges(&links, &lookup);

        assert_eq!(edges.len(), 1);
        let mut pair = [edges[0].source.clone(), edges[0].target.clone()];
        pair.sort();
        assert_eq!(pair, ["a.md".to_string(), "sub/b.md".to_string()]);
    }

    #[test]
    fn test_graph_edges_underscore_space_normalization() {
        let notes = vec![("project_x.md".to_string(), Some("Project X".to_string()), None)];
        let (_, lookup) = build_graph_nodes(&notes);

        let links = vec![("other.md".to_string(), "Project X".to_string())];
        let edges = resolve_graph_edges(&links, &lookup);

        assert_eq!(edges.len(), 1);
    }

    #[test]
    fn test_graph_nodes_extract_kind_from_header_fields() {
        let notes = vec![(
            "p.md".to_string(),
            Some("P".to_string()),
            Some(r#"{"type":"project"}"#.to_string()),
        )];
        let (nodes, _) = build_graph_nodes(&notes);
        assert_eq!(nodes[0].kind.as_deref(), Some("project"));
    }
}