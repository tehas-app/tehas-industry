//! The pages: the chat page and its files, and the landing page drawn on the
//! server from `industry status --json`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bytes::Bytes;
use foreman::pacer::Input;
use foreman::pages::{self, Known};
use foreman::store::Store;
use foreman::web::{App, Sink};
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
        factories: BTreeSet::from([
            "acme-web".to_owned(),
            "acme-api".to_owned(),
            "acme-docs".to_owned(),
        ]),
        repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
        panels: BTreeMap::from([("acme-web".to_owned(), "http://acme-web.tehas".to_owned())]),
        endpoints: Vec::new(),
    }
}

fn usage() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn seconds_now() -> i64 {
    i64::try_from(github_app::now()).unwrap()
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
    csp: String,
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
        let csp = header("content-security-policy");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            kind,
            cache,
            csp,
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
async fn landing_opens_with_the_last_turn_and_the_pools() {
    let s = server().await;
    s.app.set_status(status());
    s.app.set_activity(vec![foreman::activity::Act {
        seq: 1,
        at: seconds_now() - 60,
        factory: "acme-web".to_owned(),
        issue: 42,
        verb: "label".to_owned(),
        detail: "owner priority: queued with tehas:next".to_owned(),
    }]);
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    let turn = html
        .find("Industry's last turn was")
        .expect("the last turn");
    let activity = html.find("id=\"activity\"").expect("the panel");
    let tokens = html.find("id=\"usage\"").expect("the token panel");
    let pools = html.find("id=\"pool-main\"").expect("the pools");
    assert!(turn < pools, "{html}");
    assert!(pools < tokens, "{html}");
    assert!(tokens < activity, "{html}");
    assert!(
        html.contains("href=\"https://github.com/acme/acme-web/issues/42\""),
        "{html}"
    );
    assert!(
        html.contains("owner priority: queued with tehas:next"),
        "{html}"
    );
    for f in ["acme-api", "acme-docs", "acme-web"] {
        assert!(
            html.contains(&format!("value=\"{f}\">{f}</label>")),
            "{html}"
        );
    }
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
    // acme-docs runs what it reports, not what factory.toml says.
    assert!(
        html.contains(
            "<span class=\"tag\">v0.10.1</span><span class=\"problem\">at v0.10.0</span>"
        ),
        "{html}"
    );
    // A factory that never reported a tag is not drift, and acme-web runs
    // its tag.
    for clean in [
        "<span class=\"tag\">v0.9.0</span>",
        "<span class=\"tag\">v0.10.2</span>",
    ] {
        assert!(
            !html.contains(&format!("{clean}<span class=\"problem\">")),
            "{html}"
        );
    }
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script>alert"));
}

/// The Tag column is what the loop enforces, read from `status.json` every
/// 30 seconds. The settings held v0.10.2 for acme-web when the chat process
/// started; a merged change to factory.toml reaches the page without a
/// restart of the chat.
#[test]
fn the_tag_on_the_page_is_what_the_loop_reports_not_the_startup_settings() {
    let mut s = status();
    s["pools"][0]["factories"][0]["tag"] = serde_json::json!("v0.21.0");
    s["pools"][0]["factories"][0]["installed"] = serde_json::json!("v0.21.0");
    let html = pages::landing(
        Some(&s),
        &known(),
        &[FACTORY.to_owned()],
        Some("example.org"),
        1793280030,
        "",
        "",
    );
    assert!(html.contains("v0.21.0"), "{html}");
    assert!(
        !html.contains("v0.10.2"),
        "not the startup settings: {html}"
    );
}

/// A reported tag is text from a factory, and it goes through `escape` like
/// everything else on the page.
#[test]
fn a_reported_tag_is_escaped() {
    let mut s = status();
    s["pools"][0]["factories"][0]["tag"] = serde_json::json!("v0.20.0");
    s["pools"][0]["factories"][0]["installed"] =
        serde_json::json!("v0.20.1<script>alert(1)</script>");
    let html = pages::landing(
        Some(&s),
        &known(),
        &[FACTORY.to_owned()],
        Some("example.org"),
        1793280030,
        "",
        "",
    );
    assert!(
        html.contains(
            "<span class=\"problem\">at v0.20.1&lt;script&gt;alert(1)&lt;/script&gt;</span>"
        ),
        "{html}"
    );
    assert!(!html.contains("<script>alert"), "{html}");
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
        "",
        "",
    );
    assert!(html.contains("acme-web"));
    assert!(!html.contains("href=\"//"), "{html}");
}

