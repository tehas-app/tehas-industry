//! The App's token: the App is workshop's, so the wizard asks for a token that
//! can only read.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wizard::app::{App, READ_ONLY};

const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");

#[tokio::test]
async fn the_token_is_asked_read_only() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let fake = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        // Read until the head and its whole body are in.
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let len = text[..end]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if got.len() >= end + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let answer = r#"{"token":"ghs_x","expires_at":"2099-01-01T00:00:00Z"}"#;
        let reply = format!(
            "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
            answer.len()
        );
        sock.write_all(reply.as_bytes()).await.unwrap();
        String::from_utf8(got).unwrap()
    });
    let app = App::new(1, 2, KEY.to_owned()).with_api(&base);
    app.mint().await.unwrap();
    let request = fake.await.unwrap();
    assert!(
        request.starts_with("POST /app/installations/2/access_tokens "),
        "{request}"
    );
    let body = &request[request.find("\r\n\r\n").unwrap() + 4..];
    assert_eq!(body.as_bytes(), READ_ONLY);
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    let perms = v["permissions"].as_object().unwrap();
    assert!(perms.values().all(|p| p == "read"), "{perms:?}");
}
