# grokx search 实现计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 给现有 `grokx` 增加 `grokx search <query>` 子命令,复用 OAuth 调 xAI Responses API 的 `web_search`/`x_search` 工具联网搜资料并汇总,输出 Markdown 摘要+来源;并提供 Claude Code Skill 与 Codex 接入说明。

**Architecture:** 新增 `src/search.rs`(纯函数 `build_request`/`parse_response`/`render_markdown` + 可测 async `search_core` + 编排 `run_search`),在 `cli.rs` 加 `Search` 子命令。解析采用方案 A:实现第一步用真实 token 抓一份 `/v1/responses` 返回做 fixture,解析器用防御式 `serde_json::Value` 遍历(对齐 OpenAI Responses 兼容结构:`output[].content[]` 的 `output_text` + `annotations` 的 url 引用)。

**Tech Stack:** 既有 crate(Rust 2021、reqwest 0.12、serde_json、clap 4、tokio、anyhow、wiremock 测试)。复用 `TokenManager`、`config`。

**关键事实(已核实):**
- 端点 `POST https://api.x.ai/v1/responses`,Bearer 认证(OAuth token 可用)。
- 工具:`{"type":"web_search"}`、`{"type":"x_search"}`。
- depth 映射:`fast`→`grok-4.3`+effort `low`;`expert`(默认)→`grok-4.3`+effort `high`;`heavy`→`grok-4.20-multi-agent-0309`+effort `high`(effort 控制 agent 数)。
- 账号实测可用模型含 `grok-4.3` 与 `grok-4.20-multi-agent-0309`。

**起始状态:** 当前 HEAD `fbff29d`(worktree 分支 `worktree-grokx-impl`)。crate 已是 lib+bin:`src/lib.rs` 导出 `pub mod auth, cli, config, error, models, proxy, tokens, translate;`。`config.rs` 已有 `UPSTREAM_BASE_URL="https://api.x.ai/v1"`、`DEFAULT_MODEL="grok-4.3"`。`TokenManager::from_disk(reqwest::Client) -> anyhow::Result<Arc<TokenManager>>` 与 `valid_access_token(&self) -> anyhow::Result<String>` 可用。

**环境注意(已实测):** `cargo` 1.88,依赖已缓存;`timeout` 命令不存在(用 Bash 工具自带 timeout 参数,cargo ~300000ms);避免 `cd dir && cmd` 链(shell rc 偶发 "GVM_ROOT not set" 中断),改用 `cd dir; cmd` 或绝对路径 / `--manifest-path`。工作目录:`/Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl`。

---

## Task 1: 抓取真实 Responses fixture + 确认 multi-agent 工具支持

**Files:**
- Create: `tests/fixtures/responses_search.json`(真实 expert+web+x 返回)
- Create: `tests/fixtures/responses_search_multiagent.json`(heavy/multi-agent 返回,供确认)

- [ ] **Step 1: 取出本地 access token(不要打印 token)**

用户已 `grokx login`,凭证在 `~/.grokx/auth.json`。提取 access_token 到 shell 变量:

```bash
TOKEN=$(python3 -c "import json,os;print(json.load(open(os.path.expanduser('~/.grokx/auth.json')))['access_token'])")
```

- [ ] **Step 2: 真实调用 expert 档(grok-4.3 + web+x),保存完整返回**

```bash
mkdir -p /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl/tests/fixtures
curl -sS --max-time 180 https://api.x.ai/v1/responses \
  -H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
  -d '{"model":"grok-4.3","instructions":"You are a research assistant. Use web/X search to answer with up-to-date facts. Be concise. Always cite sources.","input":[{"role":"user","content":"What is the latest stable Rust release version and its release date?"}],"tools":[{"type":"web_search"},{"type":"x_search"}],"reasoning":{"effort":"high"},"stream":false}' \
  -o /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl/tests/fixtures/responses_search.json
```

Expected: HTTP 成功,文件为合法 JSON。用 `python3 -m json.tool tests/fixtures/responses_search.json | head -60` 查看结构。

- [ ] **Step 3: 记录关键结构**

