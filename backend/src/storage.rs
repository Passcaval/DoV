use std::path::{Path, PathBuf};

use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::fs::{self, File};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::{
    config::Config,
    error::{AppError, AppResult},
};

pub struct SavedBlob {
    pub sha256: String,
    #[allow(dead_code)]
    pub storage_path: String,
    pub file_size: i64,
    pub header_sample: Vec<u8>,
}

struct TempFileGuard {
    path: PathBuf,
    disarmed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub async fn ensure_storage_dirs(config: &Config) -> AppResult<()> {
    fs::create_dir_all(config.blobs_dir()).await?;
    fs::create_dir_all(config.thumbs_dir()).await?;
    fs::create_dir_all(config.tmp_dir()).await?;

    // Sweep orphaned upload temp files from previous abrupt restarts/aborts
    if let Ok(mut entries) = fs::read_dir(config.tmp_dir()).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("tmp") {
                let _ = fs::remove_file(path).await;
            }
        }
    }
    Ok(())
}

pub async fn save_stream_to_blob(
    config: &Config,
    db: &PgPool,
    mut field: axum::extract::multipart::Field<'_>,
) -> AppResult<SavedBlob> {
    let tmp_name = format!("upload-{}.tmp", Uuid::new_v4());
    let tmp_path = config.tmp_dir().join(&tmp_name);
    // Declare guard BEFORE file handle so on drop/cancellation the file handle closes first (critical on Windows)
    let mut tmp_guard = TempFileGuard::new(tmp_path.clone());
    let mut tmp_file = File::create(&tmp_path).await?;

    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    let mut header_sample = Vec::with_capacity(8192);

    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传文件流失败: {e}")))?
    {
        total_bytes += chunk.len() as u64;
        if total_bytes > config.max_upload_bytes {
            drop(tmp_file);
            return Err(AppError::BadRequest(format!(
                "文件超过大小限制 ({} MB)",
                config.max_upload_bytes / (1024 * 1024)
            )));
        }
        if header_sample.len() < 8192 {
            let take = (8192 - header_sample.len()).min(chunk.len());
            header_sample.extend_from_slice(&chunk[..take]);
        }
        hasher.update(&chunk);
        tmp_file.write_all(&chunk).await?;
    }
    tmp_file.flush().await?;
    drop(tmp_file);

    let sha256 = hex::encode(hasher.finalize());
    let rel_path = format!("blobs/{}/{}/{}", &sha256[0..2], &sha256[2..4], sha256);
    let final_path = config.storage_dir.join(&rel_path);

    if let Some(parent) = final_path.parent() {
        fs::create_dir_all(parent).await?;
    }

    if final_path.exists() {
        let _ = fs::remove_file(&tmp_path).await;
    } else if fs::rename(&tmp_path, &final_path).await.is_err() {
        fs::copy(&tmp_path, &final_path).await?;
        let _ = fs::remove_file(&tmp_path).await;
    }
    tmp_guard.disarm();

    sqlx::query(
        "INSERT INTO blobs (sha256, storage_path, file_size, ref_count)
         VALUES ($1, $2, $3, 1)
         ON CONFLICT (sha256) DO UPDATE SET ref_count = blobs.ref_count + 1",
    )
    .bind(&sha256)
    .bind(&rel_path)
    .bind(total_bytes as i64)
    .execute(db)
    .await?;

    Ok(SavedBlob {
        sha256,
        storage_path: rel_path,
        file_size: total_bytes as i64,
        header_sample,
    })
}

pub async fn release_blob(config: &Config, db: &PgPool, sha256: &str) -> AppResult<()> {
    let row: Option<(String, i32)> = sqlx::query_as(
        "UPDATE blobs SET ref_count = GREATEST(ref_count - 1, 0)
         WHERE sha256 = $1
         RETURNING storage_path, ref_count",
    )
    .bind(sha256)
    .fetch_optional(db)
    .await?;

    if let Some((storage_path, ref_count)) = row {
        if ref_count <= 0 {
            let _ = sqlx::query("DELETE FROM blobs WHERE sha256 = $1 AND ref_count <= 0")
                .bind(sha256)
                .execute(db)
                .await;
            let full = config.storage_dir.join(&storage_path);
            let _ = fs::remove_file(full).await;
        }
    }
    Ok(())
}

pub fn detect_mime_and_kind(filename: &str, header_sample: &[u8]) -> (String, String, String) {
    let extension = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    let magic_mime = infer::get(header_sample).map(|t| t.mime_type().to_string());
    let ext_mime = mime_guess::from_path(filename)
        .first_raw()
        .map(|s| s.to_string());

    // Office OOXML formats share ZIP magic bytes; prefer extension MIME for them
    let mime_type = match extension.as_str() {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string(),
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string(),
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation".to_string(),
        "md" | "markdown" => "text/markdown".to_string(),
        "svg" => "image/svg+xml".to_string(),
        "csv" => "text/csv".to_string(),
        "json" => "application/json".to_string(),
        "yaml" | "yml" => "text/yaml".to_string(),
        _ => magic_mime
            .or(ext_mime)
            .unwrap_or_else(|| {
                if is_likely_utf8_text(header_sample) {
                    "text/plain".to_string()
                } else {
                    "application/octet-stream".to_string()
                }
            }),
    };

    let file_kind = classify_file_kind(&extension, &mime_type);
    (extension, mime_type, file_kind)
}

pub fn is_likely_utf8_text(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return true;
    }
    if sample.contains(&0) {
        return false;
    }
    std::str::from_utf8(sample).is_ok()
}

