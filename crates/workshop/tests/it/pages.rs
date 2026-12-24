//! The pages: the chat page and its files, and the landing page drawn on the
//! server from `industry status --json`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::pages;
use workshop::web::App;
use workshop::{
    CHAT_CSS, CHAT_JS, CHAT_JS_IMPORTS, INDUSTRY_CHAT_TALK_RENDER_JS, KIT_CSS, LANDING_JS,
    PAGES_CSS, SOLID_JS, THEME_BEESKNEES26_CSS, THEME_INDUSTRY_CSS,
};
use workshop_sessions::Sink;

use workshop_sync::Known;
use workshop_sync::Store;

use crate::support::{FACTORY, Quiet, seconds_now};

const HOST: &str = "industry.example.org";

fn dir() -> TestDir {
    TestDir::new("chat-pages")
}

fn status() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/status.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The app's reads, fed the JSON the gate prints, as the watchers feed them
/// what they read.
trait Feed {
    fn feed_status(&self, v: Value);
    fn feed_usage(&self, v: Value, at: i64) -> Result<(), String>;
    fn feed_live(&self, v: &Value, at: i64) -> Result<(), String>;
}

impl Feed for App {
    fn feed_status(&self, v: Value) {
        self.set_status(snapshot(&v));
    }

    fn feed_usage(&self, v: Value, at: i64) -> Result<(), String> {
        let answer = serde_json::from_value(v).map_err(|e| e.to_string())?;
        self.set_usage(answer, at)
    }

    fn feed_live(&self, v: &Value, at: i64) -> Result<(), String> {
        let live = workshop_sync::read_live(&v.to_string())?;
        self.board().set_live(live, at);
        Ok(())
    }
}

fn snapshot(v: &Value) -> wire::View {
    serde_json::from_value(v.clone()).expect("a status")
}

/// `pages::landing` of the status as the gate printed it.
fn landing_value(
    status: Option<&Value>,
    known: &Known,
    chat: &[String],
    opts: &pages::Landing,
) -> String {
    pages::landing(status.map(snapshot).as_ref(), known, chat, opts)
}

/// `pages::features` of the status as the gate printed it.
fn features_of(status: Option<&Value>) -> String {
    pages::features(status.map(snapshot).as_ref())
}

fn known() -> Known {
    Known {
        factories: BTreeSet::from([
            "acme-web".to_owned(),
            "acme-api".to_owned(),
            "acme-docs".to_owned(),
        ]),
        repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
        endpoints: Vec::new(),
    }
}

fn usage() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

struct Server {
    _dir: TestDir,
    addr: SocketAddr,
    app: Arc<App>,
}

async fn server() -> Server {
    let d = dir();
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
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
    etag: String,
    encoding: String,
    vary: String,
    body: Bytes,
}

impl Answer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl Server {
    async fn get(&self, path: &str, host: &str) -> Answer {
        self.get_with(path, host, &[]).await
    }

    async fn get_with(&self, path: &str, host: &str, headers: &[(&str, &str)]) -> Answer {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder().uri(path).header("host", host);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = req.body(Full::new(Bytes::new())).unwrap();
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
        let etag = header("etag");
        let encoding = header("content-encoding");
        let vary = header("vary");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            kind,
            cache,
            csp,
            etag,
            encoding,
            vary,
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
        // The modules the page's script imports, in the head, at the paths
        // its imports ask for, and the page's module. No import map.
        format!(
            "<link rel=\"stylesheet\" href=\"{CHAT_CSS}\">\n{}</head>",
            CHAT_JS_IMPORTS
                .iter()
                .map(|p| format!("<link rel=\"modulepreload\" href=\"{p}\">\n"))
                .collect::<String>()
        ),
        format!("<script type=\"module\" src=\"{CHAT_JS}\"></script>"),
        // The islands' render modules and Solid load with the page.
        "<link rel=\"modulepreload\" href=\"/industry-chat-talk.render.js\">".to_owned(),
        "<link rel=\"modulepreload\" href=\"/vendor/tehas/host/fun/kit/vendor/solid.js\">"
            .to_owned(),
        "<link rel=\"modulepreload\" href=\"/kit.js\">".to_owned(),
        "<link rel=\"modulepreload\" href=\"/swap.js\">".to_owned(),
        // The kit's rules lay the islands out before they draw.
        format!(
            "href=\"{THEME_BEESKNEES26_CSS}\">\n<link rel=\"stylesheet\" href=\"{PAGES_CSS}\">\n\
             <link rel=\"stylesheet\" href=\"{KIT_CSS}\">\n\
             <link rel=\"stylesheet\" href=\"{THEME_INDUSTRY_CSS}\">\n<link rel=\"stylesheet\" href=\"{CHAT_CSS}\">"
        ),
        format!("href=\"{CHAT_CSS}\""),
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">".to_owned(),
    ] {
        assert!(html.contains(&want), "{want} not in {html}");
    }
    // Under a policy of the site's own scripts alone, with no script inside
    // the page to allow by hash.
    assert!(!html.contains("importmap"), "{html}");
    assert_eq!(html.matches("<script").count(), 1, "{html}");
    assert!(page.csp.contains("script-src 'self';"), "{}", page.csp);
    assert!(!page.csp.contains("sha256"), "{}", page.csp);

    let js = s.get(CHAT_JS, "chat.example.org").await;
    assert_eq!(js.status, 200);
    assert!(js.kind.starts_with("text/javascript"), "{}", js.kind);
    // Named by the hash of its bytes, it is kept for good.
    assert_eq!(js.cache, "public, max-age=31536000, immutable");
    // The page sets no text from GitHub or pi as HTML: its islands bind
    // text as expressions in Solid's templates, and the only markup they put
    // in place is the server's rendered Markdown, through swap.js.
    // What it imports is asked for under its plain name, so it is checked
    // before each use, and costs no body while it reads the same.
    let talk = s
        .get("/industry-chat-talk.render.js", "chat.example.org")
        .await;
    assert_eq!(talk.status, 200);
    assert!(talk.kind.starts_with("text/javascript"), "{}", talk.kind);
    assert_eq!(talk.cache, "no-cache");
    let hashed = s
        .get(INDUSTRY_CHAT_TALK_RENDER_JS, "chat.example.org")
        .await;
    assert_eq!(talk.body, hashed.body);
    assert!(!talk.etag.is_empty());
    let held = s
        .get_with(
            "/industry-chat-talk.render.js",
            "chat.example.org",
            &[("if-none-match", &talk.etag)],
        )
        .await;
    assert_eq!(held.status, 304);
    assert!(held.body.is_empty());
    // The kit and Solid are served where the islands' imports point.
    for path in [
        "/vendor/tehas/host/fun/kit/island.js",
        "/vendor/tehas/host/fun/kit/state.js",
        "/vendor/tehas/host/fun/kit/vendor/solid.js",
    ] {
        let a = s.get(path, "chat.example.org").await;
        assert_eq!(a.status, 200, "{path}");
        assert_eq!(a.cache, "no-cache", "{path}");
    }
    let solid = s
        .get(
            "/vendor/tehas/host/fun/kit/vendor/solid.js",
            "chat.example.org",
        )
        .await;
    assert_eq!(solid.body, s.get(SOLID_JS, "chat.example.org").await.body);
    for script in [js.text(), talk.text()] {
        assert!(!script.contains("innerHTML"));
        assert!(!script.contains("Markdown."));
    }
    assert!(talk.text().contains("Swap.nodes(r.html)"));
    assert!(talk.text().contains(">${r.text}</div>"));
    // A sender's line is drawn apart from the administrator's, with its
    // name (chat.test.html checks how).
    let model = include_str!("../../assets/industry-chat-talk.model.js");
    assert!(model.contains("case \"sender\":"));
    assert!(model.contains("row(\"msg sender\""));

