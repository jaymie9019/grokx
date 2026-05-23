use super::{AppError, AppState};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::Json;

pub async fn messages(State(_s): State<AppState>, _h: HeaderMap, Json(_b): Json<serde_json::Value>) -> Result<Response, AppError> {
    Err(AppError::Upstream("unimplemented".into()))
}
pub async fn count_tokens(State(_s): State<AppState>, _h: HeaderMap, Json(_b): Json<serde_json::Value>) -> Result<Response, AppError> {
    Err(AppError::Upstream("unimplemented".into()))
}
