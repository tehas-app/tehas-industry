//! The connector's rule (`web_kit::connect`): https to any host, plain http
//! only to a local address, judged by the address the connection goes to.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::Full;
use hyper::Request;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use web_kit::{Addrs, Https, Resolver, Tuning};

/// A server on loopback that answers every connection with 204, and counts
/// the connections it took.
async fn answers() -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let _ = tx.send(());
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf).await;
                let _ = s
                    .write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                    .await;
            });
        }
    });
    (addr, rx)
}

/// A resolver that gives every name `to`.
fn every_name_at(to: SocketAddr) -> Resolver {
    Resolver::new(move |_| Box::pin(async move { Ok(Box::new([to].into_iter()) as Addrs) }))
}

async fn get(connector: Https, url: &str) -> Result<u16, String> {
    let client: Client<Https, Full<Bytes>> = Client::builder(TokioExecutor::new()).build(connector);
    let req = Request::get(url)
        .header("authorization", "Bearer the-key")
        .body(Full::new(Bytes::new()))
        .unwrap();
    match client.request(req).await {
        Ok(r) => Ok(r.status().as_u16()),
        Err(e) => {
            let mut words = e.to_string();
            let mut cause = std::error::Error::source(&e);
            while let Some(c) = cause {
                words = format!("{words}: {c}");
                cause = c.source();
            }
            Err(words)
        }
    }
}

#[tokio::test]
async fn plain_http_reaches_this_machine() {
    let (addr, mut seen) = answers().await;
    assert_eq!(
        get(web_kit::https(), &format!("http://{addr}/x")).await,
        Ok(204)
    );
    assert!(seen.try_recv().is_ok());
}

#[tokio::test]
async fn plain_http_to_an_address_off_the_network_is_refused_before_any_connect() {
    let began = Instant::now();
    for url in [
        "http://8.8.8.8:9/v1",
        "http://1.1.1.1/latest",
        "http://[2606:4700::1111]:9/v1",
    ] {
        let e = get(web_kit::https(), url).await.unwrap_err();
        assert!(e.contains("use https"), "{url}: {e}");
    }
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
}

#[tokio::test]
async fn a_name_goes_by_its_address() {
    let (addr, mut seen) = answers().await;
    // A name at a local address is reached.
    let local = Https::new(every_name_at(addr), &Tuning::default());
    let url = format!("http://factory.example:{}/mcp", addr.port());
    assert_eq!(get(local, &url).await, Ok(204));
    assert!(seen.try_recv().is_ok());
    // A name the DNS puts off the network is refused, and named.
    let public: SocketAddr = format!("8.8.8.8:{}", addr.port()).parse().unwrap();
    let off = Https::new(every_name_at(public), &Tuning::default());
    let e = get(off, &url).await.unwrap_err();
    assert!(
        e.contains("factory.example") && e.contains("8.8.8.8") && e.contains("use https"),
        "{e}"
    );
    assert!(seen.try_recv().is_err(), "nothing was sent");
}

#[tokio::test]
async fn https_only_refuses_plain_http_even_to_this_machine() {
    let (addr, mut seen) = answers().await;
    let e = get(web_kit::https_only(), &format!("http://{addr}/x"))
        .await
        .unwrap_err();
    assert!(e.contains("use https"), "{e}");
    assert!(seen.try_recv().is_err());
}

/// A tuned connector holds the same rule: plain http to this machine, none
/// off the network.
#[tokio::test]
async fn a_tuned_connector_holds_the_same_rule() {
    let tuning = Tuning {
        connect_timeout: Some(Duration::from_secs(5)),
        happy_eyeballs_timeout: None,
        nodelay: true,
    };
    let (addr, mut seen) = answers().await;
    assert_eq!(
        get(web_kit::https_tuned(&tuning), &format!("http://{addr}/x")).await,
        Ok(204)
    );
    assert!(seen.try_recv().is_ok());
    let e = get(web_kit::https_tuned(&tuning), "http://8.8.8.8:9/v1")
        .await
        .unwrap_err();
    assert!(e.contains("use https"), "{e}");
}

#[tokio::test]
async fn https_is_dialled_to_any_address() {
    // Nothing here speaks TLS, so only the dial counts.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let dialled = tokio::spawn(async move { listener.accept().await.is_ok() });
    let _ = get(web_kit::https(), &format!("https://{addr}/x")).await;
    let dialled = tokio::time::timeout(Duration::from_secs(5), dialled).await;
    assert!(matches!(dialled, Ok(Ok(true))));
}

/// The keyless connector takes plain http to any host, by address and by
/// name, where the other refuses it. `0.0.0.0` is not local to the rule, and
/// Linux connects it to this machine, so it stands in for a host off the
/// network.
#[tokio::test]
async fn the_keyless_connector_takes_plain_http_to_any_host() {
    let (addr, mut seen) = answers().await;
    let off: SocketAddr = format!("0.0.0.0:{}", addr.port()).parse().unwrap();
    let by_address = format!("http://{off}/v1");
    let by_name = format!("http://models.example:{}/v1", addr.port());
    for url in [&by_address, &by_name] {
        let keyed = Https::new(every_name_at(off), &Tuning::default());
        let e = get(keyed, url).await.unwrap_err();
        assert!(e.contains("use https"), "{url}: {e}");
        assert!(seen.try_recv().is_err(), "{url}: nothing was sent");
        let keyless = Https::keyless(every_name_at(off), &Tuning::default());
        assert_eq!(get(keyless, url).await, Ok(204), "{url}");
        assert!(seen.try_recv().is_ok());
    }
}
