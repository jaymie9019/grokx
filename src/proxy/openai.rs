use super::{check_require_key, AppError, AppState};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

async fn passthrough(state: &AppState, headers: &HeaderMap, upstream_path: &str, body: Bytes) -> Result<Response, AppError> {
    check_require_key(state, headers)?;
    let token = state
        .tokens
        .valid_access_token()
        .await
        .map_err(|e| AppError::Auth(format!("{e}. Run `grokx login`.")))?;
    let url = format!("{}{}", state.upstream_base, upstream_path);
    let resp = state
        .http
        .post(&url)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();
    let retry_after = resp.headers().get("retry-after").cloned();
    // 不论流式与否,都把上游字节流原样透传(流式 SSE 也正确)。
    let stream = resp.bytes_stream();
    let mut out = Response::new(Body::from_stream(stream));
    *out.status_mut() = status;
    let ct_value = axum::http::HeaderValue::from_str(&ct)
        .unwrap_or_else(|_| axum::http::HeaderValue::from_static("application/octet-stream"));
    out.headers_mut().insert("content-type", ct_value);
    if let Some(ra) = retry_after {
        out.headers_mut().insert("retry-after", ra);
    }
    Ok(out)
}

pub async fn chat_completions(State(s): State<AppState>, h: HeaderMap, b: Bytes) -> Result<Response, AppError> {
    passthrough(&s, &h, "/chat/completions", b).await
}

pub async fn responses(State(s): State<AppState>, h: HeaderMap, b: Bytes) -> Result<Response, AppError> {
    passthrough(&s, &h, "/responses", b).await
}

pub async fn models(State(s): State<AppState>, h: HeaderMap) -> Result<Response, AppError> {
    check_require_key(&s, &h)?;
    let token = s
        .tokens
        .valid_access_token()
        .await
        .map_err(|e| AppError::Auth(format!("{e}. Run `grokx login`.")))?;
    let resp = s
        .http
        .get(format!("{}/models", s.upstream_base))
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await?;
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let text = resp.text().await?;
    Ok((status, text).into_response())
}
