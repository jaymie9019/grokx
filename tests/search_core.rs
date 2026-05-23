use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use grokx::search::{search_core, Depth, Sources};

#[tokio::test]
async fn search_core_injects_token_and_renders_markdown() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .and(header("authorization", "Bearer tok-123"))
        .and(body_string_contains("\"model\":\"grok-4.3\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "output": [{
                "type": "message",
                "role": "assistant",
                "content": [{
                    "type": "output_text",
                    "text": "Rust 1.88 是最新稳定版。",
                    "annotations": [
                        {"type":"url_citation","url":"https://www.rust-lang.org/","title":"Rust"}
                    ]
                }]
            }]
        })))
        .mount(&server)
        .await;

    let client = reqwest::Client::new();
    let base = format!("{}/v1", server.uri());
    let md = search_core(&client, &base, "tok-123", "最新 Rust 版本?", Depth::Expert, &Sources { web: true, x: true })
        .await
        .unwrap();

    assert!(md.contains("Rust 1.88"));
    assert!(md.contains("## 来源"));
    assert!(md.contains("https://www.rust-lang.org/"));
}

#[tokio::test]
async fn search_core_surfaces_403_tier_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(403).set_body_string("forbidden"))
        .mount(&server)
        .await;

    let client = reqwest::Client::new();
    let base = format!("{}/v1", server.uri());
    let err = search_core(&client, &base, "tok", "q", Depth::Fast, &Sources { web: true, x: false })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("403"));
}