检查并在任务报告中说明:正文文本在哪个路径(预期 `output[].content[]` 中 `type=="output_text"` 的 `.text`,或顶层 `output_text`);来源 URL 在哪(预期 `content[].annotations[]` 中 `type` 含 `url_citation` 的 `.url`/`.title`,或顶层 `citations`)。这些发现供 Task 3 校准解析器。

- [ ] **Step 4: 确认 multi-agent 模型支持工具(heavy 档)**

```bash
curl -sS --max-time 240 https://api.x.ai/v1/responses \
  -H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
  -d '{"model":"grok-4.20-multi-agent-0309","instructions":"Be concise. Cite sources.","input":[{"role":"user","content":"What are the latest AI model releases this week?"}],"tools":[{"type":"web_search"},{"type":"x_search"}],"reasoning":{"effort":"high"},"stream":false}' \
  -o /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl/tests/fixtures/responses_search_multiagent.json
```

Expected: 成功返回。若返回错误(模型不支持工具或不接受 reasoning),记录错误内容并在报告里标注(controller 会据此决定 heavy 档是否回退为 `grok-4.3` high effort)。

- [ ] **Step 5: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add tests/fixtures/responses_search.json tests/fixtures/responses_search_multiagent.json
git commit -m "test: capture real xAI Responses search fixtures"
```

**Report:** 两个 fixture 是否成功;expert fixture 中正文与来源 URL 的确切 JSON 路径;multi-agent 是否支持工具(成功/失败与错误信息)。**不要在报告里粘贴 token。**

---

## Task 2: search 模块骨架 —— Depth/Sources/build_request

**Files:**
- Create: `src/search.rs`
- Modify: `src/lib.rs`(加 `pub mod search;`)
- Modify: `src/config.rs`(加 `MULTI_AGENT_MODEL` 常量)

- [ ] **Step 1: 加 config 常量**

在 `src/config.rs` 的常量区(`DEFAULT_MODEL` 附近)加:

```rust
pub const MULTI_AGENT_MODEL: &str = "grok-4.20-multi-agent-0309";
```

- [ ] **Step 2: 写失败测试(放在 `src/search.rs` 末尾)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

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
}
```

- [ ] **Step 3: 运行,确认 FAIL**

Run: `cargo test search::tests` → FAIL(`build_request`/`Depth`/`Sources` 未定义)。

- [ ] **Step 4: 实现(放在 `src/search.rs` 顶部,测试模块之上)**

```rust
use serde_json::{json, Value};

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
```

Add `pub mod search;` to `src/lib.rs`.

- [ ] **Step 5: 运行,确认 PASS**

Run: `cargo test search::tests`(3 个)然后 `cargo test`(全量保持绿)。

- [ ] **Step 6: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add src/search.rs src/lib.rs src/config.rs
git commit -m "feat: search request builder (depth -> model/effort/tools)"
```

---

## Task 3: 解析 + Markdown 渲染(基于真实 fixture)

**Files:**
- Modify: `src/search.rs`

- [ ] **Step 1: 写失败测试**(追加到 `src/search.rs` 的 `mod tests` 内)

```rust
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
                {"type":"url_citation","url":"https://x.com/1","title":"t"},
                {"type":"url_citation","url":"https://x.com/1","title":"t"}
              ]}]}]
        });
        let r = parse_response(&v);
        assert_eq!(r.citations.len(), 1);
        assert_eq!(r.answer, "hi");
    }
```

- [ ] **Step 2: 运行,确认 FAIL**

Run: `cargo test search::tests` → FAIL(`parse_response`/`render_markdown`/`SearchResult`/`Citation` 未定义)。

- [ ] **Step 3: 实现**(加到 `src/search.rs`,测试模块之上)

```rust
use std::collections::HashSet;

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

    // 1) 优先用顶层便捷字段 output_text(若为字符串)。
    if let Some(t) = v.get("output_text").and_then(|x| x.as_str()) {
        answer.push_str(t);
    }

    // 2) 遍历 output[].content[]:取 output_text 正文 + annotations 引用。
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

    // 3) 兜底:annotations 没给出引用时,递归扫描像引用的对象。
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
                && (map.get("type").and_then(|t| t.as_str())
                        .map(|t| t.contains("citation") || t.contains("url"))
                        .unwrap_or(false)
                    || map.contains_key("title"));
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