#[tokio::test]
async fn usage_json_before_any_read_says_so() {
    let s = server().await;
    let a = s.get("/usage.json", "industry.example.org").await;
    assert_eq!(a.status, 200);
    assert!(a.kind.starts_with("application/json"), "{}", a.kind);
    assert_eq!(a.cache, "no-cache");
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    assert_eq!(v["age_seconds"], Value::Null);
    let panel = v["panel"].as_str().unwrap();
    assert!(panel.contains("Token use has not been read yet."), "{v}");
}

#[tokio::test]
async fn usage_json_is_the_answer_with_its_age_by_the_servers_clock() {
    let s = server().await;
    let answer = usage();
    s.app.set_usage(answer.clone(), seconds_now() - 40).unwrap();
    let a = s.get("/usage.json", "industry.example.org").await;
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    for key in [
        "at",
        "live_at",
        "behind_bytes",
        "in_flight",
        "last_5m",
        "hours",
        "days",
        "unreadable",
        "first_error",
    ] {
        assert_eq!(v[key], answer[key], "{key}");
    }
    let age = v["age_seconds"].as_i64().unwrap();
    assert!((40..50).contains(&age), "{age}");
    assert!(v["panel"].as_str().unwrap().contains("<svg"), "{v}");
}

#[tokio::test]
async fn a_failed_read_keeps_the_last_answer_and_its_age() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now() - 300).unwrap();
    s.app.usage_failed();
    let v = s.app.usage_json();
    assert!(v["age_seconds"].as_i64().unwrap() >= 300);
    assert_eq!(v["hours"], usage()["hours"]);
    let panel = v["panel"].as_str().unwrap();
    assert!(panel.contains("Token use is not available."), "{panel}");
    assert!(
        panel.contains("The last numbers, read 5 min ago."),
        "{panel}"
    );

    s.app.set_usage(usage(), seconds_now()).unwrap();
    let panel = s.app.usage_json()["panel"].as_str().unwrap().to_owned();
    assert!(!panel.contains("not available"), "{panel}");
}

#[tokio::test]
async fn a_gate_that_never_answered_is_not_available_on_page_and_json() {
    let s = server().await;
    s.app.usage_failed();
    s.app.set_status(status());
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("Token use is not available."), "{html}");
    assert!(html.contains("1 of 4 cycles running"), "the factories stay");
    let v = s.app.usage_json();
    assert_eq!(v["age_seconds"], Value::Null);
    let panel = v["panel"].as_str().unwrap();
    assert!(panel.contains("Token use is not available."), "{panel}");
}

#[tokio::test]
async fn an_answer_that_does_not_read_is_refused_and_keeps_the_last() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let mut bad = usage();
    bad["hours"] = serde_json::json!("many");
    assert!(s.app.set_usage(bad, seconds_now()).is_err());
    assert_eq!(s.app.usage_json()["hours"], usage()["hours"]);
}

#[tokio::test]
async fn usage_is_only_on_the_landing_site() {
    let s = server().await;
    assert_eq!(s.get("/usage.json", "chat.example.org").await.status, 404);
}

#[tokio::test]
async fn the_panel_sits_below_the_factories_and_renders_in_the_first_page() {
    let s = server().await;
    s.app.set_status(status());
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    let panel = html.find("id=\"usage\"").unwrap();
    let pool = html.find("id=\"pool-main\"").unwrap();
    assert!(pool < panel, "{html}");
    assert!(html.contains("<svg"), "{html}");
    assert!(
        html.contains("<script src=\"/landing.js\" defer></script>"),
        "{html}"
    );
}

#[tokio::test]
async fn the_landing_script_is_served() {
    let s = server().await;
    let a = s.get("/landing.js", "industry.example.org").await;
    assert_eq!(a.status, 200);
    assert!(a.kind.starts_with("text/javascript"), "{}", a.kind);
    assert!(a.text().contains("/usage.json"));
}

