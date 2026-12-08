use axum::{
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderMap, HeaderValue},
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    crypto::{generate_session_token, hash_password, sha256_hex, verify_password},
    error::{AppError, AppResult},
    state::AppState,
};

pub const SESSION_COOKIE_NAME: &str = "docvault_session";

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for AuthSession {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_cookie(&parts.headers, SESSION_COOKIE_NAME)
            .ok_or_else(|| AppError::Unauthorized("请先验证访问密码".to_string()))?;

        let token_hash = sha256_hex(token.as_bytes());
        let row: Option<(Uuid, DateTime<Utc>)> = sqlx::query_as(
            "SELECT id, expires_at FROM sessions WHERE token_hash = $1 AND expires_at > NOW()",
        )
        .bind(&token_hash)
        .fetch_optional(&state.db)
        .await?;

        let Some((session_id, _)) = row else {
            return Err(AppError::Unauthorized("登录会话已过期，请重新输入密码".to_string()));
        };

        Ok(AuthSession { session_id })
    }
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for pair in cookie_header.split(';') {
        let trimmed = pair.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn client_ip(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next() {
            let ip = first.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let ip = xri.trim();
        if !ip.is_empty() {
            return ip.to_string();
        }
    }
    "direct".to_string()
}

fn build_session_cookie(token: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let mut parts = vec![
        format!("{SESSION_COOKIE_NAME}={token}"),
        "Path=/".to_string(),
        "HttpOnly".to_string(),
        "SameSite=Lax".to_string(),
        format!("Max-Age={max_age_secs}"),
    ];
    if secure {
        parts.push("Secure".to_string());
    }
    HeaderValue::from_str(&parts.join("; ")).expect("valid cookie header")
}

fn build_clear_cookie(secure: bool) -> HeaderValue {
    let mut parts = vec![
        format!("{SESSION_COOKIE_NAME}="),
        "Path=/".to_string(),
        "HttpOnly".to_string(),
        "SameSite=Lax".to_string(),
        "Max-Age=0".to_string(),
    ];
    if secure {
        parts.push("Secure".to_string());
    }
    HeaderValue::from_str(&parts.join("; ")).expect("valid clear cookie header")
}

pub async fn bootstrap_password_from_env(db: &PgPool, env_password: Option<&str>) -> AppResult<()> {
    let exists: Option<(i16,)> = sqlx::query_as("SELECT id FROM vault_auth WHERE id = 1")
        .fetch_optional(db)
        .await?;

    if exists.is_none() {
        if let Some(pw) = env_password {
            if pw.len() >= 6 {
                let hash = hash_password(pw)?;
                sqlx::query("INSERT INTO vault_auth (id, password_hash) VALUES (1, $1) ON CONFLICT (id) DO NOTHING")
                    .bind(&hash)
                    .execute(db)
                    .await?;
                tracing::info!("Initialized vault access password from VAULT_PASSWORD environment variable.");
            } else {
                tracing::warn!("VAULT_PASSWORD is shorter than 6 characters and was ignored.");
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct AuthStatusResponse {
    pub initialized: bool,
    pub authenticated: bool,
}

pub async fn auth_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<AuthStatusResponse>> {
    let initialized: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vault_auth WHERE id = 1)")
        .fetch_one(&state.db)
        .await?;

    let mut authenticated = false;
    if initialized {
        if let Some(token) = extract_cookie(&headers, SESSION_COOKIE_NAME) {
            let token_hash = sha256_hex(token.as_bytes());
            authenticated = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE token_hash = $1 AND expires_at > NOW())",
            )
            .bind(&token_hash)
            .fetch_one(&state.db)
            .await?;
        }
    }

    Ok(Json(AuthStatusResponse {
        initialized,
        authenticated,
    }))
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub password: String,
    #[serde(default = "default_remember")]
    pub remember_me: bool,
}

fn default_remember() -> bool {
    true
}

pub async fn setup_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SetupRequest>,
) -> AppResult<impl IntoResponse> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vault_auth WHERE id = 1)")
        .fetch_one(&state.db)
        .await?;
    if exists {
        return Err(AppError::Forbidden("访问密码已完成初始化，请直接登录".to_string()));
    }

    let password = req.password.trim();
    if password.len() < 6 {
        return Err(AppError::BadRequest("访问密码长度至少为 6 位".to_string()));
    }
    if password.len() > 128 {
        return Err(AppError::BadRequest("访问密码长度不能超过 128 位".to_string()));
    }

    let hash = hash_password(password)?;
    sqlx::query("INSERT INTO vault_auth (id, password_hash) VALUES (1, $1)")
        .bind(&hash)
        .execute(&state.db)
        .await?;

    let (token, max_age) = create_session(&state, &headers, req.remember_me).await?;
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        header::SET_COOKIE,
        build_session_cookie(&token, max_age, state.config.cookie_secure),
    );

    Ok((
        resp_headers,
        Json(AuthStatusResponse {
            initialized: true,
            authenticated: true,
        }),
    ))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub password: String,
    #[serde(default = "default_remember")]
    pub remember_me: bool,
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> AppResult<impl IntoResponse> {
    let ip = client_ip(&headers);
    if let Err(wait_secs) = state.rate_limiter.check_allowed(&ip).await {
        return Err(AppError::TooManyRequests(format!(
            "密码错误次数过多，请在 {} 秒后重试",
            wait_secs
        )));
    }

    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM vault_auth WHERE id = 1")
        .fetch_optional(&state.db)
        .await?;
    let Some(hash) = hash else {
        return Err(AppError::BadRequest("尚未初始化访问密码，请先完成首次设置".to_string()));
    };

    if !verify_password(&req.password, &hash) {
        state.rate_limiter.record_failure(&ip).await;
        return Err(AppError::Unauthorized("访问密码不正确".to_string()));
    }

    state.rate_limiter.clear(&ip).await;

    // Clean up expired sessions opportunistically
    let _ = sqlx::query("DELETE FROM sessions WHERE expires_at <= NOW()")
        .execute(&state.db)
        .await;

    let (token, max_age) = create_session(&state, &headers, req.remember_me).await?;
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        header::SET_COOKIE,
        build_session_cookie(&token, max_age, state.config.cookie_secure),
    );

    Ok((
        resp_headers,
        Json(AuthStatusResponse {
            initialized: true,
            authenticated: true,
        }),
    ))
}

