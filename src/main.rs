#![allow(clippy::uninlined_format_args)]

use clap::Parser;
use grokx::cli::{self, Cli, Command};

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
        Command::Serve { port, host, require_key, model_map } => {
            cli::run_serve(host, port, require_key, model_map).await
        }
        Command::Models => cli::run_models().await,
        Command::Search { query, depth, no_web, no_x, timeout } => {
            cli::run_search(query, depth, no_web, no_x, timeout).await
        }
    }
}
