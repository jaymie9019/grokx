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
        #[allow(unreachable_code)]
        Ok::<String, anyhow::Error>(String::new())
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