    for css in [CHAT_CSS, THEME_BEESKNEES26_CSS, THEME_INDUSTRY_CSS] {
        let a = s.get(css, "chat.example.org").await;
        assert_eq!(a.status, 200, "{css}");
        assert!(a.kind.starts_with("text/css"), "{css}: {}", a.kind);
    }
    // Of the factory dashboard's stylesheet, only the rules the pages share
    // with it, which is what its name holds the hash of.
    let pages = s.get(PAGES_CSS, "chat.example.org").await;
    assert_eq!(pages.cache, "public, max-age=31536000, immutable");
    assert_eq!(pages.text(), site::theme::pages().unwrap());
    assert!(pages.text().starts_with("* { box-sizing: border-box; }"));
    assert!(!pages.text().contains(".topbar nav"));
    // The theme is the pinned tehas release's, naming its fonts where this
    // server keeps them, and every font it names is served.
    let theme = s
        .get(THEME_BEESKNEES26_CSS, "chat.example.org")
        .await
        .text();
    assert_eq!(theme, site::theme::theme_at("/fonts/"));
    for (font, bytes) in site::theme::FONTS {
        assert!(theme.contains(&format!("url(\"/fonts/{font}\")")), "{font}");
        let a = s.get(&format!("/fonts/{font}"), "chat.example.org").await;
        assert_eq!(a.status, 200, "{font}");
        assert_eq!(a.kind, "font/woff2", "{font}");
        assert_eq!(a.body, bytes, "{font}");
    }
    let ofl = s.get("/fonts/IBMPlex-OFL.txt", "chat.example.org").await;
    assert_eq!(ofl.status, 200);
    assert!(ofl.text().contains("SIL Open Font License"));

    for host in ["chat.example.org", "industry.example.org"] {
        let logo = s.get("/favicon.svg", host).await;
        assert_eq!(logo.status, 200, "{host}");
        assert_eq!(logo.kind, "image/svg+xml", "{host}");
        assert!(logo.text().starts_with("<svg"), "{host}");
        // The wordmark is the pinned release's file, as it ships it.
        let word = s.get("/tehas-logotype.svg", host).await;
        assert_eq!(word.status, 200, "{host}");
        assert_eq!(word.kind, "image/svg+xml", "{host}");
        assert_eq!(word.body, site::theme::LOGOTYPE, "{host}");
    }

    // The landing page uses the same theme and fonts.
    let theme = s.get(THEME_BEESKNEES26_CSS, "industry.example.org").await;
    assert_eq!(theme.status, 200);

    assert_eq!(s.get("/nothing.js", "chat.example.org").await.status, 404);
    // Markdown is rendered on the server, and the browser's renderer is gone.
    assert_eq!(s.get("/markdown.js", "chat.example.org").await.status, 404);
    assert_eq!(
        s.get("/chat.test.html", "chat.example.org").await.status,
        404
    );
}

#[tokio::test]
async fn scripts_and_styles_go_out_gzip_to_a_browser_that_takes_it() {
    let s = server().await;
    let gzip = [("accept-encoding", "gzip, deflate, br")];
    let plain = include_bytes!("../../assets/chat.js");
    let js = s.get_with(CHAT_JS, "chat.example.org", &gzip).await;
    assert_eq!(js.status, 200);
    assert_eq!(js.encoding, "gzip");
    assert_eq!(js.vary, "accept-encoding");
    assert_eq!(js.cache, "public, max-age=31536000, immutable");
    assert_eq!(js.body, site::gzip::gzip(plain).unwrap());
    // Asked again, the same bytes: compressed once.
    let again = s.get_with(CHAT_JS, "chat.example.org", &gzip).await;
    assert_eq!(again.body, js.body);

    // A browser that does not take gzip gets the file as it is.
    let js = s
        .get_with(CHAT_JS, "chat.example.org", &[("accept-encoding", "br")])
        .await;
    assert_eq!(js.encoding, "");
    assert_eq!(js.vary, "accept-encoding");
    assert_eq!(&js.body[..], plain);

    // The theme goes out as served, its font paths rewritten, then packed.
    let theme = s
        .get_with(THEME_BEESKNEES26_CSS, "chat.example.org", &gzip)
        .await;
    assert_eq!(theme.encoding, "gzip");
    let rewritten = site::theme::theme_at("/fonts/");
    assert_eq!(theme.body, site::gzip::gzip(rewritten.as_bytes()).unwrap());

    // A page, a font and the favicon are not packed here.
    for path in [
        "/",
        "/fonts/IBMPlexSans-400.woff2",
        "/favicon.svg",
        "/tehas-logotype.svg",
    ] {
        let a = s.get_with(path, "chat.example.org", &gzip).await;
        assert_eq!(a.encoding, "", "{path}");
    }
}

