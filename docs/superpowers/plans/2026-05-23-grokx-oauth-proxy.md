# grokx OAuth 本地代理 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 构建 `grokx`——一个 Rust 单一二进制:`grokx login` 用 OAuth PKCE 登录 xAI 并存 token,`grokx serve` 跑本地代理,自动注入/刷新 token,同时暴露 OpenAI(给 Codex)与 Anthropic(给 Claude Code)两套兼容端点。

**Architecture:** vendor `anthropic-proxy-rs`(MIT)的纯翻译函数与类型(`error.rs` / `models/*` / `translate/*`),外面套自己的 OAuth、token 管理和 axum 代理处理器,把上游 HTTP 调用换成"注入刷新 OAuth token 的客户端"。翻译层是纯函数且自带测试;我们只写鉴权与 HTTP 胶水。

**Tech Stack:** Rust 2021、tokio、axum 0.7、reqwest 0.12、serde、clap 4、sha2/base64/rand/url(手写 PKCE)、wiremock(测试)。

**关键事实(已核实):**
- 授权端点 `https://auth.x.ai/oauth2/authorize`;OIDC discovery `https://auth.x.ai/.well-known/openid-configuration`(取 token 端点);上游 `https://api.x.ai/v1`。
- 公开 client_id(非机密)`b1a00492-073a-47ea-816f-4c329264a828`;scope `openid profile email offline_access grok-cli:access api:access`;回调 `http://127.0.0.1:56121/callback`。
- 授权额外参数:`state`、`nonce`、`plan=generic`、`referrer=hermes-agent`;PKCE `S256`,verifier=48 字节随机 base64url。
- 刷新提前量 120s;回调超时 180s;默认模型 `grok-4.3`。
- vendored 源固定 commit:`b53cccbc6ecc4cac2af72902b9ed63b481aab0fd`。

**vendored 公开接口(实现时据此对接):**
- `translate::pipeline::translate_request(req: anthropic::AnthropicRequest, policy: &TranslationPolicy) -> ProxyResult<openai::OpenAIRequest>`
- `translate::pipeline::translate_response(resp: openai::OpenAIResponse, fallback_model: &str) -> ProxyResult<anthropic::AnthropicResponse>`
- `struct TranslationPolicy { reasoning_model: Option<String>, completion_model: Option<String>, model_map: BTreeMap<String,String>, ignore_terms: Vec<String> }`
- `translate::stream::initial_state(fallback_model: String) -> StreamState`
- `translate::stream::translate_chunk(&mut StreamState, &openai::StreamChunk) -> Vec<anthropic::StreamEvent>`
- `translate::stream::translate_done(&mut StreamState) -> Vec<anthropic::StreamEvent>`
- `anthropic::StreamEvent`:实现 `Serialize` 且有 `.event_type() -> &str`。
- `openai::OpenAIRequest`(字段含 `model: String`, `stream: Option<bool>`)、`openai::OpenAIResponse`、`openai::StreamChunk`。
- `error::{ProxyError, ProxyResult}`:`ProxyError` 实现 `IntoResponse`(Transform→400、Upstream→502)。

---

## Task 1: 项目脚手架与依赖

**Files:**
- Create: `Cargo.toml`
- Create: `src/main.rs`
- Create: `.gitignore`

- [ ] **Step 1: 创建 Cargo.toml**

