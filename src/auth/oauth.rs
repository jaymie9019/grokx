use crate::auth::store::TokenSet;
use crate::config;
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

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
}
