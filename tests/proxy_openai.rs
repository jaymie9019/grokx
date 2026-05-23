use axum::body::Body;
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tower::ServiceExt;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use grokx::auth::store::TokenSet;
use grokx::proxy::{router, AppState};
use grokx::tokens::TokenManager;

fn future_tokens(token: &str) -> TokenSet {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    TokenSet { access_token: token.into(), refresh_token: "rt".into(), expires_at: now + 99999, id_token: None, token_type: "Bearer".into() }
}

fn state(upstream: String, token: &str) -> AppState {
    let tm = TokenManager::new(future_tokens(token), reqwest::Client::new(), "http://unused".into(), std::env::temp_dir().join("grokx-it.json"));
    AppState {
        http: reqwest::Client::new(),
        tokens: Arc::new(tm),
        upstream_base: upstream,
        default_model: "grok-4.3".into(),
        model_map: Default::default(),
        require_key: None,
    }
}

#[tokio::test]
async fn chat_completions_forwards_and_injects_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer secret-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id":"x","choices":[]})))
        .mount(&server)
        .await;

    let app = router(state(format!("{}/v1", server.uri()), "secret-token"));
    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"model":"grok-4.3","messages":[]}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("\"id\":\"x\""));
}

#[tokio::test]
async fn require_key_blocks_wrong_key() {
    let server = MockServer::start().await;
    let mut st = state(format!("{}/v1", server.uri()), "secret-token");
    st.require_key = Some("local-secret".into());
    let app = router(st);
    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", "Bearer wrong")
        .body(Body::from(r#"{"model":"grok-4.3","messages":[]}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}