pub fn render_markdown(r: &SearchResult) -> String {
    let mut out = String::new();
    out.push_str(&r.answer);
    if !r.citations.is_empty() {
        out.push_str("\n\n## 来源\n");
        for (i, c) in r.citations.iter().enumerate() {
            let label = c.title.clone().unwrap_or_else(|| c.url.clone());
            out.push_str(&format!("{}. [{}]({})\n", i + 1, label, c.url));
        }
    }
    out
}
```

- [ ] **Step 4: 运行,确认 PASS**

Run: `cargo test search::tests`。
- 若 `parses_answer_and_citations_from_real_fixture` 失败:打开 `tests/fixtures/responses_search.json` 查看真实结构(Task 1 报告里也有路径),据此微调 `parse_response` 的遍历路径——目标是抽出助手正文文本与来源 URL。不要削弱去重/渲染逻辑。
- 然后 `cargo test` 全量。

- [ ] **Step 5: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add src/search.rs
git commit -m "feat: parse Responses output into answer + citations, render markdown"
```

---

## Task 4: search_core(async HTTP)+ wiremock 集成测试

**Files:**
- Modify: `src/search.rs`
- Create: `tests/search_core.rs`

- [ ] **Step 1: 写失败集成测试** `tests/search_core.rs`

```rust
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
```

- [ ] **Step 2: 运行,确认 FAIL**

Run: `cargo test --test search_core` → FAIL(`search_core` 未定义)。

- [ ] **Step 3: 实现 `search_core`**(加到 `src/search.rs`)

```rust
/// 可测核心:用给定 client/base/token 调 Responses 并渲染 Markdown。
pub async fn search_core(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    query: &str,
    depth: Depth,
    sources: &Sources,
) -> anyhow::Result<String> {
    let body = build_request(query, depth, sources);
    let resp = client
        .post(format!("{base_url}/responses"))
        .header("authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await?;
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
```

- [ ] **Step 4: 运行,确认 PASS**

Run: `cargo test --test search_core`(2 个)然后 `cargo test` 全量。

- [ ] **Step 5: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add src/search.rs tests/search_core.rs
git commit -m "feat: search_core async caller with token injection and error handling"
```

---

## Task 5: run_search + CLI Search 子命令接线

**Files:**
- Modify: `src/search.rs`(加 `run_search`)
- Modify: `src/cli.rs`(加 `DepthArg` + `Search` 变体)
- Modify: `src/main.rs`(分发 `Search`)

- [ ] **Step 1: 加 `run_search` 到 `src/search.rs`**

```rust
/// 编排:取(自动刷新的)token,调用 search_core,打印 Markdown。
pub async fn run_search(query: String, depth: Depth, sources: Sources) -> anyhow::Result<()> {
    if !sources.web && !sources.x {
        anyhow::bail!("至少需要启用一个搜索源(不要同时 --no-web 和 --no-x)");
    }
    let client = reqwest::Client::new();
    let tokens = crate::tokens::TokenManager::from_disk(client.clone()).await?;
    let token = tokens.valid_access_token().await?;
    let md = search_core(
        &client,
        crate::config::UPSTREAM_BASE_URL,
        &token,
        &query,
        depth,
        &sources,
    )
    .await?;
    println!("{md}");
    Ok(())
}
```

- [ ] **Step 2: 加 CLI 定义到 `src/cli.rs`**

在 `Command` 枚举里新增一个变体:

```rust
    /// 用 Grok 联网搜索并汇总(给 agent 当工具用)
    Search {
        /// 搜索问题(用引号包住整句)
        query: String,
        /// 深度档:fast / expert(默认)/ heavy(多 agent)
        #[arg(long, value_enum, default_value_t = DepthArg::Expert)]
        depth: DepthArg,
        /// 关闭网页搜索(默认开)
        #[arg(long)]
        no_web: bool,
        /// 关闭 X 搜索(默认开)
        #[arg(long)]
        no_x: bool,
    },
