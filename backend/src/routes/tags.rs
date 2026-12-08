use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::AuthSession,
    error::{AppError, AppResult},
    state::AppState,
};

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct TagItem {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub document_count: i64,
    pub created_at: DateTime<Utc>,
}

pub async fn list_tags(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<Vec<TagItem>>> {
    let rows: Vec<TagItem> = sqlx::query_as(
        "SELECT t.id, t.name, t.color, t.created_at, COUNT(dt.document_id) AS document_count
         FROM tags t
         LEFT JOIN document_tags dt ON dt.tag_id = t.id
         GROUP BY t.id
         ORDER BY document_count DESC, t.name ASC",
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateTagRequest {
    pub name: String,
    pub color: Option<String>,
}

pub async fn create_tag(
    State(state): State<AppState>,
    _auth: AuthSession,
    Json(req): Json<CreateTagRequest>,
) -> AppResult<Json<TagItem>> {
    let name = req.name.trim().trim_start_matches('#');
    if name.is_empty() || name.len() > 40 {
        return Err(AppError::BadRequest("标签名称长度需在 1 到 40 字符之间".to_string()));
    }

    let row: TagItem = sqlx::query_as(
        "INSERT INTO tags (name, color)
         VALUES ($1, $2)
         ON CONFLICT (name) DO UPDATE SET color = EXCLUDED.color
         RETURNING id, name, color, created_at,
                   (SELECT COUNT(*) FROM document_tags dt WHERE dt.tag_id = tags.id) AS document_count",
    )
    .bind(name)
    .bind(req.color.as_deref().unwrap_or("#5A6270"))
    .fetch_one(&state.db)
    .await?;

    Ok(Json(row))
}

pub async fn delete_tag(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    let affected = sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?
        .rows_affected();

    if affected == 0 {
        return Err(AppError::NotFound("标签不存在".to_string()));
    }

    Ok(Json(serde_json::json!({ "ok": true })))
}