pub fn classify_file_kind(ext: &str, mime: &str) -> String {
    if mime.starts_with("image/") || matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "tif" | "svg" | "ico" | "avif" | "heic") {
        return "image".to_string();
    }
    if mime.starts_with("video/") || matches!(ext, "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v") {
        return "video".to_string();
    }
    if mime.starts_with("audio/") || matches!(ext, "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac") {
        return "audio".to_string();
    }
    if matches!(ext, "pdf" | "doc" | "docx" | "odt" | "rtf" | "epub") || mime == "application/pdf" {
        return "document".to_string();
    }
    if matches!(ext, "xls" | "xlsx" | "ods" | "csv" | "tsv") {
        return "spreadsheet".to_string();
    }
    if matches!(ext, "ppt" | "pptx" | "odp" | "key") {
        return "presentation".to_string();
    }
    if matches!(ext, "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst") {
        return "archive".to_string();
    }
    if mime.starts_with("text/")
        || matches!(
            ext,
            "txt" | "md" | "markdown" | "json" | "yaml" | "yml" | "toml" | "xml" | "html" | "htm"
                | "css" | "js" | "ts" | "tsx" | "jsx" | "rs" | "py" | "go" | "java" | "c" | "cpp"
                | "h" | "hpp" | "sh" | "ps1" | "sql" | "ini" | "conf" | "env" | "log"
        )
    {
        return "text".to_string();
    }
    "other".to_string()
}

pub async fn generate_image_thumbnail(
    config: &Config,
    doc_id: Uuid,
    blob_path: PathBuf,
    ext: String,
) -> Option<String> {
    if ext == "svg" || ext == "ico" || ext == "heic" || ext == "avif" {
        return None;
    }
    let rel_thumb = format!("thumbs/{doc_id}.webp");
    let out_path = config.storage_dir.join(&rel_thumb);

    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let img = image::ImageReader::open(&blob_path)?
            .with_guessed_format()?
            .decode()?;
        let resized = img.thumbnail(480, 480);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        resized.save_with_format(&out_path, image::ImageFormat::WebP)?;
        Ok(())
    })
    .await;

    match res {
        Ok(Ok(())) => Some(rel_thumb),
        Ok(Err(e)) => {
            tracing::debug!("Thumbnail skipped for {doc_id}: {e}");
            None
        }
        Err(e) => {
            tracing::warn!("Thumbnail task join error: {e}");
            None
        }
    }
}

pub async fn stream_file_response(
    full_path: &Path,
    mime_type: &str,
    filename: &str,
    inline: bool,
    req_headers: &HeaderMap,
) -> AppResult<Response> {
    let metadata = fs::metadata(full_path)
        .await
        .map_err(|_| AppError::NotFound("文件物理存储不存在".to_string()))?;
    let total_size = metadata.len();

    let encoded_name = urlencoding::encode(filename);
    let disposition = if inline {
        format!("inline; filename*=UTF-8''{encoded_name}")
    } else {
        format!("attachment; filename*=UTF-8''{encoded_name}")
    };

    // Sandbox potentially active web content when viewed inline
    let needs_sandbox = inline
        && (mime_type.contains("html")
            || mime_type.contains("svg")
            || mime_type.contains("javascript"));

    let mut range_bounds: Option<(u64, u64)> = None;
    if let Some(range_val) = req_headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some(spec) = range_val.strip_prefix("bytes=") {
            if let Some((start_s, end_s)) = spec.split_once('-') {
                let start = start_s.trim().parse::<u64>().ok();
                let end = end_s.trim().parse::<u64>().ok();
                match (start, end) {
                    (Some(s), Some(e)) if s <= e && s < total_size => {
                        range_bounds = Some((s, e.min(total_size.saturating_sub(1))));
                    }
                    (Some(s), None) if s < total_size => {
                        range_bounds = Some((s, total_size.saturating_sub(1)));
                    }
                    _ => {}
                }
            }
        }
    }

    let mut file = File::open(full_path).await?;
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime_type)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::ACCEPT_RANGES, "bytes")
        .header("X-Content-Type-Options", "nosniff");

    if needs_sandbox {
        builder = builder.header(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'"),
        );
    }

    if let Some((start, end)) = range_bounds {
        let len = end - start + 1;
        file.seek(SeekFrom::Start(start)).await?;
        let limited = file.take(len);
        let stream = ReaderStream::new(limited);
        let resp = builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total_size}"),
            )
            .body(Body::from_stream(stream))
            .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(resp.into_response())
    } else {
        let stream = ReaderStream::new(file);
        let resp = builder
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, total_size.to_string())
            .body(Body::from_stream(stream))
            .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(resp.into_response())
    }
}

#[cfg(test)]
mod tests {
    use super::TempFileGuard;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn decodes_extensionless_png_blob_by_magic_bytes() {
        let dir = std::env::temp_dir().join(format!("docvault-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let blob_path = dir.join("e3b0c44298fc1c149afbf4c8996fb924");

        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(16, 16, Rgba([27, 95, 217, 255]));
        img.save_with_format(&blob_path, image::ImageFormat::Png)
            .unwrap();

        let decoded = image::ImageReader::open(&blob_path)
            .unwrap()
            .with_guessed_format()
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.width(), 16);
        assert_eq!(decoded.height(), 16);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn temp_file_guard_removes_aborted_file_on_drop() {
        let path = std::env::temp_dir().join(format!("docvault-guard-{}.tmp", uuid::Uuid::new_v4()));
        {
            let _guard = TempFileGuard::new(path.clone());
            std::fs::write(&path, b"partial-upload").unwrap();
            assert!(path.exists());
        }
        assert!(!path.exists());
    }
}
