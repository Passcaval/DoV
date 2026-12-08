use std::collections::{HashMap, HashSet};
use std::convert::Infallible;

use axum::{
    extract::{Path, Query, State},
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures_util::{Stream, StreamExt};
use pgvector::Vector;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::AuthSession,
    error::{AppError, AppResult},
    routes::documents::TagBrief,
    settings::{load_ai_config, AiConfig},
    state::AppState,
};

pub async fn embed_texts(
    http: &Client,
    cfg: &AiConfig,
    inputs: &[String],
) -> AppResult<Vec<Vec<f32>>> {
    if !cfg.is_configured() || cfg.embedding_model.trim().is_empty() {
        return Err(AppError::BadRequest("尚未配置 Embedding 模型或 API Key".to_string()));
    }
    if inputs.is_empty() {
        return Ok(Vec::new());
    }

    let url = format!("{}/embeddings", cfg.normalized_base_url());
    let resp = http
        .post(&url)
        .bearer_auth(&cfg.api_key)
        .json(&json!({
            "model": cfg.embedding_model,
            "input": inputs,
        }))
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("调用 Embedding API 失败: {e}")))?;

    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::Internal(format!(
            "Embedding API 返回错误 ({}): {}",
            status,
            body_text.chars().take(300).collect::<String>()
        )));
    }

    let parsed: Value = serde_json::from_str(&body_text)
        .map_err(|e| AppError::Internal(format!("解析 Embedding 响应失败: {e}")))?;
    let data = parsed
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| AppError::Internal("Embedding 响应缺少 data 数组".to_string()))?;

    let mut indexed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(data.len());
    for (i, item) in data.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(i);
        let emb: Vec<f32> = item
            .get("embedding")
            .and_then(|v| v.as_array())
            .ok_or_else(|| AppError::Internal("Embedding 项缺少向量数据".to_string()))?
            .iter()
            .map(|n| n.as_f64().unwrap_or(0.0) as f32)
            .collect();
        indexed.push((idx, emb));
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Ok(indexed.into_iter().map(|(_, v)| v).collect())
}

pub async fn describe_image_vision(
    http: &Client,
    cfg: &AiConfig,
    jpeg_bytes: &[u8],
) -> AppResult<String> {
    if !cfg.is_configured() || cfg.vision_model.trim().is_empty() {
        return Err(AppError::BadRequest("尚未配置视觉模型".to_string()));
    }

    let b64 = BASE64.encode(jpeg_bytes);
    let data_url = format!("data:image/jpeg;base64,{b64}");
    let url = format!("{}/chat/completions", cfg.normalized_base_url());

    let resp = http
        .post(&url)
        .bearer_auth(&cfg.api_key)
        .json(&json!({
            "model": cfg.vision_model,
            "temperature": 0.2,
            "max_tokens": 600,
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "text",
                            "text": "请详细描述这张图片的内容用于文档仓库检索：1）简明概括图片主题与场景；2）完整提取图中所有可见的中文和英文文字（OCR，含标题、数字、日期、金额、编号等）；3）列出3到6个核心关键词。请直接输出纯文本。"
                        },
                        {
                            "type": "image_url",
                            "image_url": { "url": data_url }
                        }
                    ]
                }
            ]
        }))
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("调用视觉模型失败: {e}")))?;

    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::Internal(format!(
            "视觉模型返回错误 ({}): {}",
            status,
            body_text.chars().take(300).collect::<String>()
        )));
    }

    let parsed: Value = serde_json::from_str(&body_text)
        .map_err(|e| AppError::Internal(format!("解析视觉模型响应失败: {e}")))?;
    let content = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    Ok(content)
}