#[tokio::test]
async fn landing_opens_with_the_last_turn_and_the_pools() {
    let s = server().await;
    s.app.feed_status(status());
    s.app.board().set_activity(vec![workshop_sync::Act {
        seq: 1,
        at: seconds_now() - 60,
        factory: "acme-web".to_owned(),
        issue: 42,
        verb: "label".to_owned(),
        detail: "owner priority: queued with tehas:ready".to_owned(),
    }]);
    s.app.feed_usage(usage(), seconds_now()).unwrap();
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
    // No sign-in is set up here, so no landing origin: the number stands
    // alone, as a ticket's address on its own site is the ports' link.
    assert!(
        html.contains("<span class=\"act-ticket\">#42</span>"),
        "{html}"
    );
    assert!(
        html.contains("owner priority: queued with tehas:ready"),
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

    s.app.feed_status(status());
    let page = s.get("/", "industry.example.org").await;
    assert_eq!(page.status, 200);
    assert!(page.kind.starts_with("text/html"), "{}", page.kind);
    let html = page.text();
    for want in [
        // The logo, in the header and the browser tab, then the wordmark and
        // the product tag.
        "<img src=\"/favicon.svg\" alt=\"\"",
        "<img class=\"wordmark\" src=\"/tehas-logotype.svg\" alt=\"tehas\" width=\"92\" height=\"26\"><small>industry</small></div>",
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
    let html = landing_value(
        Some(&s),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: Some("example.org".to_owned()),
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    );
    assert!(html.contains("v0.21.0"), "{html}");
    assert!(
        !html.contains("v0.10.2"),
        "not the startup settings: {html}"
    );
}

/// Each factory Obeya is on for links to it, in a tab of its own, and no
/// other factory does.
#[test]
fn the_landing_page_links_obeya_where_it_is_on() {
    let opts = |obeya: Option<pages::ObeyaLinks>| pages::Landing {
        obeya,
        login: None,
        now: 1793280030,
        domain: Some("example.org".to_owned()),
        reading: Default::default(),
        usage: String::new(),
        activity: String::new(),
        achievements: String::new(),
        shell: None,
    };
    let html = landing_value(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        &opts(Some(pages::ObeyaLinks {
            origin: "http://obeya.example.org".to_owned(),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        })),
    );
    let link = "<a href=\"http://obeya.example.org/f/acme-web/\" target=\"_blank\" \
                rel=\"noopener\">Obeya ↗</a>";
    assert!(html.contains(link), "{html}");
    assert_eq!(
        html.matches("http://obeya.example.org/").count(),
        1,
        "{html}"
    );
    let html = landing_value(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        &opts(None),
    );
    assert!(!html.contains("Obeya"), "{html}");
}

/// A reported tag is text from a factory, and it goes through `escape` like
/// everything else on the page.
#[test]
fn a_reported_tag_is_escaped() {
    let mut s = status();
    s["pools"][0]["factories"][0]["tag"] = serde_json::json!("v0.20.0");
    s["pools"][0]["factories"][0]["installed"] =
        serde_json::json!("v0.20.1<script>alert(1)</script>");
    let html = landing_value(
        Some(&s),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: Some("example.org".to_owned()),
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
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
    let html = landing_value(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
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
    s.app
        .feed_usage(answer.clone(), seconds_now() - 40)
        .unwrap();
    let a = s.get("/usage.json", "industry.example.org").await;
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    for key in ["at", "live_at", "behind_bytes", "unreadable"] {
        assert_eq!(v[key], answer[key], "{key}");
    }
    let age = v["age_seconds"].as_i64().unwrap();
    assert!((40..50).contains(&age), "{age}");
    assert!(v["panel"].as_str().unwrap().contains("<svg"), "{v}");
}

#[tokio::test]
async fn a_failed_read_keeps_the_last_answer_and_its_age() {
    let s = server().await;
    s.app.feed_usage(usage(), seconds_now() - 300).unwrap();
    s.app.board().usage_failed();
    let v = s.app.usage_json();
    assert!(v["age_seconds"].as_i64().unwrap() >= 300);
    assert_eq!(v["at"], usage()["at"]);
    let panel = v["panel"].as_str().unwrap();
    assert!(panel.contains("Token use is not available."), "{panel}");
    assert!(
        panel.contains("The last numbers, read 5 min ago."),
        "{panel}"
    );

    s.app.feed_usage(usage(), seconds_now()).unwrap();
    let panel = s.app.usage_json()["panel"].as_str().unwrap().to_owned();
    assert!(!panel.contains("not available"), "{panel}");
}

#[tokio::test]
async fn a_gate_that_never_answered_is_not_available_on_page_and_json() {
    let s = server().await;
    s.app.board().usage_failed();
    s.app.feed_status(status());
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
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    let before = unaged(&s.app.usage_json());
    let mut bad = usage();
    bad["hours"] = serde_json::json!("many");
    bad["at"] = serde_json::json!("2026-11-01T12:30:00Z");
    assert!(s.app.feed_usage(bad, seconds_now()).is_err());
    assert_eq!(s.app.usage_json()["at"], usage()["at"]);
    assert_eq!(unaged(&s.app.usage_json()), before);
}

/// The panel without its "Read N s ago", which a second can tick between
/// two reads of the same answer.
fn unaged(v: &Value) -> String {
    let panel = v["panel"].as_str().unwrap();
    match (panel.find("Read "), panel.find(" s ago.")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &panel[..a], &panel[b..]),
        _ => panel.to_owned(),
    }
}

/// `/usage.json` carries the panel and when it was read, never the gate's
/// rows: they name every factory and each person whose local work went
/// through the gateway, and `first_error` holds text from the records
/// (#1132). What the panel draws is the landing page's, which shows the
/// same.
#[tokio::test]
async fn usage_json_serves_no_rows_and_no_field_of_the_records() {
    let s = server().await;
    let mut answer = usage();
    answer["first_error"] = serde_json::json!("line 9: not json");
    s.app.feed_usage(answer, seconds_now()).unwrap();
    let a = s.get("/usage.json", "industry.example.org").await;
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "age_seconds",
            "at",
            "behind_bytes",
            "live_at",
            "panel",
            "unreadable"
        ]
    );
    let text = String::from_utf8_lossy(&a.body);
    assert!(!text.contains("\"person\""), "{text}");
}

#[tokio::test]
async fn usage_is_only_on_the_landing_site() {
    let s = server().await;
    assert_eq!(s.get("/usage.json", "chat.example.org").await.status, 404);
}

#[tokio::test]
async fn the_panel_sits_below_the_factories_and_renders_in_the_first_page() {
    let s = server().await;
    s.app.feed_status(status());
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    let panel = html.find("id=\"usage\"").unwrap();
    let pool = html.find("id=\"pool-main\"").unwrap();
    assert!(pool < panel, "{html}");
    assert!(html.contains("<svg"), "{html}");
    assert!(
        html.contains(&format!(
            "<script type=\"module\" src=\"{LANDING_JS}\"></script>"
        )),
        "{html}"
    );
}

#[tokio::test]
async fn the_landing_script_is_served() {
    let s = server().await;
    let a = s.get(LANDING_JS, "industry.example.org").await;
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
    let script = s.get(LANDING_JS, "industry.example.org").await.text();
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
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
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
    open().feed_usage(before, 1793280000).unwrap();

    // `z` is now the smallest; a fresh book would hand the first colour to `m`.
    let app = open();
    let mut after = usage();
    after["hours"].as_array_mut().unwrap().push(z(1));
    app.feed_usage(after, 1793280000).unwrap();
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

/// The landing page is not signed in: it shows the count of lines that did
/// not read, and never their error text, which can come from any line of the
/// records (#1133). The factory's page drops it by narrowing; the landing
/// must not need narrowing to hide it.
#[tokio::test]
async fn the_landing_page_shows_the_count_and_not_the_error_text() {
    let s = server().await;
    s.app.feed_status(status());
    s.app.feed_usage(with_error(), seconds_now()).unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("1 line did not read"), "{html}");
    assert!(!html.contains(HIDDEN_ERROR), "{html}");
    let a = s.get("/usage.json", "industry.example.org").await;
    let text = String::from_utf8_lossy(&a.body).to_string();
    assert!(text.contains("1 line did not read"), "{text}");
    assert!(!text.contains(HIDDEN_ERROR), "{text}");
}

/// The last directive of a page's policy, the one that says who may frame it.
fn frame_ancestors(csp: &str) -> &str {
    csp.rsplit(';').next().unwrap().trim()
}

#[tokio::test]
async fn a_factorys_page_shows_only_that_factory() {
    let s = server().await;
    s.app.feed_status(status());
    s.app.feed_usage(with_error(), seconds_now()).unwrap();
    let page = s.get("/factory/acme-web", "industry.example.org").await;
    assert_eq!(page.status, 200);
    assert!(page.kind.starts_with("text/html"), "{}", page.kind);
    let html = page.text();
    assert!(html.contains(&format!(
        "<script type=\"module\" src=\"{LANDING_JS}\"></script>"
    )));
    assert!(html.contains("id=\"usage-body\""), "{html}");
    assert!(html.contains("Through the gateway"), "{html}");
    assert!(html.contains("acme-web"), "{html}");
    for never in [OTHER_FACTORY, OTHER_MODEL, HIDDEN_ERROR, "millwright"] {
        assert!(!html.contains(never), "{never} in {html}");
    }
}

/// The shell's bar is the only way off a factory's page (#2098): the page's
/// own content links nothing else.
#[tokio::test]
async fn a_factorys_page_has_no_link_to_anything_else() {
    let s = server().await;
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    let html = s
        .get("/factory/acme-web", "industry.example.org")
        .await
        .text();
    let main = html
        .split_once("<main")
        .and_then(|(_, rest)| rest.split_once("</main>"))
        .map(|(inside, _)| inside)
        .expect("the page has its main");
    assert!(!main.contains("<a "), "{html}");
    assert!(html.contains("class=\"shell-bar\""), "{html}");
}

#[tokio::test]
async fn a_factorys_usage_json_is_the_panel_and_nothing_else() {
    let s = server().await;
    s.app.feed_usage(with_error(), seconds_now()).unwrap();
    let a = s
        .get("/factory/acme-web/usage.json", "industry.example.org")
        .await;
    assert_eq!(a.status, 200);
    assert!(a.kind.starts_with("application/json"), "{}", a.kind);
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    // The panel and the achievements: the two blocks a factory's page swaps in.
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["achievements", "panel"]);
    assert!(v["achievements"].as_str().unwrap().contains("achievements"));
    let text = a.text();
    for never in [OTHER_FACTORY, OTHER_MODEL, HIDDEN_ERROR, "\"factory\""] {
        assert!(!text.contains(never), "{never} in {text}");
    }
    assert!(v["panel"].as_str().unwrap().contains("usage-graph"));
}

