use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub answer: String,
    pub citations: Vec<Citation>,
}

/// 防御式解析 xAI Responses(OpenAI 兼容)返回:抽取正文 + 来源 URL。
pub fn parse_response(v: &Value) -> SearchResult {
    let mut answer = String::new();
    let mut citations: Vec<Citation> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Some(t) = v.get("output_text").and_then(|x| x.as_str()) {
        answer.push_str(t);
    }

    if let Some(output) = v.get("output").and_then(|x| x.as_array()) {
        for item in output {
            let Some(content) = item.get("content").and_then(|c| c.as_array()) else { continue; };
            for block in content {
                let btype = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if btype == "output_text" || btype == "text" {
                    if answer.is_empty() {
                        if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                            answer.push_str(t);
                        }
                    }
                    if let Some(anns) = block.get("annotations").and_then(|a| a.as_array()) {
                        for ann in anns {
                            push_citation(ann, &mut citations, &mut seen);
                        }
                    }
                }
            }
        }
    }

    if citations.is_empty() {
        collect_urls(v, &mut citations, &mut seen);
    }

    SearchResult { answer: answer.trim().to_string(), citations }
}

fn push_citation(obj: &Value, out: &mut Vec<Citation>, seen: &mut HashSet<String>) {
    if let Some(url) = obj.get("url").and_then(|u| u.as_str()) {
        if seen.insert(url.to_string()) {
            let title = obj.get("title").and_then(|t| t.as_str()).map(|s| s.to_string());
            out.push(Citation { url: url.to_string(), title });
        }
    }
}

