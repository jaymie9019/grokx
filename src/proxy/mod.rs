pub mod anthropic;
pub mod openai;

use crate::error::ProxyError;
use crate::tokens::TokenManager;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub http: reqwest::Client,
    pub tokens: Arc<TokenManager>,
    pub upstream_base: String,
    pub default_model: String,
    pub model_map: BTreeMap<String, String>,
    pub require_key: Option<String>,
}

#[derive(thiserror::Error, Debug)]
pub enum AppError {
    #[error("auth error: {0}")]
    Auth(String),
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("upstream error: {0}")]
    Upstream(String),
}

impl From<ProxyError> for AppError {
    fn from(e: ProxyError) -> Self {
        match e {
            ProxyError::Transform(m) => AppError::BadRequest(m),
            ProxyError::Serialization(err) => AppError::BadRequest(err.to_string()),
            other => AppError::Upstream(other.to_string()),
        }
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Upstream(e.to_string())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            AppError::Auth(m) => (StatusCode::UNAUTHORIZED, m.clone()),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            AppError::Upstream(m) => (StatusCode::BAD_GATEWAY, m.clone()),
        };
        let body = Json(serde_json::json!({"error": {"type": "grokx_error", "message": msg}}));
        (status, body).into_response()
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/chat/completions", post(openai::chat_completions))
        .route("/v1/responses", post(openai::responses))
        .route("/v1/models", get(openai::models))
        .route("/v1/messages", post(anthropic::messages))
        .route("/v1/messages/count_tokens", post(anthropic::count_tokens))
        .with_state(state)
}

pub async fn serve(state: AppState, host: &str, port: u16) -> anyhow::Result<()> {
    let app = router(state);
    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("grokx proxy listening on http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

/// 校验同机门禁(--require-key)。
pub fn check_require_key(state: &AppState, headers: &axum::http::HeaderMap) -> Result<(), AppError> {
    let Some(expected) = &state.require_key else {
        return Ok(());
    };
    let provided = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim_start_matches("Bearer ").trim())
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()));
    if provided == Some(expected.as_str()) {
        Ok(())
    } else {
        Err(AppError::Auth("invalid local key".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;

    #[test]
    fn auth_error_is_401() {
        let resp = AppError::Auth("nope".into()).into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn upstream_error_is_502() {
        let resp = AppError::Upstream("boom".into()).into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn proxy_error_transform_maps_to_400() {
        let e: AppError = crate::error::ProxyError::Transform("bad".into()).into();
        assert_eq!(e.into_response().status(), axum::http::StatusCode::BAD_REQUEST);
    }
}
