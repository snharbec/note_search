//! Copies that Syncthing made of files changed on two computers.

use crate::database_service::DatabaseService;
use crate::machines::{self, Conflict};
use crate::sources;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Those of the served sources.
pub fn all(db: &DatabaseService) -> Result<Vec<Conflict>, String> {
    let mut configured = sources::configured()?;
    configured.retain(|s| db.sources.is_empty() || db.sources.contains(&s.name));
    Ok(machines::conflicts(&configured))
}

pub async fn list_handler(
    State(db): State<Arc<DatabaseService>>,
) -> Result<Json<Vec<Conflict>>, (StatusCode, String)> {
    super::blocking(move || all(&db).map(Json).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))).await
}

#[derive(Deserialize)]
pub struct TextParams {
    copy: String,
}

/// `None` for a file that is gone or no text.
#[derive(Serialize)]
pub struct Texts {
    original: Option<String>,
    copy: Option<String>,
}

pub async fn text_handler(
    State(db): State<Arc<DatabaseService>>,
    Query(params): Query<TextParams>,
) -> Result<Json<Texts>, (StatusCode, String)> {
    super::blocking(move || {
        // Only listed files can be read.
        let conflict = all(&db)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
            .into_iter()
            .find(|c| c.copy == params.copy)
            .ok_or((StatusCode::NOT_FOUND, "The copy is no longer there".to_string()))?;
        Ok(Json(Texts {
            original: std::fs::read_to_string(&conflict.original_path).ok(),
            copy: std::fs::read_to_string(&conflict.copy_path).ok(),
        }))
    })
    .await
}