/// The number a line `const name = 123;` of the script holds.
fn script_const(script: &str, name: &str) -> u64 {
    let start = script
        .find(&format!("const {name} = "))
        .unwrap_or_else(|| panic!("no {name} in the script"));
    let rest = &script[start + "const  = ".len() + name.len()..];
    rest[..rest.find(';').unwrap()].parse().unwrap()
}

#[tokio::test]
async fn a_poll_that_hangs_is_given_up_before_the_next_one() {
    let s = server().await;
    let script = s.get("/landing.js", "industry.example.org").await.text();
    assert!(
        script.contains("signal: AbortSignal.timeout(WAIT_MS)"),
        "an unanswered read must reach the offline note"
    );
    assert!(script_const(&script, "WAIT_MS") < script_const(&script, "EVERY_MS"));
}

#[test]
fn colours_survive_a_restart() {
    let d = dir();
    let open = || {
        let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        App::new(store, notify, Vec::new())
    };
    let z = |input: u64| {
        serde_json::json!({"at": "2026-11-01T11", "factory": "f", "pool": "main", "model": "z",
                           "requests": 1, "unknown": 0, "input": input, "output": 0, "cached": 0})
    };
    let mut before = usage();
    before["hours"] = serde_json::json!([z(900_000)]);
    before["days"] = serde_json::json!([]);
    before["last_5m"] = serde_json::json!([]);
    before["in_flight"] = serde_json::json!([]);
    open().set_usage(before, 1793280000).unwrap();

    // `z` is now the smallest; a fresh book would hand the first colour to `m`.
    let app = open();
    let mut after = usage();
    after["hours"].as_array_mut().unwrap().push(z(1));
    app.set_usage(after, 1793280000).unwrap();
    let panel = app.usage_json()["panel"].as_str().unwrap().to_owned();
    assert!(
        panel.contains("<li><i class=\"swatch m1\"></i>z</li>"),
        "{panel}"
    );
}

const OTHER_MODEL: &str = "large";
const OTHER_FACTORY: &str = "acme-api";
const HIDDEN_ERROR: &str = "the text of a line nobody here should read";

fn with_error() -> Value {
    let mut v = usage();
    v["first_error"] = serde_json::json!(HIDDEN_ERROR);
    v["unreadable"] = serde_json::json!(1);
    v
}

/// The last directive of a page's policy, the one that says who may frame it.
fn frame_ancestors(csp: &str) -> &str {
    csp.rsplit(';').next().unwrap().trim()
}

#[tokio::test]
async fn a_factorys_page_shows_only_that_factory() {
    let s = server().await;
    s.app.set_status(status());
    s.app.set_usage(with_error(), seconds_now()).unwrap();
    let page = s.get("/factory/acme-web", "industry.example.org").await;
    assert_eq!(page.status, 200);
    assert!(page.kind.starts_with("text/html"), "{}", page.kind);
    let html = page.text();
    assert!(html.contains("<script src=\"/landing.js\" defer></script>"));
    assert!(html.contains("id=\"usage-body\""), "{html}");
    assert!(html.contains("Through the gateway"), "{html}");
    assert!(html.contains("acme-web"), "{html}");
    for never in [OTHER_FACTORY, OTHER_MODEL, HIDDEN_ERROR, "millwright"] {
        assert!(!html.contains(never), "{never} in {html}");
    }
}

#[tokio::test]
async fn a_factorys_page_has_no_link_to_anything_else() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let html = s
        .get("/factory/acme-web", "industry.example.org")
        .await
        .text();
    assert!(!html.contains("<a "), "{html}");
}

#[tokio::test]
async fn a_factorys_usage_json_is_the_panel_and_nothing_else() {
    let s = server().await;
    s.app.set_usage(with_error(), seconds_now()).unwrap();
    let a = s
        .get("/factory/acme-web/usage.json", "industry.example.org")
        .await;
    assert_eq!(a.status, 200);
    assert!(a.kind.starts_with("application/json"), "{}", a.kind);
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["panel"]);
    let text = a.text();
    for never in [OTHER_FACTORY, OTHER_MODEL, HIDDEN_ERROR, "\"factory\""] {
        assert!(!text.contains(never), "{never} in {text}");
    }
    assert!(v["panel"].as_str().unwrap().contains("usage-graph"));
}