pub async fn generate_short_summary(
    http: &Client,
    cfg: &AiConfig,
    filename: &str,
    content_excerpt: &str,
) -> AppResult<String> {
    if !cfg.is_configured() || cfg.chat_model.trim().is_empty() {
        return Ok(String::new());
    }
    let snippet: String = content_excerpt.chars().take(3500).collect();
    if snippet.trim().is_empty() {
        return Ok(String::new());
    }

    let url = format!("{}/chat/completions", cfg.normalized_base_url());
    let resp = http
        .post(&url)
        .bearer_auth(&cfg.api_key)
        .json(&json!({
            "model": cfg.chat_model,
            "temperature": 0.2,
            "max_tokens": 180,
            "messages": [
                {
                    "role": "system",
                    "content": "你是文档档案管理员。请用简明中文为给定文档生成 1 到 2 句话的核心摘要（不超过 100 字），直接输出摘要本身，不要加前缀。"
                },
                {
                    "role": "user",
                    "content": format!("文件名：{filename}\n\n内容节选：\n{snippet}")
                }
            ]
        }))
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("调用摘要模型失败: {e}")))?;

    if !resp.status().is_success() {
        return Ok(String::new());
    }
    let parsed: Value = resp.json().await.unwrap_or(Value::Null);
    Ok(parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string())
}

#[derive(Deserialize)]
pub struct TestAiRequest {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub chat_model: Option<String>,
    pub embedding_model: Option<String>,
}

#[derive(Serialize)]
pub struct TestAiResponse {
    pub chat_ok: bool,
    pub chat_message: String,
    pub embedding_ok: bool,
    pub embedding_dim: Option<usize>,
    pub embedding_message: String,
}

pub async fn test_ai_settings(
    State(state): State<AppState>,
    _auth: AuthSession,
    Json(req): Json<TestAiRequest>,
) -> AppResult<Json<TestAiResponse>> {
    let mut cfg = load_ai_config(&state.db, &state.config).await?;
    if let Some(u) = req.base_url.filter(|s| !s.trim().is_empty()) {
        cfg.base_url = u.trim().to_string();
    }
    if let Some(k) = req.api_key.filter(|s| !s.trim().is_empty()) {
        cfg.api_key = k.trim().to_string();
    }
    if let Some(m) = req.chat_model.filter(|s| !s.trim().is_empty()) {
        cfg.chat_model = m.trim().to_string();
    }
    if let Some(m) = req.embedding_model {
        cfg.embedding_model = m.trim().to_string();
    }

    if !cfg.is_configured() {
        return Err(AppError::BadRequest("请先填写 API Base URL 和 API Key".to_string()));
    }

    // Test Embedding (optional — providers like DeepSeek Official API only offer Chat)
    let (embedding_ok, embedding_dim, embedding_message) = if cfg.embedding_model.trim().is_empty()
    {
        (
            true,
            None,
            "未配置向量模型（已跳过，AI 问答将自动使用关键词与 AI 提词召回）".to_string(),
        )
    } else {
        match embed_texts(&state.http, &cfg, &["DocVault 连通性测试".to_string()]).await {
            Ok(vecs) if !vecs.is_empty() => {
                let dim = vecs[0].len();
                (true, Some(dim), format!("成功，向量维度 {dim}"))
            }
            Ok(_) => (false, None, "返回空向量".to_string()),
            Err(e) => (false, None, e.to_string()),
        }
    };

    // Test Chat
    let chat_url = format!("{}/chat/completions", cfg.normalized_base_url());
    let chat_res = state
        .http
        .post(&chat_url)
        .bearer_auth(&cfg.api_key)
        .json(&json!({
            "model": cfg.chat_model,
            "max_tokens": 16,
            "messages": [{"role": "user", "content": "回复 OK"}]
        }))
        .send()
        .await;

    let (chat_ok, chat_message) = match chat_res {
        Ok(r) if r.status().is_success() => (true, "对话模型连通正常".to_string()),
        Ok(r) => {
            let status = r.status();
            let txt = r.text().await.unwrap_or_default();
            (
                false,
                format!("HTTP {status}: {}", txt.chars().take(180).collect::<String>()),
            )
        }
        Err(e) => (false, format!("请求失败: {e}")),
    };

    Ok(Json(TestAiResponse {
        chat_ok,
        chat_message,
        embedding_ok,
        embedding_dim,
        embedding_message,
    }))
}

