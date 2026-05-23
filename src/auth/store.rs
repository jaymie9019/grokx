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