#[tokio::test]
async fn a_factorys_panel_says_when_nothing_has_been_read() {
    let s = server().await;
    let v: Value = serde_json::from_slice(
        &s.get("/factory/acme-web/usage.json", "industry.example.org")
            .await
            .body,
    )
    .unwrap();
    assert!(v["panel"].as_str().unwrap().contains("not been read yet"));
    s.app.usage_failed();
    let html = s
        .get("/factory/acme-web", "industry.example.org")
        .await
        .text();
    assert!(html.contains("not available"), "{html}");
}

#[tokio::test]
async fn a_factory_with_no_rows_reads_as_idle() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let html = s
        .get("/factory/acme-docs", "industry.example.org")
        .await
        .text();
    assert!(html.contains("No requests through the gateway"), "{html}");
    assert!(!html.contains(OTHER_FACTORY), "{html}");
}

#[tokio::test]
async fn a_name_outside_the_settings_is_not_found_even_with_rows() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    // The fixture has rows for millwright, which is no factory of `known`.
    for path in [
        "/factory/millwright",
        "/factory/millwright/usage.json",
        "/factory/nobody",
        "/factory/nobody/usage.json",
        "/factory/acme-web/",
        "/factory/acme-web/other",
        "/factory/",
        "/factory",
    ] {
        let a = s.get(path, "industry.example.org").await;
        assert_eq!(a.status, 404, "{path}");
        assert_eq!(a.text(), "Not found.\n", "{path}");
    }
}

#[tokio::test]
async fn a_factorys_page_is_only_on_the_landing_site() {
    let s = server().await;
    assert_eq!(
        s.get("/factory/acme-web", "chat.example.org").await.status,
        404
    );
}

#[tokio::test]
async fn only_a_factory_with_a_panel_can_be_framed_and_only_by_its_dashboard() {
    let s = server().await;
    s.app.set_status(status());
    let with = s.get("/factory/acme-web", "industry.example.org").await;
    assert_eq!(
        frame_ancestors(&with.csp),
        "frame-ancestors http://acme-web.tehas"
    );
    let without = s.get("/factory/acme-api", "industry.example.org").await;
    assert_eq!(frame_ancestors(&without.csp), "frame-ancestors 'none'");
    let rest = |csp: &str| csp.rsplit_once(';').unwrap().0.to_owned();
    assert_eq!(rest(&with.csp), rest(&without.csp));
    assert!(with.csp.contains("connect-src 'self'"), "{}", with.csp);

    let landing = s.get("/", "industry.example.org").await;
    assert_eq!(frame_ancestors(&landing.csp), "frame-ancestors 'none'");
    let chat = s.get("/", "chat.example.org").await;
    assert_eq!(frame_ancestors(&chat.csp), "frame-ancestors 'none'");
}

#[tokio::test]
async fn each_known_factorys_row_links_to_its_page() {
    let s = server().await;
    s.app.set_status(status());
    let html = s.get("/", "industry.example.org").await.text();
    for name in ["acme-web", "acme-api"] {
        let link = format!("<a href=\"/factory/{name}\">tokens</a>");
        assert!(html.contains(&link), "{link} not in {html}");
    }
}

#[tokio::test]
async fn a_row_the_settings_do_not_know_has_no_link_to_a_page() {
    let s = server().await;
    let mut v = status();
    v["pools"][0]["factories"][0]["name"] = serde_json::json!("stranger");
    s.app.set_status(v);
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("stranger"), "{html}");
    assert!(!html.contains("/factory/stranger"), "{html}");
}

#[tokio::test]
async fn the_script_polls_beside_its_own_page() {
    let s = server().await;
    let script = s.get("/landing.js", "industry.example.org").await.text();
    assert!(!script.contains("\"/usage.json\""), "{script}");
    assert!(script.contains("location.pathname"), "{script}");
}