async fn create_session(
    state: &AppState,
    headers: &HeaderMap,
    remember_me: bool,
) -> AppResult<(String, i64)> {
    let token = generate_session_token();
    let token_hash = sha256_hex(token.as_bytes());
    let days = if remember_me { 30 } else { 1 };
    let expires_at = Utc::now() + Duration::days(days);
    let ip = client_ip(headers);
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(240).collect::<String>());

    sqlx::query(
        "INSERT INTO sessions (token_hash, ip_address, user_agent, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(&token_hash)
    .bind(&ip)
    .bind(&user_agent)
    .bind(expires_at)
    .execute(&state.db)
    .await?;

    Ok((token, days * 86_400))
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<impl IntoResponse> {
    if let Some(token) = extract_cookie(&headers, SESSION_COOKIE_NAME) {
        let token_hash = sha256_hex(token.as_bytes());
        let _ = sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(&token_hash)
            .execute(&state.db)
            .await;
    }

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        header::SET_COOKIE,
        build_clear_cookie(state.config.cookie_secure),
    );
    Ok((resp_headers, Json(serde_json::json!({ "ok": true }))))
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    session: AuthSession,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM vault_auth WHERE id = 1")
        .fetch_one(&state.db)
        .await?;

    if !verify_password(&req.current_password, &hash) {
        return Err(AppError::Unauthorized("当前密码不正确".to_string()));
    }

    let new_pw = req.new_password.trim();
    if new_pw.len() < 6 || new_pw.len() > 128 {
        return Err(AppError::BadRequest("新密码长度需在 6 到 128 位之间".to_string()));
    }

    let new_hash = hash_password(new_pw)?;
    sqlx::query("UPDATE vault_auth SET password_hash = $1, updated_at = NOW() WHERE id = 1")
        .bind(&new_hash)
        .execute(&state.db)
        .await?;

    // Revoke all other sessions
    sqlx::query("DELETE FROM sessions WHERE id <> $1")
        .bind(session.session_id)
        .execute(&state.db)
        .await?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct SessionInfo {
    pub id: Uuid,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub is_current: bool,
}

pub async fn list_sessions(
    State(state): State<AppState>,
    session: AuthSession,
) -> AppResult<Json<Vec<SessionInfo>>> {
    let rows: Vec<SessionInfo> = sqlx::query_as(
        "SELECT id, ip_address, user_agent, expires_at, created_at, (id = $1) AS is_current
         FROM sessions
         WHERE expires_at > NOW()
         ORDER BY created_at DESC",
    )
    .bind(session.session_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    _session: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    sqlx::query("DELETE FROM sessions WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}
