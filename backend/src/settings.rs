use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    auth::AuthSession,
    config::Config,
    crypto::{decrypt_secret, encrypt_secret, mask_api_key},
    error::{AppError, AppResult},
    state::AppState,
};

const AI_SETTINGS_KEY: &str = "ai_config";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfig {
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_chat_model")]
    pub chat_model: String,
    #[serde(default = "default_embedding_model")]
    pub embedding_model: String,
    #[serde(default = "default_vision_model")]
    pub vision_model: String,
    #[serde(default = "default_true")]
    pub enable_vision: bool,
    #[serde(default = "default_true")]
    pub enable_auto_summary: bool,
}

fn default_base_url() -> String {
    "https://api.siliconflow.cn/v1".to_string()
}
fn default_chat_model() -> String {
    "deepseek-ai/DeepSeek-V3".to_string()
}
fn default_embedding_model() -> String {
    "BAAI/bge-m3".to_string()
}
fn default_vision_model() -> String {
    "Qwen/Qwen3-VL-8B-Instruct".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            api_key: String::new(),
            chat_model: default_chat_model(),
            embedding_model: default_embedding_model(),
            vision_model: default_vision_model(),
            enable_vision: true,
            enable_auto_summary: true,
        }
    }
}

impl AiConfig {
    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.api_key.trim().is_empty()
    }

    pub fn normalized_base_url(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }
}

pub async fn load_ai_config(db: &PgPool, config: &Config) -> AppResult<AiConfig> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM system_settings WHERE key = $1")
            .bind(AI_SETTINGS_KEY)
            .fetch_optional(db)
            .await?;

    let Some((val,)) = row else {
        return Ok(AiConfig::default());
    };

    let mut cfg: AiConfig = serde_json::from_value(val).unwrap_or_default();
    if !cfg.api_key.is_empty() {
        cfg.api_key = decrypt_secret(&cfg.api_key, &config.app_secret_key).unwrap_or_default();
    }
    Ok(cfg)
}

#[derive(Serialize)]
pub struct AiSettingsView {
    pub base_url: String,
    pub has_api_key: bool,
    pub api_key_masked: String,
    pub chat_model: String,
    pub embedding_model: String,
    pub vision_model: String,
    pub enable_vision: bool,
    pub enable_auto_summary: bool,
}

pub async fn get_ai_settings(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<AiSettingsView>> {
    let cfg = load_ai_config(&state.db, &state.config).await?;
    Ok(Json(AiSettingsView {
        base_url: cfg.base_url,
        has_api_key: !cfg.api_key.is_empty(),
        api_key_masked: mask_api_key(&cfg.api_key),
        chat_model: cfg.chat_model,
        embedding_model: cfg.embedding_model,
        vision_model: cfg.vision_model,
        enable_vision: cfg.enable_vision,
        enable_auto_summary: cfg.enable_auto_summary,
    }))
}

#[derive(Deserialize)]
pub struct UpdateAiSettingsRequest {
    pub base_url: String,
    /// Omit or pass empty string to keep existing key; pass "__CLEAR__" to remove key
    pub api_key: Option<String>,
    pub chat_model: String,
    pub embedding_model: String,
    pub vision_model: String,
    pub enable_vision: bool,
    pub enable_auto_summary: bool,
}

pub async fn update_ai_settings(
    State(state): State<AppState>,
    _auth: AuthSession,
    Json(req): Json<UpdateAiSettingsRequest>,
) -> AppResult<Json<AiSettingsView>> {
    let existing = load_ai_config(&state.db, &state.config).await?;
    let next_raw_key = match req.api_key.as_deref().map(str::trim) {
        Some("__CLEAR__") => String::new(),
        Some(k) if !k.is_empty() => k.to_string(),
        _ => existing.api_key,
    };

    let encrypted_key = encrypt_secret(&next_raw_key, &state.config.app_secret_key)?;
    let stored = AiConfig {
        base_url: req.base_url.trim().to_string(),
        api_key: encrypted_key,
        chat_model: req.chat_model.trim().to_string(),
        embedding_model: req.embedding_model.trim().to_string(),
        vision_model: req.vision_model.trim().to_string(),
        enable_vision: req.enable_vision,
        enable_auto_summary: req.enable_auto_summary,
    };

    let val = serde_json::to_value(&stored).map_err(|e| AppError::Internal(e.to_string()))?;
    sqlx::query(
        "INSERT INTO system_settings (key, value, updated_at)
         VALUES ($1, $2, NOW())
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
    )
    .bind(AI_SETTINGS_KEY)
    .bind(val)
    .execute(&state.db)
    .await?;

    get_ai_settings(State(state), _auth).await
}

#[derive(Serialize)]
pub struct VaultStatsResponse {
    pub total_documents: i64,
    pub total_bytes: i64,
    pub unique_blob_bytes: i64,
    pub total_categories: i64,
    pub total_tags: i64,
    pub indexed_ready: i64,
    pub indexed_pending: i64,
    pub indexed_keyword_only: i64,
    pub indexed_failed: i64,
    pub queued_jobs: i64,
    pub ai_configured: bool,
}

pub async fn get_stats(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<VaultStatsResponse>> {
    let (total_documents, total_bytes): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(file_size), 0)::BIGINT FROM documents",
    )
    .fetch_one(&state.db)
    .await?;

    let unique_blob_bytes: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(file_size), 0)::BIGINT FROM blobs")
            .fetch_one(&state.db)
            .await?;

    let total_categories: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM categories")
        .fetch_one(&state.db)
        .await?;
    let total_tags: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tags")
        .fetch_one(&state.db)
        .await?;

    let indexed_ready: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM documents WHERE index_status = 'ready'")
            .fetch_one(&state.db)
            .await?;
    let indexed_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM documents WHERE index_status IN ('pending', 'processing')",
    )
    .fetch_one(&state.db)
    .await?;
    let indexed_keyword_only: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM documents WHERE index_status = 'keyword_only'")
            .fetch_one(&state.db)
            .await?;
    let indexed_failed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM documents WHERE index_status = 'failed'")
            .fetch_one(&state.db)
            .await?;
    let queued_jobs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM processing_jobs WHERE status IN ('queued', 'running')",
    )
    .fetch_one(&state.db)
    .await?;

    let ai_cfg = load_ai_config(&state.db, &state.config).await?;

    Ok(Json(VaultStatsResponse {
        total_documents,
        total_bytes,
        unique_blob_bytes,
        total_categories,
        total_tags,
        indexed_ready,
        indexed_pending,
        indexed_keyword_only,
        indexed_failed,
        queued_jobs,
        ai_configured: ai_cfg.is_configured(),
    }))
}

pub async fn reindex_all(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<serde_json::Value>> {
    let doc_ids: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM documents")
        .fetch_all(&state.db)
        .await?;

    let count = doc_ids.len();
    for id in doc_ids {
        sqlx::query("UPDATE documents SET index_status = 'pending', index_error = NULL WHERE id = $1")
            .bind(id)
            .execute(&state.db)
            .await?;
        sqlx::query(
            "INSERT INTO processing_jobs (document_id, job_type, status) VALUES ($1, 'index_document', 'queued')",
        )
        .bind(id)
        .execute(&state.db)
        .await?;
    }

    state.worker_notify.notify_waiters();
    Ok(Json(serde_json::json!({ "ok": true, "queued": count })))
}