#[tokio::test]
async fn a_factorys_head_line_holds_its_own_tokens_and_no_other_factories() {
    // The gate's `by_issue` carries a row for every factory that spent tokens.
    // The head line of a factory's page must add only its own: another
    // factory's numbers under this factory's name would be a figure no one
    // spent, and a leak the name check above cannot see.
    let s = server().await;
    assert!(
        usage()["by_issue"][OTHER_FACTORY]["7"]["input"] == 4000,
        "the fixture must hold a second factory's rows to prove anything"
    );
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    read_one(&s.app);
    let html = s.get("/factory/acme-web", HOST).await.text();
    let said = head_of(&html).expect("a head line");
    // acme-web's one row: 1,200 input and 300 output.
    assert!(
        said.contains("<b>1,500</b> tokens for the 7 days (300 output, 1,200 input)"),
        "{said}"
    );
    // None of acme-api's 4,900, and none of the two figures it is made of.
    for never in ["4,900", "4,000", "900"] {
        assert!(!said.contains(never), "{never} in {said}");
    }
    // Its poll says the same as its page: both are drawn from the narrowed read.
    let a = s.get("/factory/acme-web/usage.json", HOST).await;
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    let polled = head_of(v["achievements"].as_str().unwrap()).expect("a head line");
    assert_eq!(polled, said, "the poll's head line is the page's");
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
    s.app.board().usage_failed();
    let html = s
        .get("/factory/acme-web", "industry.example.org")
        .await
        .text();
    assert!(html.contains("not available"), "{html}");
}

#[tokio::test]
async fn a_factory_with_no_rows_reads_as_idle() {
    let s = server().await;
    s.app.feed_usage(usage(), seconds_now()).unwrap();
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
    s.app.feed_usage(usage(), seconds_now()).unwrap();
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
        // A page's 404 is plain; a call path's is a problem (#2093).
        if path.ends_with(".json") {
            let v: Value = serde_json::from_str(&a.text()).unwrap();
            assert_eq!(v["title"], "There is nothing here by that name.", "{path}");
        } else {
            assert_eq!(a.text(), "Not found.\n", "{path}");
        }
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
async fn no_page_can_be_framed() {
    let s = server().await;
    s.app.feed_status(status());
    for (path, host) in [
        ("/factory/acme-web", "industry.example.org"),
        ("/factory/acme-api", "industry.example.org"),
        ("/", "industry.example.org"),
        ("/", "chat.example.org"),
    ] {
        let page = s.get(path, host).await;
        assert_eq!(
            frame_ancestors(&page.csp),
            "frame-ancestors 'none'",
            "{host}{path}"
        );
        assert!(page.csp.contains("connect-src 'self'"), "{}", page.csp);
    }
}

#[tokio::test]
async fn each_known_factorys_row_links_to_its_page() {
    let s = server().await;
    s.app.feed_status(status());
    let html = s.get("/", "industry.example.org").await.text();
    for name in ["acme-web", "acme-api"] {
        let link = format!("<a href=\"/factory/{name}\">tokens</a>");
        assert!(html.contains(&link), "{link} not in {html}");
    }
}

/// Token spend is shown here only (#829): a factory on any tehas, old or
/// new, links "tokens" to its page here and never to its dashboard.
#[tokio::test]
async fn every_factorys_tokens_link_to_its_page_here() {
    let s = server().await;
    let mut v = status();
    assert_eq!(v["pools"][0]["factories"][0]["name"], "acme-web");
    for installed in ["v0.25.7", "v0.30.0", "v1.0.0"] {
        v["pools"][0]["factories"][0]["installed"] = json!(installed);
        s.app.feed_status(v.clone());
        let html = s.get("/", HOST).await.text();
        for name in ["acme-web", "acme-api"] {
            let link = format!("<a href=\"/factory/{name}\">tokens</a>");
            assert!(html.contains(&link), "{installed}: {link} not in {html}");
        }
        assert!(!html.contains("#period"), "{installed}: {html}");
        assert!(!html.contains(">details<"), "{installed}: {html}");
    }
}

#[tokio::test]
async fn a_row_the_settings_do_not_know_has_no_link_to_a_page() {
    let s = server().await;
    let mut v = status();
    v["pools"][0]["factories"][0]["name"] = serde_json::json!("stranger");
    s.app.feed_status(v);
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("stranger"), "{html}");
    assert!(!html.contains("/factory/stranger"), "{html}");
}

