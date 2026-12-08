use std::collections::HashMap;

use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use tokio::fs;
use uuid::Uuid;

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

use crate::{
    auth::AuthSession,
    error::{AppError, AppResult},
    state::AppState,
    storage::{detect_mime_and_kind, release_blob, save_stream_to_blob, stream_file_response},
};

#[derive(Serialize, Clone)]
pub struct TagBrief {
    pub id: Uuid,
    pub name: String,
    pub color: String,
}

#[derive(Serialize)]
pub struct DocumentItem {
    pub id: Uuid,
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub blob_sha256: String,
    pub title: String,
    pub original_filename: String,
    pub extension: String,
    pub mime_type: String,
    pub file_kind: String,
    pub file_size: i64,
    pub has_thumbnail: bool,
    pub description: String,
    pub ai_summary: String,
    pub index_status: String,
    pub index_error: Option<String>,
    pub tags: Vec<TagBrief>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct DocumentDetail {
    #[serde(flatten)]
    pub item: DocumentItem,
    pub extracted_text_preview: String,
    pub chunk_count: i64,
    pub metadata: serde_json::Value,
}

#[derive(sqlx::FromRow)]
struct DocRow {
    id: Uuid,
    category_id: Option<Uuid>,
    category_name: Option<String>,
    blob_sha256: String,
    title: String,
    original_filename: String,
    extension: String,
    mime_type: String,
    file_kind: String,
    file_size: i64,
    thumbnail_path: Option<String>,
    description: String,
    ai_summary: String,
    index_status: String,
    index_error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn load_tags_for_docs(
    state: &AppState,
    doc_ids: &[Uuid],
) -> AppResult<HashMap<Uuid, Vec<TagBrief>>> {
    let mut map: HashMap<Uuid, Vec<TagBrief>> = HashMap::new();
    if doc_ids.is_empty() {
        return Ok(map);
    }

    let rows: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT dt.document_id, t.id, t.name, t.color
         FROM document_tags dt
         JOIN tags t ON t.id = dt.tag_id
         WHERE dt.document_id = ANY($1)
         ORDER BY t.name ASC",
    )
    .bind(doc_ids)
    .fetch_all(&state.db)
    .await?;

