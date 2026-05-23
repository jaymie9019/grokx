use super::{AppError, AppState};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;

pub async fn chat_completions(State(_s): State<AppState>, _h: HeaderMap, _b: axum::body::Bytes) -> Result<Response, AppError> {
    Err(AppError::Upstream("unimplemented".into()))
}
pub async fn responses(State(_s): State<AppState>, _h: HeaderMap, _b: axum::body::Bytes) -> Result<Response, AppError> {
    Err(AppError::Upstream("unimplemented".into()))
}
pub async fn models(State(_s): State<AppState>, _h: HeaderMap) -> Result<Response, AppError> {
    Err(AppError::Upstream("unimplemented".into()))
}