#[tokio::test]
async fn the_script_polls_beside_its_own_page() {
    let s = server().await;
    let script = s.get(LANDING_JS, "industry.example.org").await.text();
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
    let html = pages::endpoints(&[settings::view::Endpoint {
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

/// The status with a part checked and a line, so the liveness and the line
/// panels are drawn between the others, and the features and a disk with
/// every step off, so the page's foot is drawn too.
fn with_liveness_and_line() -> Value {
    let mut s = status();
    s["features"] = serde_json::json!(["millwright"]);
    s["disk"] = hold(false);
    s["liveness"] = serde_json::json!([
        {"name": "workshop", "factory": null, "failing_since": null, "why": null}
    ]);
    s["lines"] = serde_json::json!([
        {"factory": "acme-web", "record": null, "problem": "no line record read"}
    ]);
    s
}

#[test]
fn the_landing_page_shows_pools_tokens_line_and_liveness_activity_endpoints_features_disk() {
    let mut k = known();
    k.endpoints = vec![settings::view::Endpoint {
        pool: "main".to_owned(),
        url: "http://gateway.tehas/main/v1".to_owned(),
        models: vec!["m".to_owned()],
    }];
    let html = landing_value(
        Some(&with_liveness_and_line()),
        &k,
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: "<section id=\"usage-mark\"></section>".to_owned(),
            activity: "<section id=\"activity-mark\"></section>".to_owned(),
            achievements: "<section id=\"achievements-mark\"></section>".to_owned(),
            shell: None,
        },
    );
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {html}"))
    };
    assert!(at("Industry's last turn was") < at("<h2>Pool "), "{html}");
    assert!(at("<h2>Pool ") < at("usage-mark"), "{html}");
    assert!(at("usage-mark") < at("id=\"line\""), "{html}");
    assert!(at("id=\"line\"") < at("id=\"liveness\""), "{html}");
    assert!(at("id=\"liveness\"") < at("activity-mark"), "{html}");
    assert!(at("activity-mark") < at("achievements-mark"), "{html}");
    assert!(at("achievements-mark") < at("id=\"endpoints\""), "{html}");
    assert!(at("id=\"endpoints\"") < at("id=\"features\""), "{html}");
    assert!(at("id=\"features\"") < at("id=\"disk\""), "{html}");
}

/// The line and the liveness are one row of two: both inside the pair, the
/// line first, and nothing else in it. The style sheet makes it two columns
/// on a wide screen and one at the page's narrow breakpoint.
#[test]
fn the_line_and_the_liveness_share_a_row() {
    let html = landing_value(
        Some(&with_liveness_and_line()),
        &known(),
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    );
    let pair = html
        .split_once("<div class=\"pair\">")
        .and_then(|(_, p)| p.split_once("</section>\n</div>\n"))
        .map(|(p, _)| p)
        .unwrap_or_else(|| panic!("{html}"));
    assert_eq!(pair.matches("<section").count(), 2, "{pair}");
    let line = pair.find("id=\"line\"").unwrap_or_else(|| panic!("{pair}"));
    let live = pair
        .find("id=\"liveness\"")
        .unwrap_or_else(|| panic!("{pair}"));
    assert!(line < live, "{pair}");

    let css = include_str!("../../assets/chat.css");
    assert!(
        css.contains(
            ".landing .pair { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);"
        ),
        "two columns"
    );
    let narrow = css
        .split_once("@media (max-width: 900px) {")
        .and_then(|(_, m)| m.split_once("\n}"))
        .map(|(m, _)| m)
        .unwrap();
    assert!(
        narrow.contains(".landing .pair { grid-template-columns: minmax(0, 1fr); }"),
        "{narrow}"
    );
}

/// With only one of the two drawn, there is no row: the panel is a full
/// width one as the others are.
#[test]
fn one_of_line_and_liveness_is_no_row() {
    let mut s = with_liveness_and_line();
    s["lines"] = json!([]);
    let html = landing_value(
        Some(&s),
        &known(),
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    );
    assert!(html.contains("id=\"liveness\""), "{html}");
    assert!(!html.contains("id=\"line\""), "{html}");
    assert!(!html.contains("class=\"pair\""), "{html}");
}

#[test]
fn each_section_with_an_id_is_a_menu_item_in_page_order() {
    let mut k = known();
    k.endpoints = vec![settings::view::Endpoint {
        pool: "main".to_owned(),
        url: "http://gateway.tehas/main/v1".to_owned(),
        models: vec!["m".to_owned()],
    }];
    let html = landing_value(
        Some(&with_liveness_and_line()),
        &k,
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: "<section class=\"panel\" id=\"usage\"><h2>Token use</h2></section>".to_owned(),
            activity:
                "<section class=\"panel\" id=\"activity\"><h2>Millwright activity</h2></section>"
                    .to_owned(),
            achievements:
                "<section class=\"panel\" id=\"achievements\"><h2>Achievements</h2></section>"
                    .to_owned(),
            shell: None,
        },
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
    let pools = ids.iter().take_while(|i| i.starts_with("pool-")).count();
    assert_eq!(
        ids[pools..],
        [
            "usage",
            "line",
            "liveness",
            "activity",
            "achievements",
            "endpoints",
            "features",
            "disk"
        ],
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
    let html = landing_value(
        Some(&status()),
        &known(),
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    );
    assert!(!html.contains("Endpoints"), "{html}");
}

fn landing_drawn(status: &Value) -> String {
    landing_value(
        Some(status),
        &known(),
        &[],
        &pages::Landing {
            obeya: None,
            login: None,
            now: seconds_now(),
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: "<section id=\"activity-mark\"></section>".to_owned(),
            achievements: String::new(),
            shell: None,
        },
    )
}

#[test]
fn the_landing_page_lists_industrys_features_at_the_bottom() {
    let mut s = status();
    s["features"] = serde_json::json!(["gateway", "millwright", "<x>"]);
    let html = landing_drawn(&s);
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {html}"))
    };
    assert!(at("activity-mark") < at("id=\"features\""), "{html}");
    assert!(html.contains("<li><code>gateway</code></li>"), "{html}");
    assert!(html.contains("<li><code>millwright</code></li>"), "{html}");
    assert!(html.contains("<code>&lt;x&gt;</code>"), "escaped: {html}");
    assert!(html.contains("href=\"#features\">Features</a>"), "{html}");
}

#[test]
fn a_status_without_features_draws_nothing_about_them() {
    // The fixture is a status from before the list: it says nothing, and an
    // empty list says nothing either, not that everything is off.
    let old = status();
    assert!(old.get("features").is_none());
    for s in [old.clone(), {
        let mut s = old;
        s["features"] = serde_json::json!([]);
        s
    }] {
        let html = landing_drawn(&s);
        assert!(!html.contains("Features"), "{html}");
        assert!(!html.contains("id=\"features\""), "{html}");
    }
    assert_eq!(features_of(None), "");
}

// --- the achievements panel on the server -------------------------------------

#[tokio::test]
async fn the_achievements_panel_sits_after_the_activity_and_before_the_endpoints() {
    let s = server().await;
    s.app.feed_status(status());
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    read_one(&s.app);
    let html = s.get("/", "industry.example.org").await.text();
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {html}"))
    };
    // The order the design gives: pools, tokens, millwright's activity, the
    // achievements, then the endpoints. The id and the first heading are what
    // `pages::tabs` turns into a menu item, so both must be in the panel.
    assert!(
        at("id=\"activity\"") < at("id=\"achievements\""),
        "the achievements come after the activity: {html}"
    );
    // The endpoints section only exists when the settings name pools; this
    // fixture names none, so compare against it only when it is drawn.
    if let Some(endpoints) = html.find("id=\"endpoints\"") {
        assert!(
            at("id=\"achievements\"") < endpoints,
            "the achievements come before the endpoints: {html}"
        );
    }
    assert!(html.contains("<h2>Achievements</h2>"), "{html}");
    assert!(html.contains("Rework the footer"), "{html}");
    // No sign-in is set up here, so no landing origin: the card's number
    // stands alone.
    assert!(
        html.contains("<span class=\"ach-issue\">#31</span>"),
        "{html}"
    );
}

#[tokio::test]
async fn a_factorys_page_holds_the_panel_and_its_poll_returns_it() {
    let s = server().await;
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    read_one(&s.app);
    let html = s.get("/factory/acme-web", HOST).await.text();
    assert!(html.contains("id=\"achievements\""), "{html}");
    assert!(html.contains("Rework the footer"), "{html}");
    // A factory's page holds that factory alone, so it has no tabs of its own.
    assert!(!html.contains("name=\"achievements\""), "{html}");
    // No card names a factory: on its own page every card is that page's own,
    // so the chip the landing page adds would be wrong here.
    let grid = html
        .find("ach-grid")
        .unwrap_or_else(|| panic!("no card on the page: {html}"));
    assert!(
        !html[grid..].contains("ach-factory"),
        "a card named a factory on its own page: {html}"
    );
    // Its poll carries the block beside the token panel, so the script swaps
    // both from one answer.
    let a = s.get("/factory/acme-web/usage.json", HOST).await;
    assert_eq!(a.status, 200);
    let v: Value = serde_json::from_slice(&a.body).unwrap();
    assert!(
        v["achievements"]
            .as_str()
            .unwrap()
            .contains("Rework the footer"),
        "{v}"
    );
}

#[tokio::test]
async fn the_panel_holds_its_last_cards_while_a_read_is_broken() {
    let s = server().await;
    read_one(&s.app);
    let html = s.get("/", HOST).await.text();
    assert!(html.contains("Rework the footer"), "{html}");
    assert!(!html.contains("did not read"), "nothing has failed: {html}");
    // The next pass of GitHub fails. The card stays, and the panel says the
    // read failed and when, rather than drawing no card at all.
    s.app.board().closed_failed(
        FACTORY,
        "GitHub answered 502 to the closed issues query".to_owned(),
        seconds_now() - 600,
    );
    let html = s.get("/", HOST).await.text();
    assert!(html.contains("Rework the footer"), "kept its cards: {html}");
    assert!(
        html.contains("acme-web's closed issues did not read (10 min ago)"),
        "and said so: {html}"
    );
    // The card itself says its read is the last one that worked.
    assert!(html.contains("read failed 10 min ago"), "{html}");
}

#[tokio::test]
async fn an_answer_whose_tokens_half_read_is_refused_whole() {
    // A by_issue row whose `input` is not a number: the whole answer does not
    // read, so no factory is drawn as one that spent nothing, and the page
    // keeps the last answer that read.
    let s = server().await;
    read_one(&s.app);
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    let mut answer = usage();
    answer["by_issue"][FACTORY]["31"]["input"] = serde_json::json!("1200");
    assert!(s.app.feed_usage(answer, seconds_now()).is_err());
    let html = s.get("/", HOST).await.text();
    assert!(
        html.contains("<b>1,500</b> tokens"),
        "the last answer's: {html}"
    );
}

#[tokio::test]
async fn the_panel_says_so_before_any_read() {
    let s = server().await;
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("<h2>Achievements</h2>"), "{html}");
    assert!(
        html.contains("have not been read yet"),
        "no cards before the first read: {html}"
    );
    assert!(!html.contains("ach-card"), "{html}");
}