    for (doc_id, id, name, color) in rows {
        map.entry(doc_id)
            .or_default()
            .push(TagBrief { id, name, color });
    }
    Ok(map)
}

fn doc_row_to_item(row: DocRow, tags: Vec<TagBrief>) -> DocumentItem {
    DocumentItem {
        id: row.id,
        category_id: row.category_id,
        category_name: row.category_name,
        blob_sha256: row.blob_sha256,
        title: row.title,
        original_filename: row.original_filename,
        extension: row.extension,
        mime_type: row.mime_type,
        file_kind: row.file_kind,
        file_size: row.file_size,
        has_thumbnail: row.thumbnail_path.is_some(),
        description: row.description,
        ai_summary: row.ai_summary,
        index_status: row.index_status,
        index_error: row.index_error,
        tags,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

pub async fn enqueue_index_job(state: &AppState, doc_id: Uuid) -> AppResult<()> {
    sqlx::query(
        "UPDATE documents SET index_status = 'pending', index_error = NULL, updated_at = NOW() WHERE id = $1",
    )
    .bind(doc_id)
    .execute(&state.db)
    .await?;

    sqlx::query(
        "INSERT INTO processing_jobs (document_id, job_type, status) VALUES ($1, 'index_document', 'queued')",
    )
    .bind(doc_id)
    .execute(&state.db)
    .await?;

    state.worker_notify.notify_one();
    Ok(())
}

pub async fn upload_documents(
    State(state): State<AppState>,
    _auth: AuthSession,
    mut multipart: Multipart,
) -> AppResult<Json<Vec<DocumentItem>>> {
    let mut category_id: Option<Uuid> = None;
    let mut auto_classify = true;
    let mut description = String::new();
    let mut tag_ids: Vec<Uuid> = Vec::new();
    let mut uploaded_ids: Vec<Uuid> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("解析上传表单失败: {e}")))?
    {
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "category_id" => {
                let text = field.text().await.unwrap_or_default();
                let trimmed = text.trim();
                if !trimmed.is_empty() && trimmed != "null" {
                    category_id = Some(
                        Uuid::parse_str(trimmed)
                            .map_err(|_| AppError::BadRequest("无效的分类 ID".to_string()))?,
                    );
                }
            }
            "auto_classify" => {
                let text = field.text().await.unwrap_or_default();
                let lower = text.trim().to_lowercase();
                auto_classify = !matches!(lower.as_str(), "0" | "false" | "no");
            }
            "description" => {
                description = field.text().await.unwrap_or_default().trim().to_string();
            }
            "tag_ids" => {
                let text = field.text().await.unwrap_or_default();
                for part in text.split(',') {
                    let t = part.trim();
                    if !t.is_empty() {
                        if let Ok(uid) = Uuid::parse_str(t) {
                            tag_ids.push(uid);
                        }
                    }
                }
            }
            "file" | "files" => {
                let original_filename = field
                    .file_name()
                    .map(|s| s.to_string())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "untitled.bin".to_string());

                let saved = save_stream_to_blob(&state.config, &state.db, field).await?;
                let (extension, mime_type, file_kind) =
                    detect_mime_and_kind(&original_filename, &saved.header_sample);

                // Automatically classify every uploaded file by its normalized extension (no extension -> "其他")
                let effective_category_id = if auto_classify {
                    Some(
                        crate::routes::categories::ensure_extension_category(&state.db, &extension)
                            .await?,
                    )
                } else {
                    category_id
                };

                let title = original_filename.clone();
                let doc_id: Uuid = sqlx::query_scalar(
                    "INSERT INTO documents (
                        category_id, blob_sha256, title, original_filename,
                        extension, mime_type, file_kind, file_size, description, index_status
                    ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'pending')
                    RETURNING id",
                )
                .bind(effective_category_id)
                .bind(&saved.sha256)
                .bind(&title)
                .bind(&original_filename)
                .bind(&extension)
                .bind(&mime_type)
                .bind(&file_kind)
                .bind(saved.file_size)
                .bind(&description)
                .fetch_one(&state.db)
                .await?;

                for tid in &tag_ids {
                    let _ = sqlx::query(
                        "INSERT INTO document_tags (document_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                    )
                    .bind(doc_id)
                    .bind(tid)
                    .execute(&state.db)
                    .await;
                }

                enqueue_index_job(&state, doc_id).await?;
                uploaded_ids.push(doc_id);
            }
            _ => {}
        }
    }

    if uploaded_ids.is_empty() {
        return Err(AppError::BadRequest("未检测到上传文件".to_string()));
    }

    let rows: Vec<DocRow> = sqlx::query_as(
        "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                d.created_at, d.updated_at
         FROM documents d
         LEFT JOIN categories c ON c.id = d.category_id
         WHERE d.id = ANY($1)
         ORDER BY d.created_at DESC",
    )
    .bind(&uploaded_ids)
    .fetch_all(&state.db)
    .await?;

    let mut tag_map = load_tags_for_docs(&state, &uploaded_ids).await?;
    let items = rows
        .into_iter()
        .map(|r| {
            let tags = tag_map.remove(&r.id).unwrap_or_default();
            doc_row_to_item(r, tags)
        })
        .collect();

    Ok(Json(items))
}

#[derive(Deserialize)]
pub struct ListDocumentsQuery {
    pub category_id: Option<Uuid>,
    pub uncategorized: Option<bool>,
    pub tag_id: Option<Uuid>,
    pub file_kind: Option<String>,
    pub index_status: Option<String>,
    pub sort: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

#[derive(Serialize)]
pub struct DocumentListResponse {
    pub items: Vec<DocumentItem>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

pub async fn list_documents(
    State(state): State<AppState>,
    _auth: AuthSession,
    Query(q): Query<ListDocumentsQuery>,
) -> AppResult<Json<DocumentListResponse>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(40).clamp(1, 200);
    let offset = (page - 1) * page_size;
    let uncategorized = q.uncategorized.unwrap_or(false);