/// The release, as `release.yml` reads it: the first version line of the
/// industry crate.
fn industry_version() -> String {
    let toml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../industry/Cargo.toml"
    ))
    .unwrap();
    toml.lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn every_page_names_the_release_in_its_foot() {
    let foot = "<footer class=\"foot";
    let release = format!("tehas industry v{}", industry_version());
    assert_eq!(pages::VERSION, industry_version());
    let s = server().await;
    for (path, host) in [
        ("/", "industry.example.org"),
        ("/factory/acme-web", "industry.example.org"),
        ("/", "chat.example.org"),
    ] {
        let page = s.get(path, host).await;
        assert_eq!(page.status, 200, "{host}{path}");
        let html = page.text();
        let at = html
            .find(foot)
            .unwrap_or_else(|| panic!("{host}{path}: no foot"));
        assert!(html[at..].contains(&release), "{host}{path}: {html}");
        assert!(!html.contains("{{foot}}"), "{host}{path}");
    }
}

#[test]
fn the_endpoints_show_each_pools_url_and_models_and_no_key() {
    let html = pages::endpoints(&[settings::Endpoint {
        pool: "main".to_owned(),
        url: "http://gateway.tehas/main/v1".to_owned(),
        models: vec!["qwen3.8-flash-next".to_owned(), "<x>".to_owned()],
    }]);
    assert!(html.contains("<h2>Endpoints</h2>"), "{html}");
    assert!(
        html.contains("<code>http://gateway.tehas/main/v1</code>"),
        "{html}"
    );
    assert!(html.contains("qwen3.8-flash-next, &lt;x&gt;"), "{html}");
    assert!(html.contains("sudo industry developer key"), "{html}");
    assert!(!html.to_lowercase().contains("bearer"), "{html}");
}

#[test]
fn the_landing_page_shows_pools_then_tokens_then_activity_then_endpoints() {
    let mut k = known();
    k.endpoints = vec![settings::Endpoint {
        pool: "main".to_owned(),
        url: "http://gateway.tehas/main/v1".to_owned(),
        models: vec!["m".to_owned()],
    }];
    let html = pages::landing(
        Some(&status()),
        &k,
        &[],
        None,
        seconds_now(),
        "<section id=\"usage-mark\"></section>",
        "<section id=\"activity-mark\"></section>",
    );
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {html}"))
    };
    assert!(at("Industry's last turn was") < at("<h2>Pool "), "{html}");
    assert!(at("<h2>Pool ") < at("usage-mark"), "{html}");
    assert!(at("usage-mark") < at("activity-mark"), "{html}");
    assert!(at("activity-mark") < at("id=\"endpoints\""), "{html}");
}

#[test]
fn each_section_with_an_id_is_a_menu_item_in_page_order() {
    let mut k = known();
    k.endpoints = vec![settings::Endpoint {
        pool: "main".to_owned(),
        url: "http://gateway.tehas/main/v1".to_owned(),
        models: vec!["m".to_owned()],
    }];
    let html = pages::landing(
        Some(&status()),
        &k,
        &[],
        None,
        seconds_now(),
        "<section class=\"panel\" id=\"usage\"><h2>Token use</h2></section>",
        "<section class=\"panel\" id=\"activity\"><h2>Millwright activity</h2></section>",
    );
    let nav = html
        .split_once("<nav class=\"tabs\" aria-label=\"Sections\">")
        .and_then(|(_, n)| n.split_once("</nav>"))
        .map(|(n, _)| n)
        .unwrap_or_else(|| panic!("{html}"));
    let ids: Vec<&str> = nav
        .split("href=\"#")
        .skip(1)
        .map(|h| h.split('"').next().unwrap())
        .collect();
    assert!(ids[0].starts_with("pool-"), "{nav}");
    assert_eq!(
        ids[ids.len() - 3..],
        ["usage", "activity", "endpoints"],
        "{nav}"
    );
    for id in &ids {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id}: {html}");
    }
    assert!(nav.contains(">Token use</a>"), "{nav}");
    assert!(nav.contains(">Endpoints</a>"), "{nav}");
}

#[test]
fn a_section_without_an_id_is_no_menu_item() {
    assert_eq!(
        pages::tabs("<section class=\"panel\"><h2>Factories</h2></section>"),
        ""
    );
    assert_eq!(
        pages::tabs("<section id=\"a\"><h2>A</h2></section><section><h2>B</h2></section>"),
        "<a class=\"tab\" href=\"#a\">A</a>"
    );
}

