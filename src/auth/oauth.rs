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
