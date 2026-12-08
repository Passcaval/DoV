use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub listen_addr: String,
    pub database_url: String,
    pub storage_dir: PathBuf,
    pub static_dir: PathBuf,
    pub app_secret_key: String,
    pub vault_password: Option<String>,
    pub cookie_secure: bool,
    pub max_upload_bytes: u64,
    pub worker_concurrency: usize,
}

impl Config {
    pub fn from_env() -> Self {
        let listen_addr = env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://docvault:docvault_pass@localhost:5432/docvault".to_string());
        let storage_dir = PathBuf::from(env::var("STORAGE_DIR").unwrap_or_else(|_| "./data".to_string()));
        let static_dir = PathBuf::from(env::var("STATIC_DIR").unwrap_or_else(|_| "./static".to_string()));
        let app_secret_key = env::var("APP_SECRET_KEY")
            .unwrap_or_else(|_| "docvault-default-dev-secret-change-in-production".to_string());
        let vault_password = env::var("VAULT_PASSWORD")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let cookie_secure = env::var("COOKIE_SECURE")
            .map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let max_upload_mb: u64 = env::var("MAX_UPLOAD_MB")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(500);
        let worker_concurrency: usize = env::var("WORKER_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
            .clamp(1, 4);

        Self {
            listen_addr,
            database_url,
            storage_dir,
            static_dir,
            app_secret_key,
            vault_password,
            cookie_secure,
            max_upload_bytes: max_upload_mb * 1024 * 1024,
            worker_concurrency,
        }
    }

    pub fn blobs_dir(&self) -> PathBuf {
        self.storage_dir.join("blobs")
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.storage_dir.join("thumbs")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.storage_dir.join("tmp")
    }
}