#[test]
fn no_endpoints_draw_nothing() {
    assert_eq!(pages::endpoints(&[]), "");
    let html = pages::landing(Some(&status()), &known(), &[], None, seconds_now(), "", "");
    assert!(!html.contains("Endpoints"), "{html}");
}

// --- The live stream of tokens per second ---------------------------------------

/// A line of the gate's `live --json` with `factory`'s model `m` at `n` a
/// second for all 300 seconds.
fn live_line(rows: &[(&str, u64)]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(factory, n)| {
            serde_json::json!({"factory": factory, "person": "-", "pool": "main",
                               "model": "m", "tokens": vec![*n; 300]})
        })
        .collect();
    serde_json::json!({"at": "2026-11-01T12:00:07Z", "live_at": "2026-11-01T12:00:07Z",
                       "seconds": {"end": "2026-11-01T12:00:06Z", "rows": rows}})
}

impl Server {
    /// The `second` events of the stream at `path`, read until `count` came.
    async fn seconds(&self, path: &str, count: usize, between: impl Fn(usize)) -> Vec<Value> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .uri(path)
            .header("host", "industry.example.org")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "text/event-stream");
        let mut body = resp.into_body();
        let mut text = String::new();
        let mut out = Vec::new();
        while out.len() < count {
            let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
                .await
                .expect("an event in time")
                .unwrap()
                .unwrap();
            if let Ok(data) = frame.into_data() {
                text.push_str(std::str::from_utf8(&data).unwrap());
            }
            while let Some(end) = text.find("\n\n") {
                let event: String = text.drain(..end + 2).collect();
                if let Some(data) = event.strip_prefix("event: second\ndata: ") {
                    out.push(serde_json::from_str(data.trim_end()).unwrap());
                    between(out.len());
                }
            }
        }
        out
    }
}

#[tokio::test]
async fn the_live_stream_sends_the_block_now_and_with_each_line() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    s.app
        .set_live(&live_line(&[("acme-web", 7)]), seconds_now())
        .unwrap();
    let app = Arc::clone(&s.app);
    let events = s
        .seconds("/live", 2, move |n| {
            if n == 1 {
                app.set_live(&live_line(&[("acme-web", 9)]), seconds_now())
                    .unwrap();
            }
        })
        .await;
    let first = events[0]["html"].as_str().unwrap();
    assert!(first.contains("<b>7</b><small>t/s</small>"), "{first}");
    let flight = events[0]["flight"].as_str().unwrap();
    assert!(
        flight.starts_with("<h3>Requests in flight</h3>"),
        "{flight}"
    );
    assert!(first.contains("<polyline"), "{first}");
    let second = events[1]["html"].as_str().unwrap();
    assert!(second.contains("<b>9</b><small>t/s</small>"), "{second}");
}

#[tokio::test]
async fn a_factorys_live_stream_has_only_its_seconds() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    s.app
        .set_live(
            &live_line(&[("acme-web", 7), ("acme-api", 100)]),
            seconds_now(),
        )
        .unwrap();
    let events = s.seconds("/factory/acme-web/live", 1, |_| {}).await;
    let html = events[0]["html"].as_str().unwrap();
    assert!(html.contains("<b>7</b><small>t/s</small>"), "{html}");
    assert_eq!(
        s.get("/factory/nobody/live", "industry.example.org")
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn an_old_line_of_seconds_draws_no_line() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    s.app
        .set_live(&live_line(&[("acme-web", 7)]), seconds_now() - 31)
        .unwrap();
    let panel = s.app.usage_json()["panel"].as_str().unwrap().to_owned();
    assert!(!panel.contains("<polyline"), "{panel}");
    assert!(panel.contains("No line"), "{panel}");
}

#[tokio::test]
async fn the_panel_draws_the_line_once_seconds_have_come() {
    let s = server().await;
    s.app.set_usage(usage(), seconds_now()).unwrap();
    s.app
        .set_live(&live_line(&[("acme-web", 7)]), seconds_now())
        .unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("id=\"usage-second\""), "{html}");
    assert!(html.contains("<polyline"), "{html}");
    assert!(
        s.app
            .set_live(&serde_json::json!({}), seconds_now())
            .is_err()
    );
}
