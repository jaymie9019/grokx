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
pub const MULTI_AGENT_MODEL: &str = "grok-4.20-multi-agent-0309";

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

// Minimal Config stub — satisfies #[cfg(test)] imports in translate/pipeline.rs.
// Full Config will be implemented in a later task.
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub reasoning_model: Option<String>,
    pub completion_model: Option<String>,
    pub model_map: BTreeMap<String, String>,
    pub system_prompt_ignore_terms: Vec<String>,
}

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