fn collect_urls(v: &Value, out: &mut Vec<Citation>, seen: &mut HashSet<String>) {
    match v {
        Value::Object(map) => {
            let looks_citation = map.contains_key("url")
                && map
                    .get("type")
                    .and_then(|t| t.as_str())
                    .map(|t| t.contains("citation"))
                    .unwrap_or(false);
            if looks_citation {
                push_citation(v, out, seen);
            }
            for child in map.values() {
                collect_urls(child, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_urls(child, out, seen);
            }
        }
        _ => {}
    }
}

/// label 规则:title 非空且不是纯数字编号时用 title,否则用 URL。
fn citation_label(c: &Citation) -> String {
    match &c.title {
        Some(t) if !t.trim().is_empty() && !t.trim().chars().all(|ch| ch.is_ascii_digit()) => t.clone(),
        _ => c.url.clone(),
    }
}

pub fn render_markdown(r: &SearchResult) -> String {
    let mut out = String::new();
    out.push_str(&r.answer);
    if !r.citations.is_empty() {
        out.push_str("\n\n## 来源\n");
        for (i, c) in r.citations.iter().enumerate() {
            out.push_str(&format!("{}. [{}]({})\n", i + 1, citation_label(c), c.url));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Fast,
    Expert,
    Heavy,
}

impl Depth {
    pub fn model(self) -> &'static str {
        match self {
            Depth::Heavy => crate::config::MULTI_AGENT_MODEL,
            Depth::Fast | Depth::Expert => crate::config::DEFAULT_MODEL,
        }
    }
    pub fn effort(self) -> &'static str {
        match self {
            Depth::Fast => "low",
            Depth::Expert | Depth::Heavy => "high",
        }
    }
    pub fn default_timeout_secs(self) -> u64 {
        match self {
            Depth::Fast => 60,
            Depth::Expert => 180,
            Depth::Heavy => 300,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sources {
    pub web: bool,
    pub x: bool,
}

const INSTRUCTIONS: &str = "You are a research assistant. Use web/X search to answer with up-to-date facts. Be concise. Reply in the same language as the user's question. Always cite sources.";

pub fn build_request(query: &str, depth: Depth, sources: &Sources) -> Value {
    let mut tools = Vec::new();
    if sources.web {
        tools.push(json!({"type": "web_search"}));
    }
    if sources.x {
        tools.push(json!({"type": "x_search"}));
    }
    json!({
        "model": depth.model(),
        "instructions": INSTRUCTIONS,
        "input": [{"role": "user", "content": query}],
        "tools": tools,
        "reasoning": {"effort": depth.effort()},
        "stream": false,
    })
}

/// 可测核心:用给定 client/base/token 调 Responses 并渲染 Markdown。
pub async fn search_core(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    query: &str,
    depth: Depth,
    sources: &Sources,
    timeout_secs: u64,
) -> anyhow::Result<String> {
    let body = build_request(query, depth, sources);
    let resp = match client
        .post(format!("{base_url}/responses"))
        .header("authorization", format!("Bearer {token}"))
        .timeout(Duration::from_secs(timeout_secs))
        .json(&body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) if e.is_timeout() => {
            anyhow::bail!("搜索超时(>{timeout_secs}s):可用 --timeout 调大,或改用 --depth fast。");
        }
        Err(e) => return Err(e.into()),
    };
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        if status.as_u16() == 403 {
            anyhow::bail!("搜索失败 (HTTP 403):订阅 tier 可能不支持该模型/工具。{text}");
        }
        anyhow::bail!("搜索失败 (HTTP {status}): {text}");
    }
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("响应不是合法 JSON: {e}"))?;
    let result = parse_response(&v);
    if result.answer.is_empty() {
        eprintln!("[grokx] 警告:未能从响应中提取正文。原始响应:\n{text}");
        anyhow::bail!("搜索返回为空");
    }
    if result.citations.is_empty() {
        eprintln!("[grokx] 提示:本次未提取到结构化来源。");
    }
    Ok(render_markdown(&result))
}

/// 编排:取(自动刷新的)token,调用 search_core,打印 Markdown。
pub async fn run_search(query: String, depth: Depth, sources: Sources, timeout_secs: u64) -> anyhow::Result<()> {
    if !sources.web && !sources.x {
        anyhow::bail!("至少需要启用一个搜索源(不要同时 --no-web 和 --no-x)");
    }
    let client = reqwest::Client::new();
    let tokens = crate::tokens::TokenManager::from_disk(client.clone()).await?;
    let token = tokens.valid_access_token().await?;
    let md = search_core(&client, crate::config::UPSTREAM_BASE_URL, &token, &query, depth, &sources, timeout_secs).await?;
    println!("{md}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_fixture() -> serde_json::Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/responses_search.json");
        let data = std::fs::read_to_string(path).expect("fixture present (run Task 1)");
        serde_json::from_str(&data).expect("fixture is valid JSON")
    }

    #[test]
    fn parses_answer_and_citations_from_real_fixture() {
        let v = load_fixture();
        let r = parse_response(&v);
        assert!(!r.answer.is_empty(), "answer should be extracted");
        assert!(!r.citations.is_empty(), "at least one citation expected from a web search");
        for c in &r.citations {
            assert!(c.url.starts_with("http"), "citation url looks like a URL: {}", c.url);
        }
    }

    #[test]
    fn render_markdown_includes_sources_section() {
        let r = SearchResult {
            answer: "答案正文".into(),
            citations: vec![
                Citation { url: "https://a.com".into(), title: Some("A".into()) },
                Citation { url: "https://b.com".into(), title: None },
            ],
        };
        let md = render_markdown(&r);
        assert!(md.starts_with("答案正文"));
        assert!(md.contains("## 来源"));
        assert!(md.contains("[A](https://a.com)"));
        assert!(md.contains("[https://b.com](https://b.com)"));
    }

    #[test]
    fn render_uses_url_label_for_numeric_title() {
        let r = SearchResult {
            answer: "x".into(),
            citations: vec![Citation { url: "https://c.com".into(), title: Some("1".into()) }],
        };
        let md = render_markdown(&r);
        assert!(md.contains("[https://c.com](https://c.com)"));
        assert!(!md.contains("[1](https://c.com)"));
    }

    #[test]
    fn render_markdown_omits_sources_when_empty() {
        let r = SearchResult { answer: "x".into(), citations: vec![] };
        let md = render_markdown(&r);
        assert!(!md.contains("## 来源"));
    }

    #[test]
    fn parse_dedupes_citations() {
        let v = serde_json::json!({
            "output": [{"type":"message","content":[{"type":"output_text","text":"hi",
              "annotations":[
                {"type":"url_citation","url":"https://x.com/1","title":"1"},
                {"type":"url_citation","url":"https://x.com/1","title":"1"}
              ]}]}]
        });
        let r = parse_response(&v);
        assert_eq!(r.citations.len(), 1);
        assert_eq!(r.answer, "hi");
    }

    #[test]
    fn expert_uses_grok43_high_effort_both_sources() {
        let req = build_request("hi", Depth::Expert, &Sources { web: true, x: true });
        assert_eq!(req["model"], "grok-4.3");
        assert_eq!(req["reasoning"]["effort"], "high");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["type"], "web_search");
        assert_eq!(tools[1]["type"], "x_search");
        assert_eq!(req["input"][0]["content"], "hi");
        assert_eq!(req["stream"], false);
    }

    #[test]
    fn fast_uses_low_effort() {
        let req = build_request("q", Depth::Fast, &Sources { web: true, x: false });
        assert_eq!(req["model"], "grok-4.3");
        assert_eq!(req["reasoning"]["effort"], "low");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "web_search");
    }

    #[test]
    fn heavy_uses_multi_agent_model() {
        let req = build_request("q", Depth::Heavy, &Sources { web: false, x: true });
        assert_eq!(req["model"], "grok-4.20-multi-agent-0309");
        assert_eq!(req["reasoning"]["effort"], "high");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "x_search");
    }

    #[tokio::test]
    async fn run_search_errors_when_both_sources_off() {
        let err = run_search("q".into(), Depth::Fast, Sources { web: false, x: false }, 60)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("搜索源"));
    }

    #[test]
    fn depth_default_timeouts() {
        assert_eq!(Depth::Fast.default_timeout_secs(), 60);
        assert_eq!(Depth::Expert.default_timeout_secs(), 180);
        assert_eq!(Depth::Heavy.default_timeout_secs(), 300);
    }
}
