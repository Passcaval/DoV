use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use quick_xml::events::Event;
use quick_xml::Reader;
use tokio::process::Command;

const MAX_EXTRACTED_CHARS: usize = 120_000;
const MAX_TEXT_FILE_BYTES: u64 = 1024 * 1024; // 1 MB cap to protect 2GB RAM

pub async fn extract_text_from_file(
    file_path: &Path,
    extension: &str,
    mime_type: &str,
    file_kind: &str,
) -> String {
    let ext = extension.to_lowercase();
    let path_buf = file_path.to_path_buf();

    if ext == "pdf" || mime_type == "application/pdf" {
        return extract_pdf_text(&path_buf).await;
    }

    if matches!(ext.as_str(), "docx" | "xlsx" | "pptx") {
        let ext_owned = ext.clone();
        return tokio::task::spawn_blocking(move || extract_ooxml_text(&path_buf, &ext_owned))
            .await
            .unwrap_or_default();
    }

    if file_kind == "text"
        || mime_type.starts_with("text/")
        || matches!(ext.as_str(), "csv" | "tsv" | "json" | "xml" | "svg" | "yaml" | "yml" | "toml")
    {
        return tokio::task::spawn_blocking(move || extract_plain_text(&path_buf))
            .await
            .unwrap_or_default();
    }

    // Any other binary format (zip, psd, cad, video, audio, exe, unknown) gracefully returns empty;
    // filename + category + tags + description are still indexed into search & vector chunks.
    String::new()
}

fn extract_plain_text(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else {
        return String::new();
    };
    let read_len = meta.len().min(MAX_TEXT_FILE_BYTES) as usize;
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let mut buf = vec![0u8; read_len];
    let Ok(n) = file.read(&mut buf) else {
        return String::new();
    };
    buf.truncate(n);
    if buf.contains(&0) {
        return String::new();
    }
    let text = String::from_utf8_lossy(&buf);
    truncate_clean(&text, MAX_EXTRACTED_CHARS)
}

async fn extract_pdf_text(path: &PathBuf) -> String {
    // Use lightweight poppler-utils `pdftotext` (tiny C binary installed in Docker runtime)
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        Command::new("pdftotext")
            .arg("-enc")
            .arg("UTF-8")
            .arg(path)
            .arg("-")
            .output(),
    )
    .await;

    match output {
        Ok(Ok(out)) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            truncate_clean(&text, MAX_EXTRACTED_CHARS)
        }
        Ok(Ok(out)) => {
            tracing::debug!(
                "pdftotext exited with status {:?}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            String::new()
        }
        Ok(Err(e)) => {
            tracing::debug!("pdftotext unavailable ({e}); falling back to metadata-only indexing");
            String::new()
        }
        Err(_) => {
            tracing::warn!("pdftotext timed out for {:?}", path);
            String::new()
        }
    }
}

fn extract_ooxml_text(path: &Path, ext: &str) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return String::new();
    };

    let mut target_entries: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name().to_string();
            let matched = match ext {
                "docx" => {
                    name == "word/document.xml"
                        || (name.starts_with("word/header") && name.ends_with(".xml"))
                        || (name.starts_with("word/footer") && name.ends_with(".xml"))
                }
                "xlsx" => {
                    name == "xl/sharedStrings.xml"
                        || (name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml"))
                }
                "pptx" => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
                _ => false,
            };
            if matched {
                target_entries.push(name);
            }
        }
    }
    target_entries.sort();

    let mut out = String::new();
    for name in target_entries {
        if out.len() > MAX_EXTRACTED_CHARS * 3 {
            break;
        }
        if let Ok(mut entry) = archive.by_name(&name) {
            let mut xml = String::new();
            if entry.read_to_string(&mut xml).is_ok() {
                extract_xml_text_nodes(&xml, &mut out);
                out.push('\n');
            }
        }
    }

    truncate_clean(&out, MAX_EXTRACTED_CHARS)
}

fn extract_xml_text_nodes(xml: &str, out: &mut String) {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_text_tag = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = e.local_name();
                let name = local.as_ref();
                if name == b"t" || name == b"v" {
                    in_text_tag = true;
                } else if name == b"p" || name == b"row" || name == b"tr" {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                }
            }
            Ok(Event::Text(e)) if in_text_tag => {
                if let Ok(t) = e.unescape() {
                    let s = t.trim();
                    if !s.is_empty() {
                        if !out.is_empty() && !out.ends_with('\n') && !out.ends_with(' ') {
                            out.push(' ');
                        }
                        out.push_str(s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = e.local_name();
                let name = local.as_ref();
                if name == b"t" || name == b"v" {
                    in_text_tag = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
}

pub fn prepare_image_for_vision(path: &Path) -> Option<Vec<u8>> {
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let resized = img.thumbnail(1024, 1024);
    let mut bytes = std::io::Cursor::new(Vec::new());
    resized
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .ok()?;
    Some(bytes.into_inner())
}

pub fn truncate_clean(input: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(input.len().min(max_chars * 2));
    let mut prev_blank = false;
    let mut count = 0usize;

    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !cleaned.is_empty() {
                cleaned.push('\n');
                count += 1;
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;
        for ch in trimmed.chars() {
            if count >= max_chars {
                return cleaned;
            }
            if !ch.is_control() || ch == '\t' {
                cleaned.push(ch);
                count += 1;
            }
        }
        if count < max_chars {
            cleaned.push('\n');
            count += 1;
        }
    }
    cleaned.trim().to_string()
}

pub fn chunk_text(input: &str, chunk_chars: usize, overlap_chars: usize) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let step = chunk_chars.saturating_sub(overlap_chars).max(100);
    let mut chunks = Vec::new();
    let mut start = 0;

    while start < chars.len() {
        let end = (start + chunk_chars).min(chars.len());
        let slice: String = chars[start..end].iter().collect();
        let trimmed = slice.trim().to_string();
        if !trimmed.is_empty() {
            chunks.push(trimmed);
        }
        if end >= chars.len() {
            break;
        }
        start += step;
        if chunks.len() >= 120 {
            break; // cap chunks per document to keep 2G RAM & API costs predictable
        }
    }
    chunks
}
