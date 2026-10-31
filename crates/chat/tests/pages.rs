//! The pages: the chat page and its files, and the landing page drawn on the
//! server from `industry status --json`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bytes::Bytes;
use chat::pacer::Input;
use chat::pages::{self, Known};
use chat::store::Store;
use chat::web::{App, Sink};
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

const FACTORY: &str = "acme-web";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "chat-pages-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

struct Nothing;

impl Sink for Nothing {
    fn input(&self, _: Input) {}
}

fn status() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/status.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn known() -> Known {
    Known {
        tags: BTreeMap::from([
            ("acme-web".to_owned(), "v0.10.2".to_owned()),
            ("acme-api".to_owned(), "v0.9.0".to_owned()),
            ("acme-docs".to_owned(), "v0.10.1".to_owned()),
        ]),
        repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
    }
}

struct Server {
    _dir: Dir,
    addr: SocketAddr,
    app: Arc<App>,
}

async fn server() -> Server {
    let d = dir();
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Nothing);
    let app = App::new(store, notify, vec![(FACTORY.to_string(), sink)]);
    app.set_known(known());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.clone().serve(listener));
    Server { _dir: d, addr, app }
}

struct Answer {
    status: u16,
    kind: String,
    cache: String,
    body: Bytes,
}

impl Answer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl Server {
    async fn get(&self, path: &str, host: &str) -> Answer {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .uri(path)
            .header("host", host)
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned()
        };
        let status = resp.status().as_u16();
        let kind = header("content-type");
        let cache = header("cache-control");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            kind,
            cache,
            body,
        }
    }
}

#[tokio::test]
async fn chat_page_is_served() {
    let s = server().await;
    let page = s.get("/", "chat.example.org").await;
    assert_eq!(page.status, 200);
    assert!(page.kind.starts_with("text/html"), "{}", page.kind);
    assert_eq!(page.cache, "no-cache");
    let html = page.text();
    for want in [
        "<script src=\"/chat.js\"",
        "href=\"/theme.css\"",
        "href=\"/chat.css\"",
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">",
    ] {
        assert!(html.contains(want), "{want} not in {html}");
    }

    let js = s.get("/chat.js", "chat.example.org").await;
    assert_eq!(js.status, 200);
    assert!(js.kind.starts_with("text/javascript"), "{}", js.kind);
    assert_eq!(js.cache, "no-cache");
    assert!(js.text().contains("textContent"));
    // The page sets no text from GitHub or pi as HTML.
    assert!(!js.text().contains("innerHTML"));

    for css in ["/chat.css", "/theme.css"] {
        let a = s.get(css, "chat.example.org").await;
        assert_eq!(a.status, 200, "{css}");
        assert!(a.kind.starts_with("text/css"), "{css}: {}", a.kind);
    }
    let theme = s.get("/theme.css", "chat.example.org").await.text();
    assert!(
        theme.contains("20829f5e"),
        "the theme names its tehas commit"
    );

    for font in [
        "IBMPlexSans-400",
        "IBMPlexSans-500",
        "IBMPlexSans-600",
        "IBMPlexMono-400",
    ] {
        let a = s
            .get(&format!("/fonts/{font}.woff2"), "chat.example.org")
            .await;
        assert_eq!(a.status, 200, "{font}");
        assert_eq!(a.kind, "font/woff2", "{font}");
        assert!(a.body.starts_with(b"wOF2"), "{font} is not a woff2 file");
    }
    let ofl = s.get("/fonts/IBMPlex-OFL.txt", "chat.example.org").await;
    assert_eq!(ofl.status, 200);
    assert!(ofl.text().contains("SIL Open Font License"));

    for host in ["chat.example.org", "industry.example.org"] {
        let logo = s.get("/favicon.svg", host).await;
        assert_eq!(logo.status, 200, "{host}");
        assert_eq!(logo.kind, "image/svg+xml", "{host}");
        assert!(logo.text().starts_with("<svg"), "{host}");
    }

    // The landing page uses the same theme and fonts.
    let theme = s.get("/theme.css", "industry.example.org").await;
    assert_eq!(theme.status, 200);

    assert_eq!(s.get("/nothing.js", "chat.example.org").await.status, 404);
    assert_eq!(
        s.get("/chat.test.html", "chat.example.org").await.status,
        404
    );
}

#[tokio::test]
async fn landing_lists_factories_from_status() {
    let s = server().await;
    let before = s.get("/", "industry.example.org").await;
    assert_eq!(before.status, 200);
    assert!(
        before.text().contains("not been read yet"),
        "{}",
        before.text()
    );

    s.app.set_status(status());
    let page = s.get("/", "industry.example.org").await;
    assert_eq!(page.status, 200);
    assert!(page.kind.starts_with("text/html"), "{}", page.kind);
    let html = page.text();
    for want in [
        // The logo, in the header and the browser tab.
        "<img src=\"/favicon.svg\" alt=\"\"",
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">",
        // The pools and their ceilings.
        "main",
        "1 of 4 cycles running",
        "spare",
        "0 of 1 cycles running",
        // Each factory with its tag, priority, allowance and why it is held.
        "acme-web",
        "v0.10.2",
        "high",
        "2 cycles, plan on",
        "given",
        "acme-api",
        "v0.9.0",
        "held for priority",
        "held 600 s",
        "acme-docs",
        "not decided yet",
        // Its dashboard, and its tab in chat when it has one.
        "href=\"//acme-web.example.org/\"",
        "href=\"//acme-api.example.org/\"",
        "href=\"//chat.example.org/#acme-web\"",
    ] {
        assert!(html.contains(want), "{want:?} not in {html}");
    }
    assert!(
        !html.contains("chat.example.org/#acme-api"),
        "acme-api has no chat"
    );
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script>alert"));
}

#[test]
fn escape_escapes() {
    assert_eq!(pages::escape("<script>"), "&lt;script&gt;");
    assert_eq!(
        pages::escape(r#"a & "b" 'c'"#),
        "a &amp; &quot;b&quot; &#39;c&#39;"
    );
    assert_eq!(pages::escape("plain"), "plain");
}

#[test]
fn landing_without_a_domain_has_no_links() {
    let html = pages::landing(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        None,
        1793280030,
    );
    assert!(html.contains("acme-web"));
    assert!(!html.contains("href=\"//"), "{html}");
}