/// The head line of a drawn panel: the sentence naming what finished, or
/// `None` when the panel has none because nothing was read.
fn head_of(html: &str) -> Option<&str> {
    let start = html.find("<p class=\"ach-head\">")? + "<p class=\"ach-head\">".len();
    let rest = &html[start..];
    Some(&rest[..rest.find("</p>").expect("a closed head line")])
}

/// One factory's two reads, both of which worked: an issue closed a day ago
/// that its history shows the factory worked on an hour ago.
fn read_one(app: &App) {
    let now = seconds_now();
    app.board().closed_read(
        FACTORY,
        workshop_sync::Closed::read(
            crate::ports_fake::closed_items(&[closed_issue(31, "Rework the footer")]),
            now,
        ),
        now,
    );
    app.board().history_read(
        FACTORY,
        crate::achievements_panel::history_lines(
            // Work time: only an issue with a cycle of seconds above 0 is a
            // card.
            vec![json!({"kind": "work", "issue": 31, "outcome": "closed",
                        "started": iso_ago(5_400), "ended": iso_ago(3_600)})],
            false,
        ),
        now,
    );
}

/// An issue as the closed-issue read gives it: closed a day ago, which is in
/// the panel's window.
fn closed_issue(n: u64, title: &str) -> Value {
    json!({"__typename": "Issue", "number": n, "title": title, "state": "CLOSED",
           "stateReason": "COMPLETED", "closedAt": iso_ago(86_400), "body": "",
           "labels": {"nodes": []}, "subIssues": {"nodes": []},
           "closedByPullRequestsReferences": {"nodes": []}})
}

