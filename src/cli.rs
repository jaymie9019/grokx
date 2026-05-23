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

// TEMP stubs — real implementations land in Task 10. Keep these signatures.
pub async fn run_logout() -> Result<()> {
    unimplemented!("run_logout: implemented in Task 10")
}
pub async fn run_status() -> Result<()> {
    unimplemented!("run_status: implemented in Task 10")
}
pub async fn run_models() -> Result<()> {
    unimplemented!("run_models: implemented in Task 10")
}