async fn extract_query_keywords(http: &Client, cfg: &AiConfig, question: &str) -> Vec<String> {
    if !cfg.is_configured() || cfg.chat_model.trim().is_empty() {
        return Vec::new();
    }
    let url = format!("{}/chat/completions", cfg.normalized_base_url());
    let resp = match http
        .post(&url)
        .bearer_auth(&cfg.api_key)
        .json(&json!({
            "model": cfg.chat_model,
            "temperature": 0.0,
            "max_tokens": 60,
            "messages": [
                {
                    "role": "system",
                    "content": "从用户提问中提取 1 到 5 个最核心的文档检索关键词（专有名词、文件名、主题词、数字编号），用英文逗号分隔，不要输出任何解释或标点。"
                },
                {
                    "role": "user",
                    "content": question
                }
            ]
        }))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };

    let parsed: Value = resp.json().await.unwrap_or(Value::Null);
    let raw = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    raw.split([',', '，', '\n', '、'])
        .map(|s| s.trim().trim_matches('"').trim_matches('\''))
        .filter(|s| s.chars().count() >= 2 && s.chars().count() <= 40)
        .map(|s| s.to_string())
        .take(5)
        .collect()
}

pub fn escape_like_pattern(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '%' => out.push_str("\\%"),
            '_' => out.push_str("\\_"),
            _ => out.push(ch),
        }
    }
    format!("%{out}%")
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub mode: Option<String>, // hybrid | keyword | semantic
    pub category_id: Option<Uuid>,
    pub uncategorized: Option<bool>,
    pub tag_id: Option<Uuid>,
    pub file_kind: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
pub struct SearchHit {
    pub id: Uuid,
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub title: String,
    pub original_filename: String,
    pub extension: String,
    pub mime_type: String,
    pub file_kind: String,
    pub file_size: i64,
    pub has_thumbnail: bool,
    pub ai_summary: String,
    pub index_status: String,
    pub snippet: String,
    pub score: f64,
    pub match_type: String, // hybrid | keyword | semantic
    pub tags: Vec<TagBrief>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Serialize)]
pub struct SearchResponse {
    pub query: String,
    pub effective_mode: String,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub hits: Vec<SearchHit>,
}

