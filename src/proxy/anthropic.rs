use super::{check_require_key, AppError, AppState};
use crate::models::{anthropic as amodels, openai as omodels};
use crate::translate::{pipeline, stream as tstream};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::StreamExt;

fn policy(state: &AppState) -> pipeline::TranslationPolicy {
    pipeline::TranslationPolicy {
        reasoning_model: Some(state.default_model.clone()),
        completion_model: Some(state.default_model.clone()),
        model_map: state.model_map.clone(),
        ignore_terms: Vec::new(),
    }
}

async fn token(state: &AppState) -> Result<String, AppError> {
    state
        .tokens
        .valid_access_token()
        .await
        .map_err(|e| AppError::Auth(format!("{e}. Run `grokx login`.")))
}

pub async fn messages(State(s): State<AppState>, h: HeaderMap, Json(req): Json<amodels::AnthropicRequest>) -> Result<Response, AppError> {
    check_require_key(&s, &h)?;
    let is_stream = req.stream.unwrap_or(false);
    let openai_req = pipeline::translate_request(req, &policy(&s))?;
    let access = token(&s).await?;
    let url = format!("{}/chat/completions", s.upstream_base);

    let resp = s
        .http
        .post(&url)
        .header("authorization", format!("Bearer {access}"))
        .json(&openai_req)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(AppError::Upstream(format!("upstream {status}: {text}")));
    }

    if is_stream {
        let fallback = openai_req.model.clone();
        let upstream = resp.bytes_stream();
        let sse = create_sse_stream(upstream, fallback);
        let mut out = Response::new(Body::from_stream(sse));
        out.headers_mut().insert("content-type", HeaderValue::from_static("text/event-stream"));
        out.headers_mut().insert("cache-control", HeaderValue::from_static("no-cache"));
        Ok(out)
    } else {
        let openai_resp: omodels::OpenAIResponse = resp.json().await?;
        let anthropic_resp = pipeline::translate_response(openai_resp, &openai_req.model)?;
        Ok(Json(anthropic_resp).into_response())
    }
}

fn serialize_event(event: &amodels::StreamEvent) -> String {
    format!(
        "event: {}\ndata: {}\n\n",
        event.event_type(),
        serde_json::to_string(event).unwrap_or_default()
    )
}

/// 把上游 OpenAI SSE 字节流转成 Anthropic SSE 事件流(逻辑对齐 vendored proxy.rs)。
fn create_sse_stream(
    upstream: impl futures::Stream<Item = reqwest::Result<Bytes>> + Send + 'static,
    fallback_model: String,
) -> impl futures::Stream<Item = Result<Bytes, std::io::Error>> + Send {
    async_stream::stream! {
        let mut buffer = String::new();
        let mut state = tstream::initial_state(fallback_model);
        futures::pin_mut!(upstream);

        while let Some(chunk) = upstream.next().await {
            let Ok(bytes) = chunk else { break; };
            buffer.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(pos) = buffer.find("\n\n") {
                let line = buffer[..pos].to_string();
                buffer = buffer[pos + 2..].to_string();
                if line.trim().is_empty() { continue; }
                for l in line.lines() {
                    if let Some(data) = l.strip_prefix("data: ") {
                        if data.trim() == "[DONE]" {
                            for ev in tstream::translate_done(&mut state) {
                                yield Ok(Bytes::from(serialize_event(&ev)));
                            }
                            continue;
                        }
                        if let Ok(sc) = serde_json::from_str::<omodels::StreamChunk>(data) {
                            for ev in tstream::translate_chunk(&mut state, &sc) {
                                yield Ok(Bytes::from(serialize_event(&ev)));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 宽松的 count_tokens 请求体:Anthropic 的 count_tokens 不要求 max_tokens,
/// 故用独立结构避免误判 422。仅取估算所需字段,未知字段忽略。
#[derive(serde::Deserialize)]
pub(crate) struct CountTokensRequest {
    #[serde(default)]
    messages: serde_json::Value,
    #[serde(default)]
    system: serde_json::Value,
}

#[allow(private_interfaces)]
pub async fn count_tokens(State(s): State<AppState>, h: HeaderMap, Json(req): Json<CountTokensRequest>) -> Result<Response, AppError> {
    check_require_key(&s, &h)?;
    let approx = approx_input_tokens(&req);
    Ok(Json(serde_json::json!({ "input_tokens": approx })).into_response())
}

fn approx_input_tokens(req: &CountTokensRequest) -> u32 {
    // 粗略估算:messages + system 的序列化字符数 / 4。
    let mut text = serde_json::to_string(&req.messages).unwrap_or_default();
    text.push_str(&serde_json::to_string(&req.system).unwrap_or_default());
    (text.chars().count() / 4) as u32
}
