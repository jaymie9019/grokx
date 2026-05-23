mod auth;
mod cli;
mod config;
mod error;
mod models;
mod proxy;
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
