use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use sqlx::PgPool;
use tokio::sync::{Mutex, Notify};

use crate::config::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Config,
    pub http: Client,
    pub rate_limiter: Arc<LoginRateLimiter>,
    pub worker_notify: Arc<Notify>,
}

impl AppState {
    pub fn new(db: PgPool, config: Config) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            db,
            config,
            http,
            rate_limiter: Arc::new(LoginRateLimiter::new(5, Duration::from_secs(15 * 60))),
            worker_notify: Arc::new(Notify::new()),
        }
    }
}

pub struct LoginRateLimiter {
    max_attempts: usize,
    window: Duration,
    attempts: Mutex<HashMap<String, Vec<Instant>>>,
}

impl LoginRateLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            max_attempts,
            window,
            attempts: Mutex::new(HashMap::new()),
        }
    }

    pub async fn check_allowed(&self, key: &str) -> Result<(), u64> {
        let mut map = self.attempts.lock().await;
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < self.window);
        if entry.len() >= self.max_attempts {
            let oldest = entry[0];
            let wait = self.window.saturating_sub(now.duration_since(oldest));
            return Err(wait.as_secs().max(1));
        }
        Ok(())
    }

    pub async fn record_failure(&self, key: &str) {
        let mut map = self.attempts.lock().await;
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < self.window);
        entry.push(now);
    }

    pub async fn clear(&self, key: &str) {
        let mut map = self.attempts.lock().await;
        map.remove(key);
    }
}