pub async fn hybrid_search(
    State(state): State<AppState>,
    _auth: AuthSession,
    Query(params): Query<SearchQuery>,
) -> AppResult<Json<SearchResponse>> {
    let page = params.page.unwrap_or(1).max(1);
    let page_size = params
        .page_size
        .or(params.limit)
        .unwrap_or(50)
        .clamp(1, 200);
    let uncategorized = params.uncategorized.unwrap_or(false);

    let query = params.q.trim().to_string();
    if query.is_empty() {
        return Ok(Json(SearchResponse {
            query,
            effective_mode: "keyword".to_string(),
            total: 0,
            page,
            page_size,
            hits: Vec::new(),
        }));
    }

    let requested_mode = params.mode.as_deref().unwrap_or("hybrid");

    // Expand category subtree if provided
    let category_ids: Option<Vec<Uuid>> = if let Some(cid) = params.category_id {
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

    let file_kind_filter = params
        .file_kind
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "all");

    let mut kw_ranks: HashMap<Uuid, (usize, String)> = HashMap::new();
    let mut vec_ranks: HashMap<Uuid, (usize, String, f64)> = HashMap::new();

    // 1. Keyword Search (pg_trgm + escaped ILIKE on metadata & chunks)
    if requested_mode == "hybrid" || requested_mode == "keyword" {
        let like_pattern = escape_like_pattern(&query);
        let kw_rows: Vec<(Uuid, Option<String>, f32)> = sqlx::query_as(
            "WITH doc_matches AS (
                SELECT d.id,
                       GREATEST(
                           similarity(d.title, $1),
                           similarity(d.original_filename, $1),
                           similarity(d.description, $1),
                           similarity(d.ai_summary, $1),
                           CASE WHEN d.title ILIKE $2 ESCAPE '\\' OR d.original_filename ILIKE $2 ESCAPE '\\' THEN 0.95 ELSE 0.0 END,
                           CASE WHEN d.description ILIKE $2 ESCAPE '\\' OR d.ai_summary ILIKE $2 ESCAPE '\\' THEN 0.75 ELSE 0.0 END
                       )::real AS kw_score,
                       NULLIF(d.ai_summary, '') AS best_snippet
                FROM documents d
                WHERE ($6::bool = FALSE OR d.category_id IS NULL)
                  AND ($3::uuid[] IS NULL OR d.category_id = ANY($3))
                  AND ($4::uuid IS NULL OR EXISTS (
                       SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $4
                  ))
                  AND ($5::text IS NULL OR d.file_kind = $5)
                  AND (
                      d.title ILIKE $2 ESCAPE '\\' OR d.original_filename ILIKE $2 ESCAPE '\\'
                      OR d.description ILIKE $2 ESCAPE '\\' OR d.ai_summary ILIKE $2 ESCAPE '\\'
                      OR d.title % $1 OR d.original_filename % $1
                  )
            ),
            chunk_matches AS (
                SELECT DISTINCT ON (dc.document_id)
                       dc.document_id AS id,
                       GREATEST(
                           similarity(dc.content, $1),
                           CASE WHEN dc.content ILIKE $2 ESCAPE '\\' THEN 0.85 ELSE 0.0 END
                       )::real AS kw_score,
                       LEFT(dc.content, 240) AS best_snippet
                FROM document_chunks dc
                JOIN documents d ON d.id = dc.document_id
                WHERE ($6::bool = FALSE OR d.category_id IS NULL)
                  AND ($3::uuid[] IS NULL OR d.category_id = ANY($3))
                  AND ($4::uuid IS NULL OR EXISTS (
                       SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $4
                  ))
                  AND ($5::text IS NULL OR d.file_kind = $5)
                  AND (dc.content ILIKE $2 ESCAPE '\\' OR dc.content % $1)
                ORDER BY dc.document_id, kw_score DESC
            ),
            combined AS (
                SELECT COALESCE(dm.id, cm.id) AS id,
                       COALESCE(cm.best_snippet, dm.best_snippet) AS snippet,
                       GREATEST(COALESCE(dm.kw_score, 0.0), COALESCE(cm.kw_score, 0.0))::real AS score
                FROM doc_matches dm
                FULL OUTER JOIN chunk_matches cm ON dm.id = cm.id
            )
            SELECT id, snippet, score
            FROM combined
            WHERE score > 0.05
            ORDER BY score DESC
            LIMIT 2000",
        )
        .bind(&query)
        .bind(&like_pattern)
        .bind(&category_ids)
        .bind(params.tag_id)
        .bind(file_kind_filter)
        .bind(uncategorized)
        .fetch_all(&state.db)
        .await?;

        for (idx, (doc_id, snippet, _score)) in kw_rows.into_iter().enumerate() {
            kw_ranks.insert(doc_id, (idx + 1, snippet.unwrap_or_default()));
        }
    }

    // 2. Semantic Vector Search (pgvector cosine similarity)
    let mut used_semantic = false;
    if requested_mode == "hybrid" || requested_mode == "semantic" {
        let ai_cfg = load_ai_config(&state.db, &state.config).await?;
        if ai_cfg.is_configured() && !ai_cfg.embedding_model.trim().is_empty() {
            if let Ok(mut vecs) = embed_texts(&state.http, &ai_cfg, &[query.clone()]).await {
                if let Some(q_vec) = vecs.pop() {
                    let dim = q_vec.len() as i32;
                    let pg_vec = Vector::from(q_vec);
                    let vec_rows: Vec<(Uuid, String, f64)> = sqlx::query_as(
                        "SELECT document_id, snippet, sim FROM (
                            SELECT DISTINCT ON (dc.document_id)
                                   dc.document_id,
                                   LEFT(dc.content, 240) AS snippet,
                                   (1.0 - (dc.embedding <=> $1))::double precision AS sim
                            FROM document_chunks dc
                            JOIN documents d ON d.id = dc.document_id
                            WHERE dc.embedding IS NOT NULL
                              AND dc.embedding_dim = $2
                              AND ($6::bool = FALSE OR d.category_id IS NULL)
                              AND ($3::uuid[] IS NULL OR d.category_id = ANY($3))
                              AND ($4::uuid IS NULL OR EXISTS (
                                   SELECT 1 FROM document_tags dt WHERE dt.document_id = d.id AND dt.tag_id = $4
                              ))
                              AND ($5::text IS NULL OR d.file_kind = $5)
                            ORDER BY dc.document_id, dc.embedding <=> $1 ASC
                        ) ranked
                        WHERE sim > 0.25
                        ORDER BY sim DESC
                        LIMIT 500",
                    )
                    .bind(pg_vec)
                    .bind(dim)
                    .bind(&category_ids)
                    .bind(params.tag_id)
                    .bind(file_kind_filter)
                    .bind(uncategorized)
                    .fetch_all(&state.db)
                    .await?;

                    used_semantic = true;
                    for (idx, (doc_id, snippet, sim)) in vec_rows.into_iter().enumerate() {
                        vec_ranks.insert(doc_id, (idx + 1, snippet, sim));
                    }
                }
            }
        }
    }

    // 3. Reciprocal Rank Fusion (RRF)
    let mut all_ids: HashSet<Uuid> = HashSet::new();
    all_ids.extend(kw_ranks.keys().copied());
    all_ids.extend(vec_ranks.keys().copied());

    let mut scored: Vec<(Uuid, f64, String, String)> = all_ids
        .into_iter()
        .map(|id| {
            let kw = kw_ranks.get(&id);
            let vc = vec_ranks.get(&id);
            let mut rrf = 0.0;
            if let Some((r, _)) = kw {
                rrf += 1.0 / (60.0 + *r as f64);
            }
            if let Some((r, _, _)) = vc {
                rrf += 1.0 / (60.0 + *r as f64);
            }
            let match_type = match (kw.is_some(), vc.is_some()) {
                (true, true) => "hybrid",
                (true, false) => "keyword",
                (false, true) => "semantic",
                _ => "keyword",
            }
            .to_string();
            let snippet = vc
                .map(|(_, s, _)| s.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| kw.map(|(_, s)| s.clone()))
                .unwrap_or_default();
            (id, rrf, snippet, match_type)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let total = scored.len();
    let offset = (page - 1).saturating_mul(page_size);
    let page_slice: Vec<(Uuid, f64, String, String)> = if offset >= total {
        Vec::new()
    } else {
        scored
            .into_iter()
            .skip(offset)
            .take(page_size)
            .collect()
    };

    let ordered_ids: Vec<Uuid> = page_slice.iter().map(|(id, _, _, _)| *id).collect();
    if ordered_ids.is_empty() {
        let effective_mode = if used_semantic {
            requested_mode.to_string()
        } else {
            "keyword".to_string()
        };
        return Ok(Json(SearchResponse {
            query,
            effective_mode,
            total,
            page,
            page_size,
            hits: Vec::new(),
        }));
    }

    #[derive(sqlx::FromRow)]
    struct HitDocRow {
        id: Uuid,
        category_id: Option<Uuid>,
        category_name: Option<String>,
        title: String,
        original_filename: String,
        extension: String,
        mime_type: String,
        file_kind: String,
        file_size: i64,
        thumbnail_path: Option<String>,
        ai_summary: String,
        index_status: String,
        created_at: chrono::DateTime<chrono::Utc>,
    }

    let doc_rows: Vec<HitDocRow> = sqlx::query_as(
        "SELECT d.id, d.category_id, c.name AS category_name, d.title, d.original_filename,
                d.extension, d.mime_type, d.file_kind, d.file_size, d.thumbnail_path,
                d.ai_summary, d.index_status, d.created_at
         FROM documents d
         LEFT JOIN categories c ON c.id = d.category_id
         WHERE d.id = ANY($1)",
    )
    .bind(&ordered_ids)
    .fetch_all(&state.db)
    .await?;

    let mut doc_map: HashMap<Uuid, HitDocRow> = doc_rows.into_iter().map(|r| (r.id, r)).collect();

    let tag_rows: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT dt.document_id, t.id, t.name, t.color
         FROM document_tags dt
         JOIN tags t ON t.id = dt.tag_id
         WHERE dt.document_id = ANY($1)",
    )
    .bind(&ordered_ids)
    .fetch_all(&state.db)
    .await?;

    let mut tag_map: HashMap<Uuid, Vec<TagBrief>> = HashMap::new();
    for (doc_id, id, name, color) in tag_rows {
        tag_map
            .entry(doc_id)
            .or_default()
            .push(TagBrief { id, name, color });
    }

    let mut hits = Vec::with_capacity(page_slice.len());
    for (id, score, snippet, match_type) in page_slice {
        if let Some(d) = doc_map.remove(&id) {
            hits.push(SearchHit {
                id: d.id,
                category_id: d.category_id,
                category_name: d.category_name,
                title: d.title,
                original_filename: d.original_filename,
                extension: d.extension,
                mime_type: d.mime_type,
                file_kind: d.file_kind,
                file_size: d.file_size,
                has_thumbnail: d.thumbnail_path.is_some(),
                ai_summary: d.ai_summary,
                index_status: d.index_status,
                snippet,
                score,
                match_type,
                tags: tag_map.remove(&id).unwrap_or_default(),
                created_at: d.created_at,
            });
        }
    }

    let effective_mode = if used_semantic {
        requested_mode.to_string()
    } else {
        "keyword".to_string()
    };

    Ok(Json(SearchResponse {
        query,
        effective_mode,
        total,
        page,
        page_size,
        hits,
    }))
}