    // Expand category_id to include all nested child categories
    let category_ids: Option<Vec<Uuid>> = if let Some(cid) = q.category_id {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "WITH RECURSIVE sub AS (
                SELECT id FROM categories WHERE id = $1
                UNION ALL
                SELECT c.id FROM categories c JOIN sub s ON c.parent_id = s.id
            )
            SELECT id FROM sub",
        )
        .bind(cid)
        .fetch_all(&state.db)
        .await?;
        Some(ids)
    } else {
        None
    };

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM documents d
         WHERE ($1::bool = FALSE OR d.category_id IS NULL)
           AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
           AND ($3::uuid IS NULL OR EXISTS (
                SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $3
           ))
           AND ($4::text IS NULL OR d.file_kind = $4)
           AND ($5::text IS NULL OR d.index_status = $5)",
    )
    .bind(uncategorized)
    .bind(&category_ids)
    .bind(q.tag_id)
    .bind(q.file_kind.as_deref().filter(|s| !s.is_empty() && *s != "all"))
    .bind(q.index_status.as_deref().filter(|s| !s.is_empty() && *s != "all"))
    .fetch_one(&state.db)
    .await?;

    let sql: &'static str = match q.sort.as_deref() {
        Some("created_asc") => {
            "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                    d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                    d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                    d.created_at, d.updated_at
             FROM documents d
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE ($1::bool = FALSE OR d.category_id IS NULL)
               AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
               AND ($3::uuid IS NULL OR EXISTS (
                    SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $3
               ))
               AND ($4::text IS NULL OR d.file_kind = $4)
               AND ($5::text IS NULL OR d.index_status = $5)
             ORDER BY d.created_at ASC
             LIMIT $6 OFFSET $7"
        }
        Some("size_desc") => {
            "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                    d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                    d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                    d.created_at, d.updated_at
             FROM documents d
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE ($1::bool = FALSE OR d.category_id IS NULL)
               AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
               AND ($3::uuid IS NULL OR EXISTS (
                    SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $3
               ))
               AND ($4::text IS NULL OR d.file_kind = $4)
               AND ($5::text IS NULL OR d.index_status = $5)
             ORDER BY d.file_size DESC, d.created_at DESC
             LIMIT $6 OFFSET $7"
        }
        Some("title_asc") => {
            "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                    d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                    d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                    d.created_at, d.updated_at
             FROM documents d
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE ($1::bool = FALSE OR d.category_id IS NULL)
               AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
               AND ($3::uuid IS NULL OR EXISTS (
                    SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $3
               ))
               AND ($4::text IS NULL OR d.file_kind = $4)
               AND ($5::text IS NULL OR d.index_status = $5)
             ORDER BY d.title ASC, d.created_at DESC
             LIMIT $6 OFFSET $7"
        }
        _ => {
            "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                    d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                    d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                    d.created_at, d.updated_at
             FROM documents d
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE ($1::bool = FALSE OR d.category_id IS NULL)
               AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
               AND ($3::uuid IS NULL OR EXISTS (
                    SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $3
               ))
               AND ($4::text IS NULL OR d.file_kind = $4)
               AND ($5::text IS NULL OR d.index_status = $5)
             ORDER BY d.created_at DESC
             LIMIT $6 OFFSET $7"
        }
    };

    let rows: Vec<DocRow> = sqlx::query_as(sql)
        .bind(uncategorized)
        .bind(&category_ids)
        .bind(q.tag_id)
        .bind(q.file_kind.as_deref().filter(|s| !s.is_empty() && *s != "all"))
        .bind(q.index_status.as_deref().filter(|s| !s.is_empty() && *s != "all"))
        .bind(page_size)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;

    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let mut tag_map = load_tags_for_docs(&state, &ids).await?;
    let items = rows
        .into_iter()
        .map(|r| {
            let tags = tag_map.remove(&r.id).unwrap_or_default();
            doc_row_to_item(r, tags)
        })
        .collect();

    Ok(Json(DocumentListResponse {
        items,
        total,
        page,
        page_size,
    }))
}

pub async fn get_document(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<DocumentDetail>> {
    let row: Option<DocRow> = sqlx::query_as(
        "SELECT d.id, d.category_id, c.name AS category_name, d.blob_sha256, d.title,
                d.original_filename, d.extension, d.mime_type, d.file_kind, d.file_size,
                d.thumbnail_path, d.description, d.ai_summary, d.index_status, d.index_error,
                d.created_at, d.updated_at
         FROM documents d
         LEFT JOIN categories c ON c.id = d.category_id
         WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound("文档不存在".to_string()));
    };

    let (extracted_text, metadata): (String, serde_json::Value) =
        sqlx::query_as("SELECT extracted_text, metadata FROM documents WHERE id = $1")
            .bind(id)
            .fetch_one(&state.db)
            .await?;

    let chunk_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM document_chunks WHERE document_id = $1")
            .bind(id)
            .fetch_one(&state.db)
            .await?;

    let mut tag_map = load_tags_for_docs(&state, &[id]).await?;
    let tags = tag_map.remove(&id).unwrap_or_default();
    let preview: String = extracted_text.chars().take(6000).collect();

    Ok(Json(DocumentDetail {
        item: doc_row_to_item(row, tags),
        extracted_text_preview: preview,
        chunk_count,
        metadata,
    }))
}

#[derive(Deserialize)]
pub struct UpdateDocumentRequest {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub category_id: Option<Option<Uuid>>,
    pub description: Option<String>,
    pub ai_summary: Option<String>,
    pub tag_ids: Option<Vec<Uuid>>,
}