/// `secs` seconds before now, as the gate's history prints a moment.
fn iso_ago(secs: i64) -> String {
    let at = seconds_now() - secs.max(0);
    // The gate prints RFC 3339; the panel reads only that, so the fixture must
    // print it too rather than lean on the panel's tolerance. chrono is the
    // crate's own dependency and `workshop_sync::time` is its mirror, so the
    // calendar is not hand-rolled here.
    chrono::DateTime::from_timestamp(at, 0)
        .expect("a moment the panel reads")
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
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
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    s.app
        .feed_live(&live_line(&[("acme-web", 7)]), seconds_now())
        .unwrap();
    let app = Arc::clone(&s.app);
    let events = s
        .seconds("/live", 2, move |n| {
            if n == 1 {
                app.feed_live(&live_line(&[("acme-web", 9)]), seconds_now())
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
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    s.app
        .feed_live(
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
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    s.app
        .feed_live(&live_line(&[("acme-web", 7)]), seconds_now() - 31)
        .unwrap();
    let panel = s.app.usage_json()["panel"].as_str().unwrap().to_owned();
    assert!(!panel.contains("<polyline"), "{panel}");
    assert!(panel.contains("No line"), "{panel}");
}

#[tokio::test]
async fn the_panel_draws_the_line_once_seconds_have_come() {
    let s = server().await;
    s.app.feed_usage(usage(), seconds_now()).unwrap();
    s.app
        .feed_live(&live_line(&[("acme-web", 7)]), seconds_now())
        .unwrap();
    let html = s.get("/", "industry.example.org").await.text();
    assert!(html.contains("id=\"usage-second\""), "{html}");
    assert!(html.contains("<polyline"), "{html}");
    assert!(
        s.app
            .feed_live(&serde_json::json!({}), seconds_now())
            .is_err()
    );
}

#[test]
fn landing_has_a_sign_out_button_that_posts() {
    let html = landing_value(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    );
    assert!(
        html.contains("<form class=\"signout\" method=\"post\" action=\"/auth/signout\">"),
        "{html}"
    );
}

/// The landing page is drawn in the shell's view, as the prototype's
/// shell holds every view (#2098): its own top bar and its panels are
/// inside `#view`, and the page's script is not.
#[test]
fn the_landing_page_is_drawn_in_the_shells_view() {
    let html = landing_drawn(&status());
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {html}"))
    };
    let view = at("<div class=\"shell-view\" id=\"view\">");
    let end = view
        + html[view..]
            .find("</main>\n</div>")
            .expect("the view ends after the page's main");
    assert!(view < at("<header class=\"topbar\">"), "{html}");
    assert!(at("<main class=\"landing\">") < end, "{html}");
    assert!(!html[view..end].contains("<script"), "{html}");
}

#[test]
fn the_sign_in_page_has_no_inline_style_the_policy_would_block() {
    let html = pages::signin("/auth/signin?back=%2F", None);
    assert!(!html.contains("<style"), "{html}");
    assert!(!html.contains("style="), "{html}");
    assert!(html.contains("width=\"120\" height=\"120\""), "{html}");
}

#[test]
fn landing_says_who_is_signed_in_before_sign_out() {
    let opts = |login: Option<&str>| pages::Landing {
        obeya: None,
        login: login.map(str::to_owned),
        now: 1793280030,
        domain: None,
        reading: Default::default(),
        usage: String::new(),
        activity: String::new(),
        achievements: String::new(),
        shell: None,
    };
    let html = landing_value(
        Some(&status()),
        &known(),
        &[FACTORY.to_owned()],
        &opts(Some("octo-cat")),
    );
    assert!(
        html.contains("<span class=\"who\">octo-cat</span><form class=\"signout\""),
        "{html}"
    );
    // A login is GitHub's, and goes on the page as text.
    let html = landing_value(Some(&status()), &known(), &[], &opts(Some("<b>")));
    assert!(
        html.contains("<span class=\"who\">&lt;b&gt;</span>"),
        "{html}"
    );
    let html = landing_value(Some(&status()), &known(), &[], &opts(None));
    assert!(!html.contains("class=\"who\""), "{html}");
    assert!(!html.contains("{{who}}"), "{html}");
}

#[test]
fn the_chat_page_hands_its_script_who_is_signed_in() {
    let html = pages::chat(Some("octo-cat"), None);
    assert!(html.contains("data-login=\"octo-cat\""), "{html}");
    let html = pages::chat(Some("\"><script>"), None);
    assert!(
        html.contains("data-login=\"&quot;&gt;&lt;script&gt;\""),
        "{html}"
    );
    let html = pages::chat(None, None);
    assert!(html.contains("data-login=\"\""), "{html}");
    assert!(!html.contains("{{login}}"), "{html}");
}

/// The pages whose scripts say the adapter's name hand it to them on the
/// body: it is the label of the entry the release carries.
#[test]
fn the_shell_gives_the_scripts_the_label() {
    let body = format!("<body data-adapter=\"{}\">", port_site::entry::label());
    let host = pages::TicketHome::Host;
    for (page, html) in [
        ("chat", pages::chat(None, None)),
        ("ticket", pages::ticket(FACTORY, 7, None, None)),
        ("ticket_at", pages::ticket_at(host, FACTORY, 7, None, None)),
        ("milestones", pages::milestones(FACTORY, None, None)),
        ("releases", pages::releases(FACTORY, None, None)),
    ] {
        assert!(html.contains(&body), "{page}: {html}");
    }
}

/// The sign-in page's button names the adapter by the label of the entry
/// the release carries, as the person signs in with it.
#[test]
fn the_sign_in_page_names_the_entrys_label() {
    let html = pages::signin("/auth/signin?back=%2F", None);
    let button = format!("Sign in with {}</a>", port_site::entry::label());
    assert!(html.contains(&button), "{html}");
}

/// The texts that name the adapter take its label, and the rest a fixed
/// word: no line but a comment writes a provider's name in the files that
/// hold them.
#[test]
fn the_labelled_texts_name_no_provider() {
    let mut named = Vec::new();
    for (file, text) in [
        ("web.rs", include_str!("../../src/web.rs")),
        (
            "web/ticket_port.rs",
            include_str!("../../src/web/ticket_port.rs"),
        ),
        (
            "web/debug_output.rs",
            include_str!("../../src/web/debug_output.rs"),
        ),
        ("ticket_acts.rs", include_str!("../../src/ticket_acts.rs")),
        ("signin.html", include_str!("../../assets/signin.html")),
        (
            "milestones.html",
            include_str!("../../assets/milestones.html"),
        ),
        ("milestones.js", include_str!("../../assets/milestones.js")),
        (
            "industry-ticket.render.js",
            include_str!("../../assets/industry-ticket.render.js"),
        ),
        (
            "industry-chat-queue.model.js",
            include_str!("../../assets/industry-chat-queue.model.js"),
        ),
        (
            "industry-chat-talk.model.js",
            include_str!("../../assets/industry-chat-talk.model.js"),
        ),
    ] {
        for (n, line) in text.lines().enumerate() {
            if line.contains("GitHub") && !line.trim_start().starts_with("//") {
                named.push(format!("{file}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(named.is_empty(), "{}:\n{}", named.len(), named.join("\n"));
}

fn landing_of(s: &Value) -> String {
    landing_value(
        Some(s),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: Some("example.org".to_owned()),
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    )
}

/// A stuck factory shows as stuck with what each issue waits on, and not as
/// held, whatever its held clock kept. A blocker is the factory's text and
/// is escaped.
#[test]
fn the_landing_page_shows_a_stuck_factory_with_its_blockers() {
    let mut s = status();
    let api = &mut s["pools"][0]["factories"][1];
    api["stuck"] = json!(true);
    api["stuck_for"] = json!(1830);
    api["blockers"] = json!([
        "wait #1318: tehas:blocked holds it: #1211 is open",
        "skip #664: <b>a planning session</b> is open on it",
    ]);
    let html = landing_of(&s);
    for want in [
        "stuck 1830 s: room and issues in line, nothing started",
        "<li>wait #1318: tehas:blocked holds it: #1211 is open</li>",
        "<li>skip #664: &lt;b&gt;a planning session&lt;/b&gt; is open on it</li>",
    ] {
        assert!(html.contains(want), "{want:?} not in {html}");
    }
    assert!(!html.contains("held 600 s"), "stuck, not held: {html}");
    assert!(!html.contains("<b>a planning"), "{html}");
}

/// A stuck factory whose tehas does not say its blockers is still shown
/// stuck, and the page says where to look.
#[test]
fn a_stuck_factory_with_no_blockers_says_where_to_look() {
    let mut s = status();
    s["pools"][0]["factories"][1]["stuck"] = json!(true);
    s["pools"][0]["factories"][1]["stuck_for"] = json!(1830);
    let html = landing_of(&s);
    assert!(html.contains("stuck 1830 s"), "{html}");
    assert!(html.contains("tehas dispatch --dry-run"), "{html}");
}

/// A factory not reported stuck shows nothing stuck, as one written before
/// the field existed does.
#[test]
fn a_factory_not_stuck_shows_nothing_stuck() {
    let mut s = status();
    let html = landing_of(&s);
    assert!(!html.contains("stuck"), "{html}");
    s["pools"][0]["factories"][1]["stuck"] = json!(false);
    s["pools"][0]["factories"][1]["stuck_for"] = json!(90);
    let html = landing_of(&s);
    assert!(!html.contains("stuck"), "{html}");
    assert!(html.contains("held 600 s"), "{html}");
}

/// The landing page with `disk` as the loop wrote it under the status.
fn landing_with_disk(disk: serde_json::Value) -> String {
    let mut s = status();
    s["disk"] = disk;
    landing_value(
        Some(&s),
        &known(),
        &[FACTORY.to_owned()],
        &pages::Landing {
            obeya: None,
            login: None,
            now: 1793280030,
            domain: None,
            reading: Default::default(),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
            shell: None,
        },
    )
}

/// A hold as `industry status --json` writes it: every field, null where
/// the loop did not know it.
fn hold(holding: bool) -> serde_json::Value {
    serde_json::json!({
        "host": "tehas",
        "holding": holding,
        "why": "the pool's disk is 86% in use with 14.0 GiB free, over the hold line",
        "at": 1793280000,
        "stale": false,
        "fs": {"source": "/srv/pool", "mount": "/mnt/pool", "total": 107374182400u64, "free": 15032385536u64},
    })
}

#[test]
fn the_page_says_whether_a_disk_hold_is_in_force() {
    let html = landing_with_disk(hold(true));
    assert!(html.contains("id=\"disk\""), "{html}");
    assert!(
        html.contains("Hold in force: every factory has a limit of 0"),
        "{html}"
    );
    assert!(html.contains("Running cycles go on"), "{html}");
    assert!(html.contains("<b>tehas</b>"), "{html}");
    assert!(html.contains("14.0 GiB free of 100.0 GiB"), "{html}");
    // At the foot of the page; the banner at the top points to it.
    assert!(html.find("id=\"pool-") < html.find("id=\"disk\""), "{html}");

    let html = landing_with_disk(hold(false));
    assert!(html.contains("No hold"), "{html}");
    assert!(!html.contains("Hold in force"), "{html}");
}

/// A block that lacks a field, or has one of the wrong kind, is no status:
/// the page never defaults `holding`, `fs` or `host` to say all is well, and
/// keeps the last status that read.
#[test]
fn a_partial_disk_hold_is_no_status() {
    let reads = |d: Value| {
        let mut s = status();
        s["disk"] = d;
        serde_json::from_value::<wire::View>(s).is_ok()
    };
    assert!(reads(hold(true)));
    for key in ["holding", "why", "host", "stale", "fs"] {
        let mut d = hold(true);
        d.as_object_mut().unwrap().remove(key);
        assert!(!reads(d), "{key}");
    }
    for key in ["mount", "free", "total"] {
        let mut d = hold(false);
        d["fs"].as_object_mut().unwrap().remove(key);
        assert!(!reads(d), "fs.{key}");
    }
    let mut d = hold(false);
    d["holding"] = serde_json::json!("no");
    assert!(!reads(d), "a holding that is no bool");
    // A status from a loop that still carried the pause step reads.
    let mut d = hold(false);
    d["pause"] = serde_json::json!("on");
    assert!(reads(d), "the gone pause step is read past");
}

/// Null is a field the loop did not know, not a field missing: a disk the
/// guard could not read, and a host whose name was not read, are said.
#[test]
fn the_page_says_what_the_loop_did_not_know() {
    let mut d = hold(true);
    d["fs"] = serde_json::Value::Null;
    d["host"] = serde_json::Value::Null;
    d["stale"] = serde_json::json!(true);
    let html = landing_with_disk(d);
    assert!(html.contains("Hold in force"), "{html}");
    assert!(html.contains("a host whose name was not read"), "{html}");
    assert!(html.contains("The guard's finding is stale"), "{html}");
    assert!(!html.contains("free of"), "{html}");
}

/// The host's name, the mount and the reason are text from the host, and go
/// through `escape` wherever they are shown.
#[test]
fn the_disk_panel_escapes_the_host() {
    let mut d = hold(true);
    d["host"] = serde_json::json!("<img src=x onerror=alert(1)>");
    d["fs"]["mount"] = serde_json::json!("/mnt/<b>pool");
    d["why"] = serde_json::json!("full & <i>held</i>");
    let html = landing_with_disk(d);
    assert!(!html.contains("<img src=x"), "{html}");
    assert!(
        html.contains("&lt;img src=x onerror=alert(1)&gt;"),
        "{html}"
    );
    assert!(html.contains("/mnt/&lt;b&gt;pool"), "{html}");
    assert!(
        html.contains("full &amp; &lt;i&gt;held&lt;/i&gt;"),
        "{html}"
    );
}

/// A status from a loop older than the hold says nothing of the disk, and
/// the page shows no panel rather than a guess.
#[test]
fn no_disk_in_the_status_is_no_panel() {
    let html = landing_with_disk(serde_json::Value::Null);
    assert!(!html.contains("id=\"disk\""), "{html}");
}

/// The Disk panel's head says whether the guard holds.
#[test]
fn the_disk_panel_head_says_the_hold() {
    let html = landing_with_disk(hold(true));
    assert!(html.contains("<span>holding</span>"), "{html}");
    let html = landing_with_disk(hold(false));
    assert!(html.contains("<span>no hold</span>"), "{html}");
}

/// The disk guard's banner at the top of the landing page, or None when
/// there is none: the section with the guard's heading, before the pools.
fn disk_banner(disk: serde_json::Value) -> Option<String> {
    let html = landing_with_disk(disk);
    let at = html.find("<h2>The disk guard is on</h2>")?;
    let start = html[..at].rfind("<section").unwrap();
    let end = at + html[at..].find("</section>").unwrap();
    assert!(start < html.find("id=\"pool-").unwrap(), "{html}");
    assert!(html[start..at].contains("role=\"alert\""), "{html}");
    Some(html[start..end].to_owned())
}

#[test]
fn a_hold_is_a_banner_that_links_to_the_disk_panel() {
    let b = disk_banner(hold(true)).expect("a banner");
    assert!(b.contains("href=\"#disk\""), "{b}");
    assert!(
        b.contains("Hold</b>: every factory has a limit of 0"),
        "{b}"
    );
}

/// The gone pause step makes no banner, whatever an older loop wrote.
#[test]
fn every_disk_step_off_is_no_banner() {
    assert_eq!(disk_banner(hold(false)), None);
    for step in ["on", "unknown", "off"] {
        let mut d = hold(false);
        d["pause"] = serde_json::json!(step);
        assert_eq!(disk_banner(d), None, "{step}");
    }
    assert_eq!(disk_banner(serde_json::Value::Null), None);
}

#[test]
fn no_rule_waits_on_a_mode_nothing_sets() {
    // tehas's theme keys its dark set on `data-mode`, set by a mode button on
    // its business page. No page here has that button, so a rule on the mode
    // would never apply: it comes back only with the code that sets it.
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut sets = false;
    let mut rules = Vec::new();
    for entry in std::fs::read_dir(&assets).unwrap() {
        let path = entry.unwrap().path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        match ext {
            "css" if text.contains("[data-mode") => rules.push(path),
            "js" | "html" if text.contains("data-mode") || text.contains("dataset.mode") => {
                sets = true;
            }
            _ => {}
        }
    }
    assert!(
        sets || rules.is_empty(),
        "rules on data-mode nothing sets: {rules:?}"
    );
}

/// Every page is a template, and what it is given goes on the page as text,
/// escaped as a panel built in code escapes it. Nothing of the template's
/// own syntax is left for a browser to see.
#[test]
fn every_page_writes_what_it_is_given_as_text() {
    let bad = "\"><b>'&";
    let text = "&quot;&gt;&lt;b&gt;&#39;&amp;";
    let opts = pages::Landing {
        obeya: None,
        login: Some(bad.to_owned()),
        now: 1793280030,
        domain: Some(bad.to_owned()),
        reading: Default::default(),
        usage: String::new(),
        activity: String::new(),
        achievements: String::new(),
        shell: None,
    };
    let pages = [
        pages::chat(Some(bad), None),
        pages::signin(bad, None),
        pages::ticket(bad, 7, Some(bad), None),
        pages::ticket_at(pages::TicketHome::Host, bad, 7, Some(bad), None),
        pages::factory(bad, "", "", true, None),
        pages::milestones(bad, Some(bad), None),
        landing_value(Some(&status()), &known(), &[FACTORY.to_owned()], &opts),
    ];
    for html in pages {
        assert!(html.contains(text), "{html}");
        assert!(!html.contains(bad), "{html}");
        assert!(!html.contains("{{") && !html.contains("{%"), "{html}");
        assert!(
            html.contains(&format!("tehas industry v{}", pages::VERSION)),
            "{html}"
        );
    }
}

/// The ticket page has its top bar and its foot, and no frame form.
#[test]
fn the_ticket_page_has_its_top_bar_and_its_foot() {
    let html = pages::ticket(FACTORY, 7, None, None);
    assert!(html.contains("class=\"topbar\""), "{html}");
    assert!(html.contains("<footer class=\"foot slim\">"), "{html}");
    assert!(!html.contains("data-frame"), "{html}");
    assert!(!html.contains("class=\"who\""), "{html}");
}