#[derive(Deserialize)]
pub struct AiChatRequest {
    pub question: String,
    pub category_id: Option<Uuid>,
    pub document_id: Option<Uuid>,
    #[serde(default)]
    pub history: Vec<ChatTurn>,
}

#[derive(Deserialize, Serialize)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
struct RagSource {
    index: usize,
    document_id: Uuid,
    title: String,
    file_kind: String,
    category_name: Option<String>,
    snippet: String,
}

pub async fn ai_chat_stream(
    State(state): State<AppState>,
    _auth: AuthSession,
    Json(req): Json<AiChatRequest>,
) -> AppResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let question = req.question.trim().to_string();
    if question.is_empty() {
        return Err(AppError::BadRequest("请输入检索或提问内容".to_string()));
    }

    let ai_cfg = load_ai_config(&state.db, &state.config).await?;
    if !ai_cfg.is_configured() || ai_cfg.chat_model.trim().is_empty() {
        return Err(AppError::BadRequest(
            "尚未配置 AI API Key 或对话模型，请先在「系统设置」中完成配置".to_string(),
        ));
    }

    let category_ids: Option<Vec<Uuid>> = if let Some(cid) = req.category_id {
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

    // Retrieve top-K context chunks (prefer vector similarity; fallback to keyword trgm)
    let mut retrieved: Vec<(Uuid, String, String, Option<String>, String)> = Vec::new();
    if !ai_cfg.embedding_model.trim().is_empty() {
        if let Ok(mut vecs) = embed_texts(&state.http, &ai_cfg, &[question.clone()]).await {
            if let Some(q_vec) = vecs.pop() {
                let dim = q_vec.len() as i32;
                let pg_vec = Vector::from(q_vec);
                retrieved = sqlx::query_as(
                    "SELECT d.id, d.title, d.file_kind, c.name, dc.content
                     FROM document_chunks dc
                     JOIN documents d ON d.id = dc.document_id
                     LEFT JOIN categories c ON c.id = d.category_id
                     WHERE dc.embedding IS NOT NULL
                       AND dc.embedding_dim = $2
                       AND ($3::uuid IS NULL OR d.id = $3)
                       AND ($4::uuid[] IS NULL OR d.category_id = ANY($4))
                     ORDER BY dc.embedding <=> $1 ASC
                     LIMIT 8",
                )
                .bind(pg_vec)
                .bind(dim)
                .bind(req.document_id)
                .bind(&category_ids)
                .fetch_all(&state.db)
                .await?;
            }
        }
    }

    if retrieved.is_empty() {
        // Extract concise search keywords via chat model (especially helpful for Chat-only APIs like DeepSeek)
        let mut keywords = extract_query_keywords(&state.http, &ai_cfg, &question).await;
        if keywords.is_empty() {
            keywords.push(question.clone());
        }
        let like_patterns: Vec<String> = keywords.iter().map(|k| escape_like_pattern(k)).collect();

        retrieved = sqlx::query_as(
            "SELECT DISTINCT ON (dc.document_id, dc.chunk_index)
                    d.id, d.title, d.file_kind, c.name, dc.content
             FROM document_chunks dc
             JOIN documents d ON d.id = dc.document_id
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE ($3::uuid IS NULL OR d.id = $3)
               AND ($4::uuid[] IS NULL OR d.category_id = ANY($4))
               AND (
                   EXISTS (
                       SELECT 1 FROM unnest($2::text[]) AS pat
                       WHERE dc.content ILIKE pat ESCAPE '\\' OR d.title ILIKE pat ESCAPE '\\'
                   )
                   OR word_similarity($1, dc.content) > 0.15
               )
             ORDER BY dc.document_id, dc.chunk_index, word_similarity($1, dc.content) DESC
             LIMIT 8",
        )
        .bind(&question)
        .bind(&like_patterns)
        .bind(req.document_id)
        .bind(&category_ids)
        .fetch_all(&state.db)
        .await?;
    }

    // Final fallback for broad overview questions (e.g. "总结当前仓库里的文档")
    if retrieved.is_empty() {
        retrieved = sqlx::query_as(
            "SELECT d.id, d.title, d.file_kind, c.name, dc.content
             FROM document_chunks dc
             JOIN documents d ON d.id = dc.document_id
             LEFT JOIN categories c ON c.id = d.category_id
             WHERE dc.chunk_index = 0
               AND ($1::uuid IS NULL OR d.id = $1)
               AND ($2::uuid[] IS NULL OR d.category_id = ANY($2))
             ORDER BY d.updated_at DESC
             LIMIT 8",
        )
        .bind(req.document_id)
        .bind(&category_ids)
        .fetch_all(&state.db)
        .await?;
    }

    let sources: Vec<RagSource> = retrieved
        .iter()
        .enumerate()
        .map(|(i, (doc_id, title, kind, cat, content))| RagSource {
            index: i + 1,
            document_id: *doc_id,
            title: title.clone(),
            file_kind: kind.clone(),
            category_name: cat.clone(),
            snippet: content.chars().take(200).collect(),
        })
        .collect();

    let mut context_block = String::new();
    for (i, (_, title, _, cat, content)) in retrieved.iter().enumerate() {
        let cat_label = cat.as_deref().unwrap_or("未分类");
        context_block.push_str(&format!(
            "[{}] 文档《{}》（分类：{}）\n{}\n\n",
            i + 1,
            title,
            cat_label,
            content
        ));
    }

    let system_prompt = if context_block.is_empty() {
        "你是 DocVault 文档仓库的智能检索助手。当前知识库中未检索到与问题直接匹配的片段，请如实告知用户未找到相关文档，并建议上传文档或调整关键词。".to_string()
    } else {
        format!(
            "你是 DocVault 文档仓库的智能检索助手。请严格依据以下检索到的文档片段回答用户问题，并在引用信息处用 [1]、[2] 等编号标注来源。若文档内容不足以回答，请明确说明。\n\n=== 检索到的文档片段 ===\n{context_block}"
        )
    };

    let mut messages = vec![json!({ "role": "system", "content": system_prompt })];
    for turn in req.history.into_iter().rev().take(6).rev() {
        if matches!(turn.role.as_str(), "user" | "assistant") {
            messages.push(json!({ "role": turn.role, "content": turn.content }));
        }
    }
    messages.push(json!({ "role": "user", "content": question }));

    let http = state.http.clone();
    let url = format!("{}/chat/completions", ai_cfg.normalized_base_url());
    let api_key = ai_cfg.api_key.clone();
    let model = ai_cfg.chat_model.clone();

    let stream = async_stream::stream! {
        let sources_json = serde_json::to_string(&sources).unwrap_or_else(|_| "[]".to_string());
        yield Ok(Event::default().event("sources").data(sources_json));

        let resp_res = http
            .post(&url)
            .bearer_auth(&api_key)
            .json(&json!({
                "model": model,
                "stream": true,
                "temperature": 0.3,
                "messages": messages,
            }))
            .send()
            .await;

        let resp = match resp_res {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                let code = r.status();
                let txt = r.text().await.unwrap_or_default();
                let msg = format!("模型服务错误 ({code}): {}", txt.chars().take(240).collect::<String>());
                yield Ok(Event::default().event("error").data(msg));
                yield Ok(Event::default().event("done").data("ok"));
                return;
            }
            Err(e) => {
                yield Ok(Event::default().event("error").data(format!("连接模型服务失败: {e}")));
                yield Ok(Event::default().event("done").data("ok"));
                return;
            }
        };

        let mut byte_stream = resp.bytes_stream();
        let mut buffer = String::new();

        while let Some(chunk_res) = byte_stream.next().await {
            let Ok(chunk) = chunk_res else {
                break;
            };
            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(nl_idx) = buffer.find('\n') {
                let line = buffer[..nl_idx].trim().to_string();
                buffer.drain(..=nl_idx);

                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let payload = data.trim();
                if payload.is_empty() || payload == "[DONE]" {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(payload) {
                    if let Some(delta) = v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()) {
                        if !delta.is_empty() {
                            let encoded = serde_json::to_string(&json!({ "text": delta })).unwrap_or_default();
                            yield Ok(Event::default().event("delta").data(encoded));
                        }
                    }
                }
            }
        }

        yield Ok(Event::default().event("done").data("ok"));
    };

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

