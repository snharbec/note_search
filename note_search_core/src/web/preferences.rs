//! The data sources in the web page's preferences, kept in the config file.

use crate::commands::import::{do_import_with_tracking, retry_missing_embeddings};
use crate::commands::sources::counts_and_opt_in;
use crate::document_parser::find_program;
use crate::sources::{self, Source, SourceEntry};
use axum::{
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, StatusCode},
    Json,
};
use serde::Serialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Preferences {
    database: String,
    /// The server's `--source`; empty = all.
    served: Vec<String>,
    /// Sources being imported, or why that failed.
    status: Arc<Mutex<HashMap<String, String>>>,
}

#[derive(Serialize)]
pub struct SourceInfo {
    name: String,
    dir: String,
    code: bool,
    /// Searched only if it is asked for.
    mail: bool,
    count: i64,
    /// In the config file, so it can be changed here. Not so for
    /// NOTE_SEARCH_DIR, and for sources that are only in the database.
    editable: bool,
    served: bool,
    status: Option<String>,
}

#[derive(Serialize)]
pub struct SourcesResponse {
    sources: Vec<SourceInfo>,
    /// Whether this client may change them.
    can_edit: bool,
    /// Whether this client may open files in Emacs, and it is installed.
    emacs: bool,
}

type Error = (StatusCode, String);

impl Preferences {
    pub fn new(database: &str, served: &[String]) -> Self {
        Preferences {
            database: database.to_string(),
            served: served.to_vec(),
            status: Default::default(),
        }
    }

    fn list(&self) -> Result<Vec<SourceInfo>, String> {
        let (counts, opt_in) = counts_and_opt_in(Path::new(&self.database)).map_err(|e| e.to_string())?;
        let status = self.status.lock().unwrap();
        let info = |name: &str, dir: String, code: bool, mail: bool, editable: bool| SourceInfo {
            name: name.to_string(),
            dir,
            code,
            mail,
            count: counts.iter().find(|(n, _)| n == name).map_or(0, |(_, count)| *count),
            editable,
            served: self.served.is_empty() || self.served.iter().any(|s| s == name),
            status: status.get(name).cloned(),
        };
        let configured = sources::configured()?;
        let mut list: Vec<SourceInfo> = configured
            .iter()
            .map(|s| {
                let mut entry = info(&s.name, s.dir.display().to_string(), s.code, s.mail, !s.is_default());
                if entry.status.is_none() && !s.dir.is_dir() {
                    entry.status = Some("Directory missing".to_string());
                }
                entry
            })
            .collect();
        for (name, _) in &counts {
            if !configured.iter().any(|s| s.name == *name) {
                list.push(info(name, String::new(), false, opt_in.contains(name), false));
            }
        }
        Ok(list)
    }

    /// Import new sources, so that they can be searched right away.
    fn import(&self, added: Vec<Source>) {
        let set = |name: &str, status: Option<String>| {
            let mut all = self.status.lock().unwrap();
            match status {
                Some(status) => all.insert(name.to_string(), status),
                None => all.remove(name),
            };
        };
        for source in &added {
            set(&source.name, Some("Importing…".to_string()));
        }
        let db_path = Path::new(&self.database);
        for source in &added {
            let result = do_import_with_tracking(source, db_path, &mut HashMap::new(), false);
            let error = result.err().map(|e| format!("Import failed: {e}"));
            if let Some(error) = &error {
                eprintln!("web: source '{}': {}", source.name, error);
            }
            set(&source.name, error);
        }
        retry_missing_embeddings(db_path);
    }
}

pub async fn list_handler(
    State(preferences): State<Preferences>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<SourcesResponse>, Error> {
    super::blocking(move || {
        Ok(Json(SourcesResponse {
            sources: preferences
                .list()
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?,
            can_edit: is_local(client, &headers),
            emacs: is_local(client, &headers) && find_program("emacsclient").is_some(),
        }))
    })
    .await
}

/// Replaces the sources of the config file by those sent. Taking the body as
/// `Json` keeps other sites out: browsers ask before sending that type.
pub async fn save_handler(
    State(preferences): State<Preferences>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(entries): Json<Vec<SourceEntry>>,
) -> Result<StatusCode, Error> {
    if !is_local(client, &headers) {
        return Err((
            StatusCode::FORBIDDEN,
            "Data sources can only be changed on the computer the server runs on (http://localhost)".to_string(),
        ));
    }
    super::blocking(move || {
        let added = sources::save(&entries).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        if !added.is_empty() {
            std::thread::spawn(move || preferences.import(added));
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// Whether the page was opened on this computer. Adding a source makes the
/// files of any directory readable, and the server listens on all interfaces.
/// The host name is checked against sites whose name resolves to 127.0.0.1.
pub fn is_local(client: SocketAddr, headers: &HeaderMap) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(name, port)| {
        if port.ends_with(']') { host } else { name }
    });
    client.ip().to_canonical().is_loopback() && matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_local() {
        let check = |client: &str, host: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, host.parse().unwrap());
            is_local(client.parse().unwrap(), &headers)
        };
        assert!(check("127.0.0.1:5000", "localhost:3000"));
        assert!(check("127.0.0.1:5000", "127.0.0.1"));
        assert!(check("[::1]:5000", "[::1]"));
        assert!(!check("192.168.1.5:5000", "localhost:3000"));
        assert!(!check("127.0.0.1:5000", "evil.example:3000"));
    }
}
