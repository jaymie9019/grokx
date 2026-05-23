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

fn state(upstream: String) -> AppState {
    let tm = TokenManager::new(future_tokens("secret-token"), reqwest::Client::new(), "http://unused".into(), std::env::temp_dir().join("grokx-it2.json"));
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
async fn messages_translates_to_anthropic_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer secret-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "chatcmpl-1",
            "model": "grok-4.3",
            "choices": [{"index":0,"message":{"role":"assistant","content":"Hello!"},"finish_reason":"stop"}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
        })))
        .mount(&server)
        .await;

    let app = router(state(format!("{}/v1", server.uri())));
    let req_body = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "max_tokens": 100,
        "messages": [{"role":"user","content":"hi"}]
    });
    let req = Request::builder()
        .method("POST")
        .uri("/v1/messages")
        .header("content-type", "application/json")
        .body(Body::from(req_body.to_string()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["type"], "message");
    assert_eq!(v["role"], "assistant");
    assert_eq!(v["content"][0]["type"], "text");
    assert_eq!(v["content"][0]["text"], "Hello!");
}

#[tokio::test]
async fn count_tokens_without_max_tokens_succeeds() {
    // Anthropic count_tokens 请求不带 max_tokens,必须返回 200 而非 422。
    let app = router(state("http://unused/v1".into()));
    let req_body = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "messages": [{"role":"user","content":"hello world this is a token count test"}]
    });
    let req = Request::builder()
        .method("POST")
        .uri("/v1/messages/count_tokens")
        .header("content-type", "application/json")
        .body(Body::from(req_body.to_string()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(v["input_tokens"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn messages_streaming_emits_anthropic_events() {
    let server = MockServer::start().await;
    // 上游返回两段 OpenAI SSE chunk + [DONE]。
    let sse = "data: {\"id\":\"c1\",\"model\":\"grok-4.3\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n\
data: {\"id\":\"c1\",\"model\":\"grok-4.3\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse))
        .mount(&server)
        .await;

    let app = router(state(format!("{}/v1", server.uri())));
    let req_body = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "max_tokens": 100,
        "stream": true,
        "messages": [{"role":"user","content":"hi"}]
    });
    let req = Request::builder()
        .method("POST")
        .uri("/v1/messages")
        .header("content-type", "application/json")
        .body(Body::from(req_body.to_string()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get("content-type").unwrap(), "text/event-stream");
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("event: message_start"));
    assert!(text.contains("event: content_block_delta"));
    assert!(text.contains("event: message_delta"));
    assert!(text.contains("event: message_stop"));
}