pub async fn update_document(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateDocumentRequest>,
) -> AppResult<Json<DocumentDetail>> {
    let current: Option<(String, Option<Uuid>, String, String)> = sqlx::query_as(
        "SELECT title, category_id, description, ai_summary FROM documents WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some((cur_title, cur_cat, cur_desc, cur_summary)) = current else {
        return Err(AppError::NotFound("文档不存在".to_string()));
    };

    let next_title = match req.title {
        Some(t) => {
            let trimmed = t.trim().to_string();
            if trimmed.is_empty() {
                return Err(AppError::BadRequest("文档标题不能为空".to_string()));
            }
            trimmed
        }
        None => cur_title,
    };
    let next_cat = req.category_id.unwrap_or(cur_cat);
    let next_desc = req.description.unwrap_or(cur_desc);
    let next_summary = req.ai_summary.unwrap_or(cur_summary);

    sqlx::query(
        "UPDATE documents
         SET title = $2, category_id = $3, description = $4, ai_summary = $5, updated_at = NOW()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&next_title)
    .bind(next_cat)
    .bind(&next_desc)
    .bind(&next_summary)
    .execute(&state.db)
    .await?;

    if let Some(tag_ids) = req.tag_ids {
        sqlx::query("DELETE FROM document_tags WHERE document_id = $1")
            .bind(id)
            .execute(&state.db)
            .await?;
        for tid in tag_ids {
            let _ = sqlx::query(
                "INSERT INTO document_tags (document_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(id)
            .bind(tid)
            .execute(&state.db)
            .await;
        }
    }

    // Re-index metadata/chunks asynchronously in background so search reflects edits
    enqueue_index_job(&state, id).await?;

    get_document(State(state), _auth, Path(id)).await
}

pub async fn delete_document(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "DELETE FROM documents WHERE id = $1 RETURNING blob_sha256, thumbnail_path",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some((sha256, thumb_path)) = row else {
        return Err(AppError::NotFound("文档不存在".to_string()));
    };

    if let Some(rel) = thumb_path {
        let _ = fs::remove_file(state.config.storage_dir.join(rel)).await;
    }
    release_blob(&state.config, &state.db, &sha256).await?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn fetch_doc_blob(state: &AppState, id: Uuid) -> AppResult<(String, String, String)> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT b.storage_path, d.mime_type, d.original_filename
         FROM documents d
         JOIN blobs b ON b.sha256 = d.blob_sha256
         WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    row.ok_or_else(|| AppError::NotFound("文档不存在".to_string()))
}

pub async fn preview_content(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let (rel_path, mime_type, filename) = fetch_doc_blob(&state, id).await?;
    let full_path = state.config.storage_dir.join(rel_path);
    stream_file_response(&full_path, &mime_type, &filename, true, &headers).await
}

pub async fn download_content(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let (rel_path, mime_type, filename) = fetch_doc_blob(&state, id).await?;
    let full_path = state.config.storage_dir.join(rel_path);
    stream_file_response(&full_path, &mime_type, &filename, false, &headers).await
}

pub async fn get_thumbnail(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Response> {
    let thumb_path: Option<Option<String>> =
        sqlx::query_scalar("SELECT thumbnail_path FROM documents WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;

    let Some(Some(rel)) = thumb_path else {
        return Err(AppError::NotFound("无缩略图".to_string()));
    };

    let bytes = fs::read(state.config.storage_dir.join(rel))
        .await
        .map_err(|_| AppError::NotFound("缩略图文件不存在".to_string()))?;

    let resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(axum::body::Body::from(bytes))
        .map_err(|e| AppError::Internal(e.to_string()))?;

    Ok(resp.into_response())
}

pub async fn reindex_document(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM documents WHERE id = $1)")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(AppError::NotFound("文档不存在".to_string()));
    }

    enqueue_index_job(&state, id).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::UpdateDocumentRequest;
    use uuid::Uuid;

    #[test]
    fn update_document_distinguishes_omitted_and_explicit_null_category() {
        let omitted: UpdateDocumentRequest = serde_json::from_str(r#"{"title":"A"}"#).unwrap();
        assert_eq!(omitted.category_id, None);

        let cleared: UpdateDocumentRequest = serde_json::from_str(r#"{"category_id":null}"#).unwrap();
        assert_eq!(cleared.category_id, Some(None));

        let id = Uuid::new_v4();
        let set_val: UpdateDocumentRequest =
            serde_json::from_str(&format!(r#"{{"category_id":"{id}"}}"#)).unwrap();
        assert_eq!(set_val.category_id, Some(Some(id)));
    }
}
