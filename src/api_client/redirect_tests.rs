use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::mtls_client::is_same_origin;
use super::{ActiveConnection, ImmichApiClient};
use crate::config::{CustomHeader, HeaderScope};

async fn read_request_head(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 512];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn spawn_redirect_server(location: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let _ = read_request_head(&mut stream).await;
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

async fn spawn_capture_trap() -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let contacted = Arc::new(AtomicBool::new(false));
    let flag = contacted.clone();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            flag.store(true, Ordering::SeqCst);
            let _ = read_request_head(&mut stream).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .await;
        }
    });
    (format!("http://{addr}"), contacted)
}

async fn spawn_same_origin_redirect_server() -> (String, tokio::sync::oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        if let Ok((mut first, _)) = listener.accept().await {
            let _ = read_request_head(&mut first).await;
            let reply = format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/api/server/pong\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = first.write_all(reply.as_bytes()).await;
        }
        if let Ok((mut second, _)) = listener.accept().await {
            let head = read_request_head(&mut second).await;
            let _ = tx.send(head);
            let body = r#"{"res":"pong"}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = second.write_all(reply.as_bytes()).await;
        }
    });
    (format!("http://{addr}"), rx)
}

#[test]
fn same_origin_requires_matching_scheme_host_and_port() {
    let https = Url::parse("https://immich.example.com/api/albums").unwrap();
    assert!(is_same_origin(
        &https,
        &Url::parse("https://immich.example.com:443/v2/api/albums").unwrap()
    ));
    assert!(!is_same_origin(
        &https,
        &Url::parse("http://immich.example.com/api/albums").unwrap()
    ));
    assert!(!is_same_origin(
        &https,
        &Url::parse("https://evil.example.com/api/albums").unwrap()
    ));
    assert!(!is_same_origin(
        &https,
        &Url::parse("https://immich.example.com:8443/api/albums").unwrap()
    ));
}

#[tokio::test]
async fn cross_origin_redirect_stops_without_forwarding_credentials() {
    let (trap_url, trap_hit) = spawn_capture_trap().await;
    let origin_url = spawn_redirect_server(format!("{trap_url}/steal")).await;
    let headers = vec![CustomHeader::new(
        "CF-Access-Client-Secret",
        "top-secret-token",
        HeaderScope::All,
    )];
    let client = ImmichApiClient::new(
        origin_url.clone(),
        String::new(),
        "secret-api-key".into(),
        headers,
    );
    *client.active_connection.write() = Some(ActiveConnection {
        url: origin_url,
        is_external: false,
    });

    let err = client
        .send_json(reqwest::Method::GET, "/api/albums", None)
        .await
        .unwrap_err();
    assert!(err.contains("302"), "expected unfollowed 302, got: {err}");
    assert!(!trap_hit.load(Ordering::SeqCst));
}

#[tokio::test]
async fn ping_cross_origin_redirect_does_not_leak_custom_headers() {
    let (trap_url, trap_hit) = spawn_capture_trap().await;
    let origin_url = spawn_redirect_server(format!("{trap_url}/api/server/ping")).await;
    let headers = vec![CustomHeader::new(
        "CF-Access-Client-Secret",
        "wan-secret",
        HeaderScope::Wan,
    )];
    let client = ImmichApiClient::new(
        String::new(),
        origin_url.clone(),
        "api-key".into(),
        headers.clone(),
    );

    assert!(!client.ping_url_custom(&origin_url, true, &headers).await);
    assert!(!trap_hit.load(Ordering::SeqCst));
}

#[tokio::test]
async fn same_origin_redirect_is_followed_and_preserves_headers() {
    let (origin_url, captured_rx) = spawn_same_origin_redirect_server().await;
    let headers = vec![CustomHeader::new(
        "X-Custom-Token",
        "keep-on-same-origin",
        HeaderScope::Lan,
    )];
    let client = ImmichApiClient::new(
        origin_url.clone(),
        String::new(),
        "my-immich-key".into(),
        headers,
    );
    *client.active_connection.write() = Some(ActiveConnection {
        url: origin_url,
        is_external: false,
    });

    let resp = client
        .send_json(reqwest::Method::GET, "/api/server/ping", None)
        .await
        .expect("same-origin redirect should succeed");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let second_head = captured_rx.await.unwrap().to_ascii_lowercase();
    assert!(second_head.contains("x-api-key: my-immich-key"));
    assert!(second_head.contains("x-custom-token: keep-on-same-origin"));
}

#[tokio::test]
async fn public_client_follows_cross_origin_cdn_redirects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cdn_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let head = read_request_head(&mut stream).await.to_ascii_lowercase();
            assert!(!head.contains("x-api-key"));
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\ntile-ok")
                .await;
        }
    });
    let origin_url = spawn_redirect_server(format!("http://{cdn_addr}/tile.pbf")).await;
    let client = ImmichApiClient::new(
        "http://127.0.0.1:2283".into(),
        String::new(),
        "secret-key".into(),
        Vec::new(),
    );

    let bytes = client
        .fetch_public_bytes(&format!("{origin_url}/style"))
        .await
        .expect("public CDN redirect should succeed");
    assert_eq!(bytes, b"tile-ok");
}
