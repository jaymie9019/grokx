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