```toml
[package]
name = "grokx"
version = "0.1.0"
edition = "2021"
license = "MIT"
description = "Local OAuth proxy for xAI Grok subscriptions (OpenAI + Anthropic compatible)"

[[bin]]
name = "grokx"
path = "src/main.rs"

[dependencies]
tokio = { version = "1", features = ["rt-multi-thread", "macros", "signal", "net", "io-util", "time"] }
axum = { version = "0.7", features = ["http2"] }
reqwest = { version = "0.12", features = ["json", "stream", "rustls-tls"], default-features = false }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
futures = "0.3"
tokio-stream = "0.1"
async-stream = "0.3"
bytes = "1"
clap = { version = "4", features = ["derive"] }
thiserror = "2"
anyhow = "1"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
dirs = "5"
sha2 = "0.10"
base64 = "0.22"
rand = "0.8"
url = "2"
open = "5"

[dev-dependencies]
wiremock = "0.6"
tower = { version = "0.5", features = ["util"] }

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

- [ ] **Step 2: 创建 .gitignore**

```gitignore
/target
**/*.rs.bk
```

- [ ] **Step 3: 创建最小可编译 main.rs**

```rust
fn main() {
    println!("grokx");
}
```

- [ ] **Step 4: 编译验证**

Run: `cargo build`
Expected: 成功编译(首次会拉取依赖)。

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock src/main.rs .gitignore
git commit -m "chore: scaffold grokx crate with dependencies"
```

---

## Task 2: Vendor 翻译引擎(纯函数 + 类型 + 错误)

**Files:**
- Create: `src/error.rs`, `src/models/mod.rs`, `src/models/anthropic.rs`, `src/models/openai.rs`, `src/translate/mod.rs`, `src/translate/core.rs`, `src/translate/pipeline.rs`, `src/translate/stream.rs`(均从上游下载)
- Create: `NOTICE`
- Modify: `src/main.rs`

- [ ] **Step 1: 下载 vendored 文件(固定 commit,逐字保留)**

Run(逐条执行;`SHA` 已固定以保证可复现):

```bash
SHA=b53cccbc6ecc4cac2af72902b9ed63b481aab0fd
mkdir -p src/models src/translate
for f in error.rs models/mod.rs models/anthropic.rs models/openai.rs translate/mod.rs translate/core.rs translate/pipeline.rs translate/stream.rs; do
  gh api "repos/m0n0x41d/anthropic-proxy-rs/contents/src/$f?ref=$SHA" --jq .content | base64 -d > "src/$f"
done
wc -l src/error.rs src/models/*.rs src/translate/*.rs
```

Expected: 8 个文件均非空(error ~120 行、models 较大、translate/stream ~400 行含测试)。

- [ ] **Step 2: 在每个 vendored 文件顶部加来源标注**

在以上 8 个文件的第一行前插入(保留原内容不变):

```rust
// VENDORED from https://github.com/m0n0x41d/anthropic-proxy-rs @ b53cccb (MIT). Do not edit; re-sync from upstream.
```

- [ ] **Step 3: 创建 NOTICE(保留 MIT 署名)**

```text
This product vendors source files from anthropic-proxy-rs
(https://github.com/m0n0x41d/anthropic-proxy-rs), licensed under the MIT License.

Vendored files: src/error.rs, src/models/*.rs, src/translate/*.rs
Pinned commit: b53cccbc6ecc4cac2af72902b9ed63b481aab0fd

Copyright (c) m0n0x41d <zakutnii.ivan@gmail.com>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

- [ ] **Step 4: 在 main.rs 声明模块**

`src/main.rs` 内容替换为:

```rust
mod error;
mod models;
mod translate;

fn main() {
    println!("grokx");
}
```

- [ ] **Step 5: 运行 vendored 自带测试验证编译与正确性**

Run: `cargo test`
Expected: PASS。vendored 的 `error.rs`、`translate/stream.rs` 自带单元测试全部通过(若编译报 unused warning 可忽略)。

- [ ] **Step 6: Commit**

```bash
git add src/error.rs src/models src/translate src/main.rs NOTICE
git commit -m "feat: vendor anthropic<->openai translation engine (MIT)"
```

---

## Task 3: 配置常量与路径(config.rs)

**Files:**
- Create: `src/config.rs`
- Modify: `src/main.rs`(加 `mod config;`)

- [ ] **Step 1: 写失败测试**

在 `src/config.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_uri_uses_loopback_port() {
        assert_eq!(redirect_uri(), "http://127.0.0.1:56121/callback");
    }

    #[test]
    fn default_model_is_grok() {
        assert_eq!(DEFAULT_MODEL, "grok-4.3");
    }

    #[test]
    fn auth_file_under_grokx_dir() {
        let p = auth_file_path().unwrap();
        assert!(p.ends_with(".grokx/auth.json"));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test config::tests`
Expected: FAIL(`redirect_uri` / `auth_file_path` 未定义)。

- [ ] **Step 3: 实现 config.rs**

在 `src/config.rs` 顶部:

```rust
use std::path::PathBuf;

pub const OAUTH_AUTHORIZE_URL: &str = "https://auth.x.ai/oauth2/authorize";
pub const OAUTH_DISCOVERY_URL: &str = "https://auth.x.ai/.well-known/openid-configuration";
pub const OAUTH_CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
pub const OAUTH_SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
pub const REDIRECT_HOST: &str = "127.0.0.1";
pub const REDIRECT_PORT: u16 = 56121;
pub const REDIRECT_PATH: &str = "/callback";

pub const UPSTREAM_BASE_URL: &str = "https://api.x.ai/v1";
pub const DEFAULT_MODEL: &str = "grok-4.3";

pub const REFRESH_SKEW_SECS: u64 = 120;
pub const CALLBACK_TIMEOUT_SECS: u64 = 180;
pub const DEFAULT_SERVE_PORT: u16 = 8787;

pub fn redirect_uri() -> String {
    format!("http://{}:{}{}", REDIRECT_HOST, REDIRECT_PORT, REDIRECT_PATH)
}

/// ~/.grokx 目录,必要时创建(权限 0700)。
pub fn grokx_dir() -> anyhow::Result<PathBuf> {
    let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("cannot determine home dir"))?;
    let dir = home.join(".grokx");
    if !dir.exists() {
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(dir)
}

pub fn auth_file_path() -> anyhow::Result<PathBuf> {
    Ok(grokx_dir()?.join("auth.json"))
}
```

- [ ] **Step 4: 声明模块并运行测试**

`src/main.rs` 顶部加 `mod config;`。

Run: `cargo test config::tests`
Expected: PASS。

- [ ] **Step 5: Commit**

```bash
git add src/config.rs src/main.rs
git commit -m "feat: add config constants and grokx paths"
```

---

## Task 4: PKCE 与授权 URL 与回调解析(纯函数)

**Files:**
- Create: `src/auth/mod.rs`, `src/auth/oauth.rs`
- Modify: `src/main.rs`(加 `mod auth;`)

- [ ] **Step 1: 写失败测试**

在 `src/auth/oauth.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};

    #[test]
    fn pkce_challenge_is_sha256_of_verifier() {
        let p = generate_pkce();
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()));
        assert_eq!(p.challenge, expected);
        assert!(p.verifier.len() >= 43); // 48 bytes base64url, no padding
    }

    #[test]
    fn authorize_url_contains_required_params() {
        let url = build_authorize_url("chal123", "state123", "nonce123");
        assert!(url.starts_with(crate::config::OAUTH_AUTHORIZE_URL));
        for needle in [
            "response_type=code",
            "client_id=b1a00492",
            "code_challenge=chal123",
            "code_challenge_method=S256",
            "state=state123",
            "nonce=nonce123",
            "plan=generic",
            "referrer=hermes-agent",
        ] {
            assert!(url.contains(needle), "missing {needle} in {url}");
        }
    }

    #[test]
    fn parse_callback_accepts_full_url() {
        let got = parse_callback("http://127.0.0.1:56121/callback?code=abc&state=s1", "s1").unwrap();
        assert_eq!(got, "abc");
    }

    #[test]
    fn parse_callback_accepts_bare_code() {
        let got = parse_callback("abc", "s1").unwrap();
        assert_eq!(got, "abc");
    }

    #[test]
    fn parse_callback_rejects_state_mismatch() {
        assert!(parse_callback("http://x/cb?code=abc&state=WRONG", "s1").is_err());
    }

    #[test]
    fn parse_callback_surfaces_oauth_error() {
        let err = parse_callback("http://x/cb?error=access_denied", "s1").unwrap_err();
        assert!(err.to_string().contains("access_denied"));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test auth::oauth::tests`
Expected: FAIL(函数未定义)。

- [ ] **Step 3: 实现纯函数**

`src/auth/mod.rs`:

```rust
pub mod oauth;
```

`src/auth/oauth.rs` 顶部:

```rust
use crate::config;
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use sha2::{Digest, Sha256};

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub fn generate_pkce() -> Pkce {
    let mut buf = [0u8; 48];
    rand::thread_rng().fill_bytes(&mut buf);
    let verifier = URL_SAFE_NO_PAD.encode(buf);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Pkce { verifier, challenge }
}

pub fn random_token() -> String {
    let mut buf = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn build_authorize_url(challenge: &str, state: &str, nonce: &str) -> String {
    let mut url = url::Url::parse(config::OAUTH_AUTHORIZE_URL).expect("valid authorize url");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", config::OAUTH_CLIENT_ID)
        .append_pair("redirect_uri", &config::redirect_uri())
        .append_pair("scope", config::OAUTH_SCOPE)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("nonce", nonce)
        .append_pair("plan", "generic")
        .append_pair("referrer", "hermes-agent");
    url.to_string()
}

/// 接受完整回调 URL 或裸 code。校验 state(若 URL 带 state)。
pub fn parse_callback(input: &str, expected_state: &str) -> Result<String> {
    let raw = input.trim();
    if raw.is_empty() {
        bail!("empty callback input");
    }
    if let Ok(url) = url::Url::parse(raw) {
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        if let Some(err) = q.get("error") {
            let desc = q.get("error_description").cloned().unwrap_or_else(|| err.clone());
            bail!("OAuth error: {desc}");
        }
        let code = q.get("code").cloned().ok_or_else(|| anyhow!("missing code in callback"))?;
        let state = q.get("state").cloned().unwrap_or_default();
        if state != expected_state {
            bail!("OAuth state mismatch");
        }
        return Ok(code);
    }
    // 裸 code:沿用本地 state。
    Ok(raw.to_string())
}
```

- [ ] **Step 4: 声明模块并运行测试**

`src/main.rs` 顶部加 `mod auth;`。

Run: `cargo test auth::oauth::tests`
Expected: PASS(6 个测试)。

- [ ] **Step 5: Commit**

```bash
git add src/auth src/main.rs
git commit -m "feat: PKCE generation, authorize URL, callback parsing"
```

---

## Task 5: Discovery、code 换 token、refresh(HTTP)

**Files:**
- Modify: `src/auth/oauth.rs`

- [ ] **Step 1: 写失败测试(用 wiremock 模拟 token 端点)**

在 `src/auth/oauth.rs` 的 `mod tests` 内追加:

```rust
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn exchange_code_parses_tokens() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "at1", "refresh_token": "rt1",
                "expires_in": 3600, "token_type": "Bearer"
            })))
            .mount(&server)
            .await;

        let client = reqwest::Client::new();
        let endpoint = format!("{}/oauth2/token", server.uri());
        let tok = exchange_code(&client, &endpoint, "code1", "verifier1", "chal1")
            .await
            .unwrap();
        assert_eq!(tok.access_token, "at1");
        assert_eq!(tok.refresh_token, "rt1");
        assert!(tok.expires_at > 0);
    }

    #[tokio::test]
    async fn refresh_tokens_keeps_old_refresh_when_missing() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "at2", "expires_in": 3600, "token_type": "Bearer"
            })))
            .mount(&server)
            .await;

        let client = reqwest::Client::new();
        let endpoint = format!("{}/oauth2/token", server.uri());
        let tok = refresh_tokens(&client, &endpoint, "old_refresh").await.unwrap();
        assert_eq!(tok.access_token, "at2");
        assert_eq!(tok.refresh_token, "old_refresh"); // 回退保留旧 refresh
    }
```

注意:`TokenSet` 在 Task 6 定义。本任务先在 `oauth.rs` 顶部临时 `use crate::auth::store::TokenSet;` —— 但 store 尚未建。**因此先做 Task 6 的 Step 3(定义 TokenSet 结构),再回到本任务。** 为避免乱序,本任务实现里直接引用 `crate::auth::store::TokenSet`,实现顺序为:先建 Task 6 的 `store.rs` 结构,再编译本任务。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test auth::oauth::tests::exchange_code_parses_tokens`
Expected: FAIL(`exchange_code` 未定义)。

- [ ] **Step 3: 实现 HTTP 函数**

在 `src/auth/oauth.rs` 顶部 `use` 区追加:

```rust
use crate::auth::store::TokenSet;
use std::time::{SystemTime, UNIX_EPOCH};
```

追加函数:

```rust
fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[derive(serde::Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    id_token: Option<String>,
    token_type: Option<String>,
}

/// 通过 OIDC discovery 取 token_endpoint,并校验 host 属于 .x.ai 且 https。
pub async fn discover_token_endpoint(client: &reqwest::Client) -> Result<String> {
    let resp = client
        .get(config::OAUTH_DISCOVERY_URL)
        .header("accept", "application/json")
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("OIDC discovery failed: HTTP {}", resp.status());
    }
    let v: serde_json::Value = resp.json().await?;
    let endpoint = v
        .get("token_endpoint")
        .and_then(|t| t.as_str())
        .ok_or_else(|| anyhow!("discovery missing token_endpoint"))?
        .to_string();
    validate_xai_endpoint(&endpoint)?;
    Ok(endpoint)
}

fn validate_xai_endpoint(endpoint: &str) -> Result<()> {
    let url = url::Url::parse(endpoint)?;
    if url.scheme() != "https" {
        bail!("token endpoint not https: {endpoint}");
    }
    let host = url.host_str().unwrap_or("").to_lowercase();
    if host != "x.ai" && !host.ends_with(".x.ai") {
        bail!("token endpoint host not on x.ai: {host}");
    }
    Ok(())
}

async fn post_token(client: &reqwest::Client, endpoint: &str, form: &[(&str, &str)], fallback_refresh: &str) -> Result<TokenSet> {
    let started = now_secs();
    let resp = client
        .post(endpoint)
        .header("accept", "application/json")
        .form(form)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        bail!("token request failed (HTTP {status}): {text}");
    }
    let parsed: TokenResponse =
        serde_json::from_str(&text).map_err(|e| anyhow!("token response not JSON: {e}"))?;
    let refresh_token = parsed.refresh_token.unwrap_or_else(|| fallback_refresh.to_string());
    if refresh_token.is_empty() {
        bail!("token response missing refresh_token");
    }
    Ok(TokenSet {
        access_token: parsed.access_token,
        refresh_token,
        expires_at: started + parsed.expires_in.unwrap_or(3600),
        id_token: parsed.id_token,
        token_type: parsed.token_type.unwrap_or_else(|| "Bearer".to_string()),
    })
}

pub async fn exchange_code(
    client: &reqwest::Client,
    token_endpoint: &str,
    code: &str,
    verifier: &str,
    challenge: &str,
) -> Result<TokenSet> {
    let redirect = config::redirect_uri();
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect.as_str()),
        ("client_id", config::OAUTH_CLIENT_ID),
        ("code_verifier", verifier),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    post_token(client, token_endpoint, &form, "").await
}

pub async fn refresh_tokens(
    client: &reqwest::Client,
    token_endpoint: &str,
    refresh_token: &str,
) -> Result<TokenSet> {
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", config::OAUTH_CLIENT_ID),
        ("refresh_token", refresh_token),
    ];
    post_token(client, token_endpoint, &form, refresh_token).await
}
```

- [ ] **Step 4: 运行测试**

Run: `cargo test auth::oauth::tests`
Expected: PASS(含 Task 4 的 6 个 + 本任务 2 个)。需先完成 Task 6 的结构定义才能编译;若编译报 `store` 未找到,先执行 Task 6 Step 1–3。

- [ ] **Step 5: Commit**

```bash
git add src/auth/oauth.rs
git commit -m "feat: OIDC discovery, code exchange, token refresh"
```

---

## Task 6: Token 存储(store.rs)

**Files:**
- Create: `src/auth/store.rs`
- Modify: `src/auth/mod.rs`(加 `pub mod store;`)

- [ ] **Step 1: 写失败测试**

在 `src/auth/store.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    fn sample() -> TokenSet {
        TokenSet {
            access_token: "at".into(),
            refresh_token: "rt".into(),
            expires_at: now() + 3600,
            id_token: None,
            token_type: "Bearer".into(),
        }
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = std::env::temp_dir().join(format!("grokx-test-{}", random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auth.json");
        save_to(&path, &sample()).unwrap();
        let loaded = load_from(&path).unwrap();
        assert_eq!(loaded.access_token, "at");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn saved_file_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("grokx-test-{}", random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auth.json");
        save_to(&path, &sample()).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn is_expired_respects_skew() {
        let mut t = sample();
        t.expires_at = now() + 60; // 60s 后过期
        assert!(t.is_expired(120)); // skew 120s -> 视为已过期
        assert!(!t.is_expired(10));
    }

    fn random_suffix() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test auth::store::tests`
Expected: FAIL(`TokenSet` 未定义)。

- [ ] **Step 3: 实现 store.rs**

```rust
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64, // unix 秒
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    #[serde(default = "default_token_type")]
    pub token_type: String,
}

fn default_token_type() -> String {
    "Bearer".to_string()
}

impl TokenSet {
    /// now + skew >= expires_at 时视为(将)过期。
    pub fn is_expired(&self, skew_secs: u64) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        now + skew_secs >= self.expires_at
    }
}

pub fn save_to(path: &Path, tokens: &TokenSet) -> Result<()> {
    let json = serde_json::to_string_pretty(tokens)?;
    std::fs::write(path, json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_from(path: &Path) -> Result<TokenSet> {
    let data = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

/// 默认路径(~/.grokx/auth.json)的便捷封装。
pub fn save(tokens: &TokenSet) -> Result<()> {
    save_to(&crate::config::auth_file_path()?, tokens)
}

pub fn load() -> Result<TokenSet> {
    load_from(&crate::config::auth_file_path()?)
}

pub fn delete() -> Result<()> {
    let path = crate::config::auth_file_path()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
```

`src/auth/mod.rs` 改为:

```rust
pub mod oauth;
pub mod store;
```

- [ ] **Step 4: 运行测试**

Run: `cargo test auth::store::tests`
Expected: PASS(4 个测试)。同时 `cargo test auth::oauth::tests` 应一并通过(Task 5 现在可编译)。

- [ ] **Step 5: Commit**

```bash
git add src/auth/store.rs src/auth/mod.rs src/auth/oauth.rs
git commit -m "feat: token storage with 0600 perms and expiry check"
```

---

## Task 7: TokenManager(自动刷新)

**Files:**
- Create: `src/tokens.rs`
- Modify: `src/main.rs`(加 `mod tokens;`)

- [ ] **Step 1: 写失败测试**

在 `src/tokens.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::store::TokenSet;
    use std::time::{SystemTime, UNIX_EPOCH};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    fn tmp_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("grokx-tm-{tag}-{}.json", now()))
    }

    #[tokio::test]
    async fn returns_token_without_refresh_when_valid() {
        let tokens = TokenSet {
            access_token: "valid".into(),
            refresh_token: "rt".into(),
            expires_at: now() + 9999,
            id_token: None,
            token_type: "Bearer".into(),
        };
        let tm = TokenManager::new(tokens, reqwest::Client::new(), "http://unused".into(), tmp_path("a"));
        assert_eq!(tm.valid_access_token().await.unwrap(), "valid");
    }

    #[tokio::test]
    async fn refreshes_when_expired() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "fresh", "refresh_token": "rt2", "expires_in": 3600
            })))
            .mount(&server)
            .await;
        let tokens = TokenSet {
            access_token: "stale".into(),
            refresh_token: "rt".into(),
            expires_at: now() + 10, // 在 skew 内 -> 触发刷新
            id_token: None,
            token_type: "Bearer".into(),
        };
        let endpoint = format!("{}/oauth2/token", server.uri());
        let path = tmp_path("b");
        let tm = TokenManager::new(tokens, reqwest::Client::new(), endpoint, path.clone());
        assert_eq!(tm.valid_access_token().await.unwrap(), "fresh");
        std::fs::remove_file(path).ok();
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test tokens::tests`
Expected: FAIL(`TokenManager` 未定义)。

- [ ] **Step 3: 实现 tokens.rs**

```rust
use crate::auth::oauth;
use crate::auth::store::{self, TokenSet};
use crate::config;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct TokenManager {
    inner: Mutex<TokenSet>,
    http: reqwest::Client,
    token_endpoint: String,
    store_path: PathBuf,
}

impl TokenManager {
    pub fn new(tokens: TokenSet, http: reqwest::Client, token_endpoint: String, store_path: PathBuf) -> Self {
        Self {
            inner: Mutex::new(tokens),
            http,
            token_endpoint,
            store_path,
        }
    }

    /// 从磁盘加载并 discovery 出 token 端点,构造可用的 manager。
    pub async fn from_disk(http: reqwest::Client) -> Result<Arc<Self>> {
        let tokens = store::load()
            .map_err(|_| anyhow::anyhow!("not logged in. Run `grokx login` first."))?;
        let endpoint = oauth::discover_token_endpoint(&http).await?;
        Ok(Arc::new(Self::new(tokens, http, endpoint, config::auth_file_path()?)))
    }

    /// 返回有效 access token,必要时刷新(持锁,拿锁后二次检查防并发刷新风暴)。
    pub async fn valid_access_token(&self) -> Result<String> {
        let mut guard = self.inner.lock().await;
        if !guard.is_expired(config::REFRESH_SKEW_SECS) {
            return Ok(guard.access_token.clone());
        }
        let refreshed =
            oauth::refresh_tokens(&self.http, &self.token_endpoint, &guard.refresh_token).await?;
        store::save_to(&self.store_path, &refreshed).ok();
        *guard = refreshed;
        Ok(guard.access_token.clone())
    }
}
```

`src/main.rs` 顶部加 `mod tokens;`。

- [ ] **Step 4: 运行测试**

Run: `cargo test tokens::tests`
Expected: PASS(2 个测试)。

- [ ] **Step 5: Commit**

```bash
git add src/tokens.rs src/main.rs
git commit -m "feat: TokenManager with concurrency-safe auto refresh"
```

---

## Task 8: Loopback 回调服务(callback.rs)

**Files:**
- Create: `src/auth/callback.rs`
- Modify: `src/auth/mod.rs`(加 `pub mod callback;`)

- [ ] **Step 1: 写失败测试(绑定端口,发请求,断言抓到 code)**

在 `src/auth/callback.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn captures_code_from_callback_request() {
        // 用临时端口避免与真实 56121 冲突。
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move { wait_for_code(listener, "s1".to_string(), 5).await });

        // 客户端发起带 code 的回调请求。
        let url = format!("http://127.0.0.1:{port}/callback?code=mycode&state=s1");
        reqwest::get(&url).await.unwrap();

        let code = handle.await.unwrap().unwrap();
        assert_eq!(code, "mycode");
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test auth::callback::tests`
Expected: FAIL(`wait_for_code` 未定义)。

- [ ] **Step 3: 实现 callback.rs**

```rust
use crate::auth::oauth;
use anyhow::{anyhow, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const RESPONSE_OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n\
<html><body><h2>grokx 登录成功,可关闭此页。</h2></body></html>";

/// 在已绑定的 listener 上等待一次回调请求,解析其中的 code。
pub async fn wait_for_code(listener: TcpListener, expected_state: String, timeout_secs: u64) -> Result<String> {
    let accept = async {
        loop {
            let (mut stream, _) = listener.accept().await?;
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await?;
            let req = String::from_utf8_lossy(&buf[..n]);
            // 取请求行:GET /callback?code=...&state=... HTTP/1.1
            let target = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("");
            // 拼成绝对 URL 以复用 parse_callback。
            let full = format!("http://127.0.0.1{target}");
            let parsed = oauth::parse_callback(&full, &expected_state);
            let _ = stream.write_all(RESPONSE_OK.as_bytes()).await;
            let _ = stream.shutdown().await;
            // 忽略浏览器的 /favicon.ico 等噪声请求。
            if target.starts_with("/callback") {
                return parsed;
            }
        }
    };

    match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), accept).await {
        Ok(res) => res,
        Err(_) => Err(anyhow!("timed out waiting for OAuth callback")),
    }
}

/// 绑定固定回调端口(56121)。
pub async fn bind_default() -> Result<TcpListener> {
    let addr = format!("{}:{}", crate::config::REDIRECT_HOST, crate::config::REDIRECT_PORT);
    TcpListener::bind(&addr)
        .await
        .map_err(|e| anyhow!("cannot bind {addr} (port busy?): {e}"))
}
```

`src/auth/mod.rs` 改为:

```rust
pub mod callback;
pub mod oauth;
pub mod store;
```

- [ ] **Step 4: 运行测试**

Run: `cargo test auth::callback::tests`
Expected: PASS。

- [ ] **Step 5: Commit**

```bash
git add src/auth/callback.rs src/auth/mod.rs
git commit -m "feat: loopback HTTP listener to capture OAuth callback"
```

---

## Task 9: `grokx login` 命令

**Files:**
- Create: `src/cli.rs`
- Modify: `src/main.rs`

- [ ] **Step 1: 定义 CLI 结构与 login 逻辑(无独立单测,逻辑委托给已测函数)**

`src/cli.rs`:

```rust
use crate::auth::{callback, oauth, store};
use crate::config;
use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "grokx", version, about = "Local OAuth proxy for xAI Grok")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// 用浏览器 PKCE 登录 xAI
    Login {
        /// 不自动打开浏览器,改为打印 URL 并手动粘贴回调
        #[arg(long)]
        no_browser: bool,
    },
    /// 删除本地凭证
    Logout,
    /// 查看登录态与 token 有效期
    Status,
    /// 启动本地代理
    Serve {
        #[arg(long, default_value_t = config::DEFAULT_SERVE_PORT)]
        port: u16,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// 要求入站请求携带该 key(同机门禁)
        #[arg(long)]
        require_key: Option<String>,
        /// 模型映射,形如 claude-3-5-sonnet=grok-4.3,可重复
        #[arg(long = "model-map", value_parser = parse_kv)]
        model_map: Vec<(String, String)>,
    },
    /// 列出上游可用模型
    Models,
}

fn parse_kv(s: &str) -> Result<(String, String), String> {
    let (k, v) = s.split_once('=').ok_or_else(|| format!("expected key=value, got {s}"))?;
    Ok((k.to_string(), v.to_string()))
}

pub async fn run_login(no_browser: bool) -> Result<()> {
    let client = reqwest::Client::new();
    let token_endpoint = oauth::discover_token_endpoint(&client).await?;

    let pkce = oauth::generate_pkce();
    let state = oauth::random_token();
    let nonce = oauth::random_token();
    let authorize_url = oauth::build_authorize_url(&pkce.challenge, &state, &nonce);

    let code = if no_browser {
        println!("请在浏览器打开以下链接完成授权,然后把跳转后的完整回调 URL 粘贴回来:\n\n{authorize_url}\n");
        print!("回调 URL 或 code: ");
        use std::io::Write;
        std::io::stdout().flush().ok();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        oauth::parse_callback(line.trim(), &state)?
    } else {
        let listener = callback::bind_default().await?;
        println!("正在打开浏览器进行授权... 若未自动打开,请手动访问:\n{authorize_url}");
        let _ = open::that(&authorize_url);
        callback::wait_for_code(listener, state.clone(), config::CALLBACK_TIMEOUT_SECS).await?
    };

    let tokens = oauth::exchange_code(&client, &token_endpoint, &code, &pkce.verifier, &pkce.challenge).await?;
    store::save(&tokens)?;
    println!("登录成功,凭证已保存到 {}", config::auth_file_path()?.display());
    Ok(())
}
```

- [ ] **Step 2: 接入 main.rs(异步入口 + 分发)**

`src/main.rs` 替换为:

```rust
mod auth;
mod cli;
mod config;
mod error;
mod models;
mod tokens;
mod translate;

use clap::Parser;
use cli::{Cli, Command};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Login { no_browser } => cli::run_login(no_browser).await,
        Command::Logout => cli::run_logout().await,
        Command::Status => cli::run_status().await,
        Command::Serve { .. } => {
            anyhow::bail!("serve 尚未实现(见 Task 16)")
        }
        Command::Models => cli::run_models().await,
    }
}
```

> 说明:`run_logout` / `run_status` / `run_models` 在 Task 10 实现;为让本任务先编译,Task 10 完成前可临时给这三个函数加 `pub async fn run_logout() -> anyhow::Result<()> { unimplemented!() }` 占位,Task 10 再替换。建议直接连做 Task 10。

- [ ] **Step 3: 编译验证**

Run: `cargo build`
Expected: 成功(若引用 Task 10 未定义函数则先加占位)。

- [ ] **Step 4: 手动验证(真实 xAI 账号)**

Run: `cargo run -- login`
Expected: 浏览器打开 xAI 授权页(显示 “Grok”),授权后终端打印"登录成功",且 `~/.grokx/auth.json` 出现(权限 0600)。

- [ ] **Step 5: Commit**

```bash
git add src/cli.rs src/main.rs
git commit -m "feat: grokx login command (browser PKCE + manual paste)"
```

---

## Task 10: `logout` / `status` / `models` 命令

**Files:**
- Modify: `src/cli.rs`

- [ ] **Step 1: 写失败测试(JWT 解码纯函数)**

在 `src/cli.rs` 末尾:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    #[test]
    fn extracts_scopes_from_id_token() {
        let payload = serde_json::json!({ "scope": "openid api:access" }).to_string();
        let mid = URL_SAFE_NO_PAD.encode(payload.as_bytes());
        let jwt = format!("header.{mid}.sig");
        assert_eq!(jwt_claim(&jwt, "scope").unwrap(), "openid api:access");
    }

    #[test]
    fn jwt_claim_handles_garbage() {
        assert!(jwt_claim("not-a-jwt", "scope").is_none());
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test cli::tests`
Expected: FAIL(`jwt_claim` 未定义)。

- [ ] **Step 3: 实现三个命令 + JWT 辅助**

在 `src/cli.rs` 追加:

```rust
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::time::{SystemTime, UNIX_EPOCH};

/// 从 JWT(不验签)取某个字符串 claim。
pub fn jwt_claim(jwt: &str, key: &str) -> Option<String> {
    let mid = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(mid).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get(key).and_then(|x| x.as_str()).map(|s| s.to_string())
}

pub async fn run_logout() -> Result<()> {
    store::delete()?;
    println!("已退出登录,凭证已删除。");
    Ok(())
}

pub async fn run_status() -> Result<()> {
    let tokens = match store::load() {
        Ok(t) => t,
        Err(_) => {
            println!("未登录。运行 `grokx login`。");
            return Ok(());
        }
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let remaining = tokens.expires_at.saturating_sub(now);
    println!("已登录。access token {} 后过期({}s)。", fmt_dur(remaining), remaining);
    if let Some(id) = &tokens.id_token {
        if let Some(scope) = jwt_claim(id, "scope") {
            println!("scope: {scope}");
        }
    }
    // 探测上游连通性。
    let client = reqwest::Client::new();
    let at = if tokens.is_expired(config::REFRESH_SKEW_SECS) {
        "(token 已过期,serve 时会自动刷新)".to_string()
    } else {
        match client
            .get(format!("{}/models", config::UPSTREAM_BASE_URL))
            .header("authorization", format!("Bearer {}", tokens.access_token))
            .send()
            .await
        {
            Ok(r) => format!("上游 /models -> HTTP {}", r.status()),
            Err(e) => format!("上游不可达: {e}"),
        }
    };
    println!("{at}");
    Ok(())
}

pub async fn run_models() -> Result<()> {
    let tokens = store::load().map_err(|_| anyhow::anyhow!("未登录。运行 `grokx login`。"))?;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{}/models", config::UPSTREAM_BASE_URL))
        .header("authorization", format!("Bearer {}", tokens.access_token))
        .send()
        .await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        bail!("HTTP {status}: {body}");
    }
    println!("{body}");
    Ok(())
}

fn fmt_dur(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h}h{m}m")
}
```

> 若 Task 9 Step 2 加了占位函数,这里删除占位、保留以上实现。

- [ ] **Step 4: 运行测试**

Run: `cargo test cli::tests` 然后 `cargo build`
Expected: 单测 PASS,整体编译成功。

- [ ] **Step 5: 手动验证**

Run: `cargo run -- status`
Expected: 打印登录态、剩余有效期、scope、上游 /models 状态码。

- [ ] **Step 6: Commit**

```bash
git add src/cli.rs src/main.rs
git commit -m "feat: logout, status, models commands"
```

---

## Task 11: 代理骨架 —— AppState、AppError、路由、serve

**Files:**
- Create: `src/proxy/mod.rs`
- Modify: `src/main.rs`(加 `mod proxy;`)

- [ ] **Step 1: 写失败测试(AppError 状态码映射)**

在 `src/proxy/mod.rs` 末尾:

```rust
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test proxy::tests`
Expected: FAIL(`AppError` / `AppState` 未定义)。

- [ ] **Step 3: 实现 mod.rs(AppState + AppError + router + serve)**

```rust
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
```

`src/main.rs` 顶部加 `mod proxy;`。此时 `proxy::openai` / `proxy::anthropic` 尚未建,会编译失败 —— 下一任务补齐;本任务先建 mod.rs 与空 stub。先创建占位:

`src/proxy/openai.rs`:

```rust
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
```

`src/proxy/anthropic.rs`:

```rust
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
```

- [ ] **Step 4: 运行测试**

Run: `cargo test proxy::tests` 然后 `cargo build`
Expected: 单测 PASS,编译成功。

- [ ] **Step 5: Commit**

```bash
git add src/proxy src/main.rs
git commit -m "feat: proxy skeleton (AppState, AppError, router, serve)"
```

---

## Task 12: OpenAI 透传(非流式 + 流式 + require_key)

**Files:**
- Modify: `src/proxy/openai.rs`
- Create: `tests/proxy_openai.rs`

- [ ] **Step 1: 写失败集成测试**

`tests/proxy_openai.rs`:

```rust
// 通过构造 AppState(上游指向 wiremock)+ tower oneshot 验证透传与 token 注入。
use axum::body::Body;
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tower::ServiceExt;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// 复用库内类型:把 grokx 作为库引用。需要 main.rs 暴露这些模块为 pub(见 Step 3 说明)。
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
```

- [ ] **Step 2: 让 crate 同时成为 lib(供集成测试引用)**

集成测试需要 `use grokx::...`。新增 `src/lib.rs` 暴露模块,并让 `main.rs` 改为引用 lib。

Create `src/lib.rs`:

```rust
pub mod auth;
pub mod cli;
pub mod config;
pub mod error;
pub mod models;
pub mod proxy;
pub mod tokens;
pub mod translate;
```

Modify `src/main.rs` 顶部:把各 `mod xxx;` 删除,改为 `use grokx::cli::{self, Cli, Command};`(其余 main 逻辑不变),并在 `Cargo.toml` 的 `[package]` 后补 lib 名:

```toml
[lib]
name = "grokx"
path = "src/lib.rs"
```

- [ ] **Step 3: 运行测试确认失败**

Run: `cargo test --test proxy_openai`
Expected: FAIL(handler 返回 unimplemented → 502,而非预期 200/401)。

- [ ] **Step 4: 实现透传 handler**

`src/proxy/openai.rs` 替换为:

```rust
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
    // 不论流式与否,都把上游字节流原样透传(流式 SSE 也正确)。
    let stream = resp.bytes_stream();
    let mut out = Response::new(Body::from_stream(stream));
    *out.status_mut() = status;
    out.headers_mut().insert("content-type", axum::http::HeaderValue::from_str(&ct).unwrap());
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
```

> 注:`state.upstream_base` 形如 `https://api.x.ai/v1`,故拼接路径用 `/chat/completions`(不带 `/v1`)。测试里上游设为 `{mock}/v1`。

- [ ] **Step 5: 运行测试**

Run: `cargo test --test proxy_openai`
Expected: PASS(2 个测试)。

- [ ] **Step 6: Commit**

```bash
git add src/proxy/openai.rs src/lib.rs src/main.rs Cargo.toml tests/proxy_openai.rs
git commit -m "feat: OpenAI passthrough (chat/responses/models) with token injection and require-key"
```

---

## Task 13: Anthropic `/v1/messages`(非流式)

**Files:**
- Modify: `src/proxy/anthropic.rs`
- Create: `tests/proxy_anthropic.rs`

- [ ] **Step 1: 写失败集成测试**

`tests/proxy_anthropic.rs`:

```rust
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --test proxy_anthropic`
Expected: FAIL(handler 仍是占位)。

- [ ] **Step 3: 实现非流式 messages handler**

`src/proxy/anthropic.rs` 替换为:

```rust
use super::{check_require_key, AppError, AppState};
use crate::models::{anthropic as amodels, openai as omodels};
use crate::translate::{pipeline, stream as tstream};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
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

pub async fn count_tokens(State(s): State<AppState>, h: HeaderMap, Json(req): Json<amodels::AnthropicRequest>) -> Result<Response, AppError> {
    check_require_key(&s, &h)?;
    let approx = approx_input_tokens(&req);
    Ok(Json(serde_json::json!({ "input_tokens": approx })).into_response())
}

fn approx_input_tokens(req: &amodels::AnthropicRequest) -> u32 {
    // 粗略估算:全部文本字符数 / 4。
    let text = serde_json::to_string(&req.messages).unwrap_or_default();
    (text.chars().count() / 4) as u32
}
```

> 说明:`count_tokens` 与流式在本任务一并落地实现,Task 14/15 仅补测试。`StatusCode`、`futures::pin_mut` 已用到;若 `pin_mut` 报错,改用 `tokio::pin!`。

- [ ] **Step 4: 运行测试**

Run: `cargo test --test proxy_anthropic`
Expected: PASS。

- [ ] **Step 5: Commit**

```bash
git add src/proxy/anthropic.rs tests/proxy_anthropic.rs
git commit -m "feat: Anthropic /v1/messages non-streaming via vendored translate"
```

---

## Task 14: Anthropic `/v1/messages`(流式)测试

**Files:**
- Modify: `tests/proxy_anthropic.rs`

- [ ] **Step 1: 写流式集成测试**

在 `tests/proxy_anthropic.rs` 追加:

```rust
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
```

- [ ] **Step 2: 运行测试**

Run: `cargo test --test proxy_anthropic`
Expected: PASS(非流式 + 流式)。流式实现已在 Task 13 完成,本测试应直接通过。若失败,检查 `create_sse_stream` 的 `\n\n` 分帧。

- [ ] **Step 3: Commit**

```bash
git add tests/proxy_anthropic.rs
git commit -m "test: Anthropic streaming produces correct SSE event sequence"
```

---

## Task 15: `count_tokens` 测试

**Files:**
- Modify: `tests/proxy_anthropic.rs`

- [ ] **Step 1: 写测试**

追加:

```rust
#[tokio::test]
async fn count_tokens_returns_estimate() {
    let app = router(state("http://unused/v1".into()));
    let req_body = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "max_tokens": 100,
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
```

- [ ] **Step 2: 运行测试**

Run: `cargo test --test proxy_anthropic`
Expected: PASS。

- [ ] **Step 3: Commit**

```bash
git add tests/proxy_anthropic.rs
git commit -m "test: count_tokens returns positive estimate"
```

---

## Task 16: `grokx serve` 命令接线

**Files:**
- Modify: `src/cli.rs`, `src/main.rs`

- [ ] **Step 1: 实现 run_serve**

在 `src/cli.rs` 追加:

```rust
use crate::proxy::AppState;
use crate::tokens::TokenManager;
use std::collections::BTreeMap;
use std::sync::Arc;

pub async fn run_serve(host: String, port: u16, require_key: Option<String>, model_map: Vec<(String, String)>) -> Result<()> {
    let client = reqwest::Client::new();
    let tokens = TokenManager::from_disk(client.clone()).await?;
    let state = AppState {
        http: client,
        tokens,
        upstream_base: config::UPSTREAM_BASE_URL.to_string(),
        default_model: config::DEFAULT_MODEL.to_string(),
        model_map: model_map.into_iter().collect::<BTreeMap<_, _>>(),
        require_key,
    };
    crate::proxy::serve(state, &host, port).await
}
```

- [ ] **Step 2: 接入 main.rs 分发**

`src/main.rs` 的 `Command::Serve { .. }` 分支替换为:

```rust
        Command::Serve { port, host, require_key, model_map } => {
            cli::run_serve(host, port, require_key, model_map).await
        }
```

- [ ] **Step 3: 编译验证**

Run: `cargo build && cargo test`
Expected: 全绿。

- [ ] **Step 4: 手动端到端验证**

```bash
# 终端 A
cargo run -- serve --port 8787
# 终端 B(需已 grokx login)
curl -s http://127.0.0.1:8787/v1/models | head
curl -s http://127.0.0.1:8787/v1/chat/completions \
  -H 'content-type: application/json' \
  -d '{"model":"grok-4.3","messages":[{"role":"user","content":"say hi"}]}'
```

Expected: `/v1/models` 返回模型列表;chat 返回 Grok 回复。

- [ ] **Step 5: Commit**

```bash
git add src/cli.rs src/main.rs
git commit -m "feat: grokx serve command wiring with model-map"
```

---

## Task 17: README 与最终手动验证

**Files:**
- Create: `README.md`

- [ ] **Step 1: 写 README(含 Codex / Claude Code 配置)**

````markdown
# grokx

用 xAI Grok 订阅(OAuth)驱动本地 agent 的代理 CLI。一次登录,本地代理同时暴露 OpenAI 与 Anthropic 兼容端点。

## 安装

```bash
cargo install --path .
```

## 使用

```bash
grokx login          # 浏览器 PKCE 登录
grokx status         # 查看登录态与有效期
grokx serve --port 8787
```

### Codex CLI(OpenAI 透传)

```bash
codex --model grok-4.3 --base-url http://127.0.0.1:8787/v1 --api-key dummy
```

### Claude Code(Anthropic 翻译)

```bash
ANTHROPIC_BASE_URL=http://127.0.0.1:8787 \
ANTHROPIC_AUTH_TOKEN=dummy \
claude
```

## 致谢

翻译层 vendor 自 [anthropic-proxy-rs](https://github.com/m0n0x41d/anthropic-proxy-rs)(MIT),见 `NOTICE`。
````

- [ ] **Step 2: 全量测试**

Run: `cargo test`
Expected: 全部通过(vendored 单测 + oauth + store + tokens + callback + proxy 集成 + cli 单测)。

- [ ] **Step 3: 真实端到端(Claude Code)**

```bash
grokx serve --port 8787 &
ANTHROPIC_BASE_URL=http://127.0.0.1:8787 ANTHROPIC_AUTH_TOKEN=dummy claude -p "用一句话自我介绍"
```

Expected: Claude Code 通过 Grok 返回回复(验证 Anthropic 翻译路径,含流式)。

- [ ] **Step 4: Commit**

```bash
git add README.md
git commit -m "docs: add README with Codex and Claude Code setup"
```

---

## Self-Review 结论

- **Spec 覆盖:** 认证(Task 4–6,8,9)、token 管理(Task 7)、OpenAI 透传(Task 12)、Anthropic 翻译(Task 13–15)、CLI 全命令(Task 9,10,16)、错误处理(Task 11 AppError + 各 handler)、安全(0600 in Task 6、localhost bind in Task 11、require_key in Task 11/12、token 不入日志:实现时 handler 不打印 token)、测试(各任务 TDD + 集成)、vendored 许可证(Task 2 NOTICE)均有对应任务。
- **与 spec 的偏差(已说明):** vendored 代码放在 `src/` 顶层(`error.rs`/`models/`/`translate/`)而非 `src/vendored/`,以保证内部 `crate::` 路径零改动、便于从上游 re-sync;功能等价。新增 `src/lib.rs` 以便集成测试 `use grokx::...`。
- **类型一致性:** `TokenSet`、`TokenManager::{new,from_disk,valid_access_token}`、`AppState` 字段、`AppError` 变体、vendored `pipeline::*` / `stream::*` 签名在各任务间一致。
- **执行顺序提示:** Task 5 依赖 Task 6 的 `TokenSet` 结构;实现时先建 store.rs 的结构再编译 oauth.rs 的 HTTP 函数(已在 Task 5 Step 1/Step 4 标注)。
- **近似项:** `count_tokens` 为字符数估算,非精确分词(spec 已声明可接受)。