```

并在 `src/cli.rs` 顶层(`Command` 之外)加 `DepthArg` 及转换、以及 `run_search` 包装:

```rust
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum DepthArg {
    Fast,
    Expert,
    Heavy,
}

impl From<DepthArg> for crate::search::Depth {
    fn from(d: DepthArg) -> Self {
        match d {
            DepthArg::Fast => crate::search::Depth::Fast,
            DepthArg::Expert => crate::search::Depth::Expert,
            DepthArg::Heavy => crate::search::Depth::Heavy,
        }
    }
}

pub async fn run_search(query: String, depth: DepthArg, no_web: bool, no_x: bool) -> Result<()> {
    let sources = crate::search::Sources { web: !no_web, x: !no_x };
    crate::search::run_search(query, depth.into(), sources).await
}
```

(注:`src/cli.rs` 顶部已 `use anyhow::{bail, Result};`,故 `Result` 可用。)

- [ ] **Step 3: 分发 `Search` 到 `src/main.rs`**

在 `match cli.command { ... }` 里新增一臂:

```rust
        Command::Search { query, depth, no_web, no_x } => {
            cli::run_search(query, depth, no_web, no_x).await
        }
```

- [ ] **Step 4: 编译与 CLI 形状验证**

Run: `cargo build` 然后 `cargo test`(全量须绿)。
Run: `cargo run -- search --help` → 显示 `--depth`(fast/expert/heavy)、`--no-web`、`--no-x`。
Run: `cargo run -- search "x" --no-web --no-x` → 应报「至少需要启用一个搜索源」(无需登录即可触发该校验?注意:`run_search` 会先做源校验再取 token,故该错误先于登录检查出现)。

- [ ] **Step 5: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add src/search.rs src/cli.rs src/main.rs
git commit -m "feat: grokx search subcommand wiring (depth + source flags)"
```

---

## Task 6: Claude Code Skill + Codex 接入说明 + README

**Files:**
- Create: `skills/grok-search/SKILL.md`
- Create: `docs/codex-grok-search.md`
- Modify: `README.md`

- [ ] **Step 1: 创建 `skills/grok-search/SKILL.md`**

````markdown
---
name: grok-search
description: Use when you need current or up-to-date information from the web or X (Twitter) beyond your knowledge cutoff — recent events, latest releases, real-time facts, library changelogs, breaking news. Runs Grok live search via the grokx CLI and returns a concise summary with source links.
---

# Grok Search

When you need fresh information from the web or X, call the `grokx` CLI:

```bash
grokx search "<a specific, self-contained query>" [--depth fast|expert|heavy] [--no-x] [--no-web]
```

## When to use which depth
- `--depth fast` — quick lookups (single agent, low effort).
- `--depth expert` (default) — deeper research, single agent. Good default.
- `--depth heavy` — hard or broad questions; multiple Grok agents collaborate. Slower and more expensive — use sparingly.

## Sources
Both web and X are searched by default. Use `--no-x` to skip X/Twitter, `--no-web` to skip the web.

## Output
The command prints a Markdown summary followed by a `## 来源` section listing source URLs. Read the summary and cite the relevant sources in your answer to the user.

## Prerequisite
The user must have authenticated once with `grokx login`. If the command errors with "not logged in", tell the user to run `grokx login`.
````

- [ ] **Step 2: 创建 `docs/codex-grok-search.md`**

````markdown
# 在 Codex 中使用 grokx 搜索

Codex 没有 Claude Code 那样的 Skill 机制,但它可以直接运行 shell 命令。把下面这段加进你项目的 `AGENTS.md`,Codex 就会在需要联网信息时调用 grokx 搜索:

```markdown
## 联网搜索(grokx)
当需要超出你知识范围的最新网络/X 信息(近期事件、最新版本、实时事实、库更新日志、新闻)时,运行:

`grokx search "<具体查询>" [--depth fast|expert|heavy]`

它会返回 Markdown 摘要 + `## 来源` URL 列表。默认搜 web 与 X;`--no-x`/`--no-web` 可关闭其一。
深度:`fast` 快查、`expert`(默认)深挖、`heavy` 多 agent(慢且贵,谨慎用)。
首次使用前需运行一次 `grokx login`。
```

## 直接命令行用法
```bash
grokx search "2026 年 Rust 异步运行时有哪些新进展?" --depth expert
```
````

- [ ] **Step 3: 在 `README.md` 增加 search 小节**(追加到现有内容末尾之前的合适位置)

```markdown
## 搜索(给 agent 当工具)

