mod ai;
mod auth;
mod config;
mod crypto;
mod error;
mod extractor;
mod routes;
mod settings;
mod state;
mod storage;
mod worker;

use std::time::Duration;

use axum::{
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::{config::Config, state::AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "docvault=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = Config::from_env();
    storage::ensure_storage_dirs(&config).await?;

    // Conservative pool size tuned for 2 vCPU / 2 GB RAM server (Postgres max_connections = 30)
    let pool = PgPoolOptions::new()
        .max_connections(12)
        .min_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&config.database_url)
        .await?;

    tracing::info!("Running PostgreSQL migrations...");
    sqlx::migrate!("./migrations").run(&pool).await?;

    auth::bootstrap_password_from_env(&pool, config.vault_password.as_deref()).await?;

    let state = AppState::new(pool, config.clone());
    worker::spawn_background_worker(state.clone());

    match routes::categories::startup_auto_classify_uncategorized(&state).await {
        Ok(0) => tracing::info!("Startup scan: all existing documents already categorized."),
        Ok(n) => tracing::info!(
            "Startup scan: automatically classified {n} uncategorized document(s) by extension."
        ),
        Err(e) => tracing::warn!("Startup auto-classify skipped: {e}"),
    }

    let api_router = Router::new()
        // Public health & auth endpoints
        .route("/health", get(health_check))
        .route("/auth/status", get(auth::auth_status))
        .route("/auth/setup", post(auth::setup_password))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        // Authenticated account & session management
        .route("/auth/password", put(auth::change_password))
        .route("/auth/sessions", get(auth::list_sessions))
        .route("/auth/sessions/{id}", delete(auth::revoke_session))
        // Categories (tree & built-in extension auto-classifier)
        .route(
            "/categories",
            get(routes::categories::list_categories).post(routes::categories::create_category),
        )
        .route(
            "/categories/auto-classify-uncategorized",
            post(routes::categories::auto_classify_uncategorized),
        )
        .route(
            "/categories/{id}",
            patch(routes::categories::update_category).delete(routes::categories::delete_category),
        )
        // Tags
        .route(
            "/tags",
            get(routes::tags::list_tags).post(routes::tags::create_tag),
        )
        .route("/tags/{id}", delete(routes::tags::delete_tag))
        // Documents (type-agnostic storage)
        .route(
            "/documents/upload",
            post(routes::documents::upload_documents).layer(DefaultBodyLimit::disable()),
        )
        .route("/documents", get(routes::documents::list_documents))
        .route(
            "/documents/{id}",
            get(routes::documents::get_document)
                .patch(routes::documents::update_document)
                .delete(routes::documents::delete_document),
        )
        .route("/documents/{id}/content", get(routes::documents::preview_content))
        .route("/documents/{id}/download", get(routes::documents::download_content))
        .route("/documents/{id}/thumbnail", get(routes::documents::get_thumbnail))
        .route("/documents/{id}/reindex", post(routes::documents::reindex_document))
        // Search & AI RAG
        .route("/search", get(ai::hybrid_search))
        .route("/ai/chat", post(ai::ai_chat_stream))
        .route("/ai/suggest/{id}", post(ai::ai_suggest_document))
        // Settings & Vault Stats
        .route(
            "/settings/ai",
            get(settings::get_ai_settings).put(settings::update_ai_settings),
        )
        .route("/settings/ai/test", post(ai::test_ai_settings))
        .route("/stats", get(settings::get_stats))
        .route("/admin/reindex-all", post(settings::reindex_all));

    let index_html = config.static_dir.join("index.html");
    let static_service = ServeDir::new(&config.static_dir).fallback(ServeFile::new(index_html));

    let app = Router::new()
        .nest("/api", api_router)
        .fallback_service(static_service)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&config.listen_addr).await?;
    tracing::info!("DocVault listening on http://{}", config.listen_addr);
    axum::serve(listener, app).await?;

    Ok(())
}

async fn health_check() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "service": "docvault" }))
}