#[derive(Serialize)]
pub struct AiSuggestResponse {
    pub summary: String,
    pub suggested_category: Option<String>,
    pub suggested_tags: Vec<String>,
}

pub async fn ai_suggest_document(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AiSuggestResponse>> {
    let ai_cfg = load_ai_config(&state.db, &state.config).await?;
    if !ai_cfg.is_configured() || ai_cfg.chat_model.trim().is_empty() {
        return Err(AppError::BadRequest("尚未配置 AI 对话模型，请先前往系统设置".to_string()));
    }

    let doc: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT title, original_filename, description, extracted_text FROM documents WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some((title, filename, description, extracted)) = doc else {
        return Err(AppError::NotFound("文档不存在".to_string()));
    };

    let categories: Vec<String> = sqlx::query_scalar("SELECT name FROM categories ORDER BY name ASC")
        .fetch_all(&state.db)
        .await?;
    let tags: Vec<String> = sqlx::query_scalar("SELECT name FROM tags ORDER BY name ASC")
        .fetch_all(&state.db)
        .await?;

    let excerpt: String = extracted.chars().take(3500).collect();
    let prompt = format!(
        "请分析以下文档并严格返回 JSON（不要包含 markdown 代码块标记）：\n\
        {{\"summary\":\"一句话中文摘要(<=100字)\",\"suggested_category\":\"从已有分类中选择最匹配的一个，如都不匹配则给一个简洁分类名\",\"suggested_tags\":[\"标签1\",\"标签2\",\"标签3\"]}}\n\n\
        已有分类：{:?}\n\
        已有标签：{:?}\n\
        标题：{}\n文件名：{}\n备注：{}\n正文节选：\n{}",
        categories, tags, title, filename, description, excerpt
    );

    let url = format!("{}/chat/completions", ai_cfg.normalized_base_url());
    let resp = state
        .http
        .post(&url)
        .bearer_auth(&ai_cfg.api_key)
        .json(&json!({
            "model": ai_cfg.chat_model,
            "temperature": 0.2,
            "max_tokens": 300,
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("调用 AI 失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(AppError::Internal(format!("AI 返回状态 {}", resp.status())));
    }
    let parsed: Value = resp.json().await.map_err(|e| AppError::Internal(e.to_string()))?;
    let raw = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("{}")
        .trim();

    let clean_json = raw
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let obj: Value = serde_json::from_str(clean_json).unwrap_or_else(|_| json!({ "summary": raw }));
    let summary = obj
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let suggested_category = obj
        .get("suggested_category")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let suggested_tags: Vec<String> = obj
        .get("suggested_tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().trim_start_matches('#').to_string())
                .filter(|s| !s.is_empty())
                .take(5)
                .collect()
        })
        .unwrap_or_default();

    Ok(Json(AiSuggestResponse {
        summary,
        suggested_category,
        suggested_tags,
    }))
}

#[cfg(test)]
mod tests {
    use super::escape_like_pattern;

    #[test]
    fn escapes_like_wildcards_and_backslash() {
        assert_eq!(escape_like_pattern("%"), "%\\%%");
        assert_eq!(escape_like_pattern("_"), "%\\_%");
        assert_eq!(escape_like_pattern(r"a\b%c_d"), r"%a\\b\%c\_d%");
        assert_eq!(escape_like_pattern("北岸蓝鲸"), "%北岸蓝鲸%");
    }
}
