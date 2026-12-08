use std::sync::Arc;
use std::time::Duration;

use pgvector::Vector;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    ai::{describe_image_vision, embed_texts, generate_short_summary},
    extractor::{chunk_text, extract_text_from_file, prepare_image_for_vision},
    settings::load_ai_config,
    state::AppState,
    storage::generate_image_thumbnail,
};

pub fn spawn_background_worker(state: AppState) {
    let concurrency = state.config.worker_concurrency;
    let semaphore = Arc::new(Semaphore::new(concurrency));

    tokio::spawn(async move {
        // Recover any jobs stuck in 'running' from an abrupt crash/restart
        let _ = sqlx::query(
            "UPDATE processing_jobs SET status = 'queued', updated_at = NOW() WHERE status = 'running'",
        )
        .execute(&state.db)
        .await;

        tracing::info!("Background indexing worker started (concurrency = {concurrency})");

        loop {
            match claim_next_job(&state).await {
                Ok(Some((job_id, doc_id))) => {
                    let permit = semaphore.clone().acquire_owned().await.unwrap();
                    let st = state.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(err) = process_document_job(&st, job_id, doc_id).await {
                            tracing::error!("Job {job_id} for doc {doc_id} failed: {err}");
                            let _ = sqlx::query(
                                "UPDATE processing_jobs SET status = 'failed', last_error = $2, updated_at = NOW() WHERE id = $1",
                            )
                            .bind(job_id)
                            .bind(&err)
                            .execute(&st.db)
                            .await;
                            let _ = sqlx::query(
                                "UPDATE documents SET index_status = 'failed', index_error = $2, updated_at = NOW() WHERE id = $1",
                            )
                            .bind(doc_id)
                            .bind(&err)
                            .execute(&st.db)
                            .await;
                        }
                    });
                }
                Ok(None) => {
                    tokio::select! {
                        _ = state.worker_notify.notified() => {},
                        _ = tokio::time::sleep(Duration::from_secs(10)) => {},
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to poll processing_jobs: {e}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    });
}

async fn claim_next_job(state: &AppState) -> Result<Option<(Uuid, Uuid)>, sqlx::Error> {
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "UPDATE processing_jobs
         SET status = 'running', attempts = attempts + 1, updated_at = NOW()
         WHERE id = (
             SELECT id FROM processing_jobs
             WHERE status = 'queued'
             ORDER BY created_at ASC
             FOR UPDATE SKIP LOCKED
             LIMIT 1
         )
         RETURNING id, document_id",
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row)
}

#[derive(sqlx::FromRow)]
struct JobDocInfo {
    title: String,
    original_filename: String,
    extension: String,
    mime_type: String,
    file_kind: String,
    storage_path: String,
    thumbnail_path: Option<String>,
    description: String,
    ai_summary: String,
    category_name: Option<String>,
}

async fn process_document_job(
    state: &AppState,
    job_id: Uuid,
    doc_id: Uuid,
) -> Result<(), String> {
    let doc: Option<JobDocInfo> = sqlx::query_as(
        "SELECT d.title, d.original_filename, d.extension, d.mime_type, d.file_kind,
                b.storage_path, d.thumbnail_path, d.description, d.ai_summary, c.name AS category_name
         FROM documents d
         JOIN blobs b ON b.sha256 = d.blob_sha256
         LEFT JOIN categories c ON c.id = d.category_id
         WHERE d.id = $1",
    )
    .bind(doc_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| format!("读取文档失败: {e}"))?;

    let Some(doc) = doc else {
        let _ = sqlx::query("DELETE FROM processing_jobs WHERE id = $1")
            .bind(job_id)
            .execute(&state.db)
            .await;
        return Ok(());
    };

    let _ = sqlx::query("UPDATE documents SET index_status = 'processing', updated_at = NOW() WHERE id = $1")
        .bind(doc_id)
        .execute(&state.db)
        .await;

    let full_path = state.config.storage_dir.join(&doc.storage_path);
    let ai_cfg = load_ai_config(&state.db, &state.config)
        .await
        .unwrap_or_default();

    // 1. Generate WebP thumbnail for images if missing
    if doc.file_kind == "image" && doc.thumbnail_path.is_none() {
        if let Some(rel_thumb) = generate_image_thumbnail(
            &state.config,
            doc_id,
            full_path.clone(),
            doc.extension.clone(),
        )
        .await
        {
            let _ = sqlx::query("UPDATE documents SET thumbnail_path = $2 WHERE id = $1")
                .bind(doc_id)
                .bind(&rel_thumb)
                .execute(&state.db)
                .await;
        }
    }

    // 2. Extract body text or call Vision LLM for images
    let mut extracted_text = if doc.file_kind == "image" {
        if ai_cfg.is_configured() && ai_cfg.enable_vision && !ai_cfg.vision_model.trim().is_empty() {
            let path_clone = full_path.clone();
            let jpeg_opt = tokio::task::spawn_blocking(move || prepare_image_for_vision(&path_clone))
                .await
                .unwrap_or(None);
            if let Some(jpeg) = jpeg_opt {
                match describe_image_vision(&state.http, &ai_cfg, &jpeg).await {
                    Ok(desc) => desc,
                    Err(e) => {
                        tracing::warn!("Vision API failed for doc {doc_id}: {e}");
                        String::new()
                    }
                }
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        extract_text_from_file(&full_path, &doc.extension, &doc.mime_type, &doc.file_kind).await
    };

    // 3. Optional AI auto-summary when empty
    let mut ai_summary = doc.ai_summary.clone();
    if ai_summary.trim().is_empty()
        && ai_cfg.is_configured()
        && ai_cfg.enable_auto_summary
        && !extracted_text.trim().is_empty()
    {
        if let Ok(sum) =
            generate_short_summary(&state.http, &ai_cfg, &doc.original_filename, &extracted_text)
                .await
        {
            if !sum.is_empty() {
                ai_summary = sum;
            }
        }
    }

    // 4. Build unified searchable corpus (always includes metadata even for opaque binary files)
    let tag_names: Vec<String> = sqlx::query_scalar(
        "SELECT t.name FROM document_tags dt JOIN tags t ON t.id = dt.tag_id WHERE dt.document_id = $1",
    )
    .bind(doc_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut header_meta = format!(
        "文档标题：{}\n文件名：{}\n类型：{}\n分类：{}",
        doc.title,
        doc.original_filename,
        doc.file_kind,
        doc.category_name.as_deref().unwrap_or("未分类")
    );
    if !tag_names.is_empty() {
        header_meta.push_str(&format!("\n标签：{}", tag_names.join("、")));
    }
    if !doc.description.trim().is_empty() {
        header_meta.push_str(&format!("\n备注：{}", doc.description.trim()));
    }
    if !ai_summary.trim().is_empty() {
        header_meta.push_str(&format!("\n摘要：{}", ai_summary.trim()));
    }

    let full_corpus = if extracted_text.trim().is_empty() {
        header_meta.clone()
    } else {
        format!("{header_meta}\n\n{extracted_text}")
    };

    // Cap stored extracted_text size to keep Postgres lean on 2GB RAM
    if extracted_text.chars().count() > 60_000 {
        extracted_text = extracted_text.chars().take(60_000).collect();
    }

    // 5. Chunk & optionally Embed via OpenAI-compatible API
    let chunks = chunk_text(&full_corpus, 600, 100);
    let mut embeddings: Vec<Option<Vec<f32>>> = vec![None; chunks.len()];
    let mut final_status = "keyword_only";
    let mut index_error: Option<String> = None;

    if ai_cfg.is_configured() && !ai_cfg.embedding_model.trim().is_empty() && !chunks.is_empty() {
        let mut all_ok = true;
        let mut offset = 0;
        for batch in chunks.chunks(16) {
            let batch_vec: Vec<String> = batch.to_vec();
            match embed_texts(&state.http, &ai_cfg, &batch_vec).await {
                Ok(vecs) if vecs.len() == batch_vec.len() => {
                    for (i, v) in vecs.into_iter().enumerate() {
                        embeddings[offset + i] = Some(v);
                    }
                }
                Ok(_) => {
                    all_ok = false;
                    index_error = Some("Embedding API 返回数量不匹配".to_string());
                    break;
                }
                Err(e) => {
                    all_ok = false;
                    index_error = Some(e.to_string());
                    break;
                }
            }
            offset += batch_vec.len();
        }
        if all_ok {
            final_status = "ready";
        }
    }

    // 6. Persist chunks + document status atomically
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| format!("开启事务失败: {e}"))?;

    sqlx::query("DELETE FROM document_chunks WHERE document_id = $1")
        .bind(doc_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("清理旧分块失败: {e}"))?;

    for (idx, (content, emb_opt)) in chunks.into_iter().zip(embeddings.into_iter()).enumerate() {
        let dim = emb_opt.as_ref().map(|v| v.len() as i32);
        let pg_vec = emb_opt.map(Vector::from);
        let model_name = if pg_vec.is_some() {
            Some(ai_cfg.embedding_model.as_str())
        } else {
            None
        };

        sqlx::query(
            "INSERT INTO document_chunks (document_id, chunk_index, content, embedding, embedding_dim, embedding_model)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(doc_id)
        .bind(idx as i32)
        .bind(&content)
        .bind(pg_vec)
        .bind(dim)
        .bind(model_name)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入向量分块失败: {e}"))?;
    }

    sqlx::query(
        "UPDATE documents
         SET extracted_text = $2, ai_summary = $3, index_status = $4, index_error = $5, updated_at = NOW()
         WHERE id = $1",
    )
    .bind(doc_id)
    .bind(&extracted_text)
    .bind(&ai_summary)
    .bind(final_status)
    .bind(&index_error)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("更新文档索引状态失败: {e}"))?;

    sqlx::query("UPDATE processing_jobs SET status = 'done', last_error = NULL, updated_at = NOW() WHERE id = $1")
        .bind(job_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("更新任务状态失败: {e}"))?;

    tx.commit()
        .await
        .map_err(|e| format!("提交索引事务失败: {e}"))?;

    tracing::info!("Indexed doc {doc_id} -> status={final_status}");
    Ok(())
}
