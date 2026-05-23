use crate::auth::{callback, oauth, store};
use crate::config;
use crate::proxy::AppState;
use crate::tokens::TokenManager;
use anyhow::{bail, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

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
        /// 请求超时秒数(默认:fast 60 / expert 180 / heavy 300)
        #[arg(long)]
        timeout: Option<u64>,
    },
}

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

pub async fn run_search(query: String, depth: DepthArg, no_web: bool, no_x: bool, timeout: Option<u64>) -> Result<()> {
    let depth: crate::search::Depth = depth.into();
    let sources = crate::search::Sources { web: !no_web, x: !no_x };
    let secs = timeout.unwrap_or_else(|| depth.default_timeout_secs());
    crate::search::run_search(query, depth, sources, secs).await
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

fn fmt_dur(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h}h{m}m")
}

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