用 Grok 的联网搜索能力查资料并汇总:

```bash
grokx search "<查询>" [--depth fast|expert|heavy] [--no-x] [--no-web]
```

- 默认 `--depth expert`、同时搜 web 与 X;输出 Markdown 摘要 + 来源链接。
- **Claude Code**:把 `skills/grok-search/` 复制到 `~/.claude/skills/`(或项目 `.claude/skills/`),Claude 需要联网信息时会自动调用。
- **Codex**:见 [docs/codex-grok-search.md](docs/codex-grok-search.md),把片段加进 `AGENTS.md`。
```

- [ ] **Step 4: 校验**

Run: `cargo test`(确保未破坏任何东西;本任务只加文档)。检查三个文件存在且 frontmatter 合法(`name`/`description`)。

- [ ] **Step 5: Commit**

```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add skills/grok-search/SKILL.md docs/codex-grok-search.md README.md
git commit -m "docs: add Claude Code skill and Codex integration for grokx search"
```

---

## Task 7: 全量测试 + 真实端到端冒烟

**Files:** 无(验证任务)

- [ ] **Step 1: 全量测试**

Run: `cargo test`。Expected:全绿(既有 71 + 本期 search 单元/集成新增,均通过)。

- [ ] **Step 2: 真实端到端(需已 `grokx login`)**

Run(给足时间,high effort 可能数十秒):
```bash
cargo run --quiet -- search "What is the latest stable Rust version?" --depth expert
```
Expected:打印一段中/英文摘要 + `## 来源` 列表,来源是真实 URL。

可选再测 heavy(若 Task 1 确认 multi-agent 支持工具):
```bash
cargo run --quiet -- search "本周有哪些值得关注的 AI 模型发布?" --depth heavy
```

- [ ] **Step 3: 记录结果**

在报告里说明真实搜索是否成功、来源是否提取正确;若 heavy 不可用,说明现象(controller 决定是否回退)。

- [ ] **Step 4: Commit(若有微调)**

仅当为通过真实冒烟而对解析器做了微调时才提交:
```bash
cd /Users/jaymie/projects/grokx/.claude/worktrees/grokx-impl
git add -A && git commit -m "fix: adjust search parsing per real E2E"
```

---

## Self-Review 结论

- **Spec 覆盖**:CLI 命令(Task 5)、depth→模型/effort 映射(Task 2)、Responses 请求(Task 2)、解析+Markdown(Task 3)、search_core/run_search(Task 4/5)、Claude Code Skill(Task 6)、Codex 说明(Task 6)、错误处理(Task 4 的 403/非2xx/空响应;Task 5 的源校验/未登录经 TokenManager)、测试(各任务)、真实 fixture(Task 1)、E2E(Task 7)——均有对应任务。
- **Placeholder 扫描**:无 TBD/TODO;所有步骤含完整代码与命令。Task 3 Step 4 的「据 fixture 微调」是真实自适应指令(防御式解析器已是完整可编译代码),非占位。
- **类型一致性**:`Depth`(Fast/Expert/Heavy)、`Sources{web,x}`、`Citation{url,title}`、`SearchResult{answer,citations}`、`build_request`/`parse_response`/`render_markdown`/`search_core`/`run_search`(search.rs)、`DepthArg`+`From<DepthArg> for Depth`+`cli::run_search`(cli.rs)在各任务间签名一致。
- **依赖顺序**:Task 1(fixture)先于 Task 3(用 fixture 的解析测试);Task 2(类型/build_request)先于 Task 3/4。
- **风险**:multi-agent 是否支持工具由 Task 1 确认;若不支持,controller 决定 heavy 回退 `grok-4.3` high effort(改 `Depth::Heavy::model()` 即可)。Responses 返回结构以 Task 1 真实 fixture 为准,解析器防御式实现。
