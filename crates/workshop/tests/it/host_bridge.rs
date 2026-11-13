//! The host bridge's answer (spec `docs/specs/2026-11-08-host-bridge.md`,
//! "The bridge's answer"), checked against tehas's contract: the samples in
//! `vendor/tehas/api/` (taken by `cargo xtask tehas pull`) and every rule of the contract's
//! table, with serde alone.

use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::Value;
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::auth::{Auth, Oauth};
use workshop::github::Gh;
use workshop::pacer::Input;
use workshop::store::Store;
use workshop::web::{
    App, RELEASES_ITEM, RELEASES_LABEL, Sink, TICKET_LINK, WIZARD_ITEM, WIZARD_LABEL, bridge_answer,
};

const FULL: &str = include_str!("../../../../vendor/tehas/api/host-bridge.full.json");
const BARE: &str = include_str!("../../../../vendor/tehas/api/host-bridge.bare.json");

/// The answer as tehas reads it. Unknown fields are ignored, as the
/// contract says, so none is refused here either.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bridge {
    bridge: u64,
    host: String,
    time: String,
    ticket_link: Option<String>,
    notices: Option<Vec<Notice>>,
    ticket_notes: Option<Vec<TicketNote>>,
    menu: Option<Vec<MenuItem>>,
}

#[derive(Debug, Deserialize)]
struct MenuItem {
    id: String,
    label: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct Notice {
    id: String,
    level: String,
    text: String,
    link: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TicketNote {
    issue: u64,
    text: String,
    link: Option<String>,
}

fn one_line(s: &str) -> bool {
    !s.chars().any(|c| c == '\n' || c == '\r')
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The contract's rule for a link: a path under `/host/`, or an `https://`
/// address, at most 512 characters.
fn link_ok(l: &str) -> bool {
    (l.starts_with("/host/") || l.starts_with("https://")) && chars(l) <= 512
}

/// Every rule of the contract's table that `b` breaks, by its field; none
/// when it passes them all. `now` is the reader's clock, for `time`.
fn breaches(b: &Bridge, now: i64) -> Vec<&'static str> {
    let mut out = Vec::new();
    if b.bridge != 1 {
        out.push("bridge");
    }
    if !one_line(&b.host) || chars(&b.host) > 40 {
        out.push("host");
    }
    match chrono::DateTime::parse_from_rfc3339(&b.time) {
        Ok(t) if now - t.timestamp() <= 300 => {}
        _ => out.push("time"),
    }
    if let Some(l) = &b.ticket_link
        && !(l.starts_with("/host/") && chars(l) <= 200 && l.matches("{n}").count() == 1)
    {
        out.push("ticketLink");
    }
    if let Some(ns) = &b.notices {
        if ns.len() > 5 {
            out.push("notices");
        }
        let mut ids = std::collections::BTreeSet::new();
        for n in ns {
            let id_ok = (1..=32).contains(&n.id.len())
                && n.id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
            if !id_ok || !ids.insert(n.id.as_str()) {
                out.push("notices.id");
            }
            if !["info", "warn", "alert"].contains(&n.level.as_str()) {
                out.push("notices.level");
            }
            if !(1..=200).contains(&chars(&n.text)) || !one_line(&n.text) {
                out.push("notices.text");
            }
            if n.link.as_deref().is_some_and(|l| !link_ok(l)) {
                out.push("notices.link");
            }
        }
    }
    if let Some(ns) = &b.ticket_notes {
        if ns.len() > 200 {
            out.push("ticketNotes");
        }
        for n in ns {
            if !(1..=999_999_999).contains(&n.issue) {
                out.push("ticketNotes.issue");
            }
            if !(1..=60).contains(&chars(&n.text)) || !one_line(&n.text) {
                out.push("ticketNotes.text");
            }
            if n.link.as_deref().is_some_and(|l| !link_ok(l)) {
                out.push("ticketNotes.link");
            }
        }
    }
    if let Some(ms) = &b.menu {
        if ms.len() > 4 {
            out.push("menu");
        }
        let mut ids = std::collections::BTreeSet::new();
        for m in ms {
            let id_ok = (1..=32).contains(&m.id.len())
                && m.id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
            if !id_ok || !ids.insert(m.id.as_str()) {
                out.push("menu.id");
            }
            if !(1..=24).contains(&chars(&m.label)) || !one_line(&m.label) {
                out.push("menu.label");
            }
            let url_ok = (m.url.starts_with("http://") || m.url.starts_with("https://"))
                && chars(&m.url) <= 512
                && !m.url.chars().any(char::is_whitespace)
                && !m.url.split('/').nth(2).is_some_and(|a| a.contains('@'));
            if !url_ok {
                out.push("menu.url");
            }
        }
    }
    out
}

fn seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

/// The samples' own clock: the time they were written at.
fn sample_now(b: &Bridge) -> i64 {
    chrono::DateTime::parse_from_rfc3339(&b.time)
        .unwrap()
        .timestamp()
}

#[test]
fn the_samples_pass_every_rule() {
    for text in [FULL, BARE] {
        let b: Bridge = serde_json::from_str(text).unwrap();
        assert_eq!(breaches(&b, sample_now(&b)), Vec::<&str>::new(), "{text}");
    }
    let full: Bridge = serde_json::from_str(FULL).unwrap();
    assert!(
        full.ticket_link.is_some()
            && full.notices.is_some()
            && full.ticket_notes.is_some()
            && full.menu.is_some()
    );
    let bare: Bridge = serde_json::from_str(BARE).unwrap();
    assert!(
        bare.ticket_link.is_none()
            && bare.notices.is_none()
            && bare.ticket_notes.is_none()
            && bare.menu.is_none()
    );
}

#[test]
fn the_check_finds_each_rule_broken() {
    // A check that passes everything would pass the answer too.
    let at = sample_now(&serde_json::from_str(BARE).unwrap());
    let broken = |field: &str, v: Value| {
        let mut full: Value = serde_json::from_str(FULL).unwrap();
        let mut at_path = &mut full;
        let parts: Vec<&str> = field.split('.').collect();
        for (i, p) in parts.iter().enumerate() {
            if i + 1 == parts.len() {
                at_path[*p] = v.clone();
            } else {
                at_path = &mut at_path[*p][0];
            }
        }
        let b: Bridge = serde_json::from_value(full).unwrap();
        breaches(&b, at)
    };
    let cases = [
        ("bridge", serde_json::json!(2), "bridge"),
        ("host", serde_json::json!("x".repeat(41)), "host"),
        ("time", serde_json::json!("yesterday"), "time"),
        ("time", serde_json::json!("2026-11-08T11:54:00Z"), "time"),
        ("ticketLink", serde_json::json!("/ticket/{n}"), "ticketLink"),
        (
            "ticketLink",
            serde_json::json!("/host/ticket/42"),
            "ticketLink",
        ),
        ("notices.id", serde_json::json!("N_1"), "notices.id"),
        ("notices.level", serde_json::json!("loud"), "notices.level"),
        ("notices.text", serde_json::json!("a\nb"), "notices.text"),
        (
            "notices.link",
            serde_json::json!("http://x"),
            "notices.link",
        ),
        (
            "ticketNotes.issue",
            serde_json::json!(0),
            "ticketNotes.issue",
        ),
        (
            "ticketNotes.text",
            serde_json::json!("x".repeat(61)),
            "ticketNotes.text",
        ),
        (
            "ticketNotes.link",
            serde_json::json!("/other"),
            "ticketNotes.link",
        ),
        ("menu.id", serde_json::json!("Big"), "menu.id"),
        (
            "menu.label",
            serde_json::json!("x".repeat(25)),
            "menu.label",
        ),
        ("menu.url", serde_json::json!("/host/page"), "menu.url"),
        (
            "menu.url",
            serde_json::json!("https://u:p@x.example/"),
            "menu.url",
        ),
    ];
    for (field, v, rule) in cases {
        assert_eq!(broken(field, v.clone()), vec![rule], "{field} = {v}");
    }
}

#[test]
fn the_answer_has_the_samples_fields_and_passes_every_rule() {
    let now = seconds();
    let full: Value = serde_json::from_str(FULL).unwrap();
    let page = "http://wizard.example/f/acme-web";
    let releases = "http://industry.example/factory/acme-web/releases";
    for (tickets, wizard, rel) in [
        (true, Some(page), Some(releases)),
        (true, None, None),
        (false, Some(page), None),
        (false, None, Some(releases)),
    ] {
        let v = bridge_answer(tickets, false, wizard, rel, None, now);
        // Every field is one the contract names, as the full sample has it.
        for k in v.as_object().unwrap().keys() {
            assert!(full.get(k).is_some(), "{k} is not the contract's");
        }
        let b: Bridge = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(breaches(&b, now), Vec::<&str>::new(), "{v}");
        assert_eq!(b.host, "industry");
        assert_eq!(b.ticket_link.is_some(), tickets, "{v}");
        assert!(b.notices.is_none() && b.ticket_notes.is_none(), "{v}");
        let want: Vec<(&str, &str, &str)> = [
            (WIZARD_ITEM, WIZARD_LABEL, wizard),
            (RELEASES_ITEM, RELEASES_LABEL, rel),
        ]
        .into_iter()
        .filter_map(|(id, label, url)| Some((id, label, url?)))
        .collect();
        let got: Vec<(&str, &str, &str)> = b
            .menu
            .iter()
            .flatten()
            .map(|m| (m.id.as_str(), m.label.as_str(), m.url.as_str()))
            .collect();
        assert_eq!(got, want, "{v}");
        assert_eq!(b.menu.is_none(), want.is_empty(), "no empty menu: {v}");
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(&b.time)
                .unwrap()
                .timestamp(),
            now
        );
    }
    assert_eq!(TICKET_LINK, "/host/ticket/{n}");
    let with: Bridge =
        serde_json::from_value(bridge_answer(true, false, None, None, None, now)).unwrap();
    assert_eq!(with.ticket_link.as_deref(), Some(TICKET_LINK));
}

// --- served on a factory site ------------------------------------------------

const FACTORY: &str = "acme-web";

struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

/// The workshop with one factory of [workshop] and its sign-in, but no
/// ticket pages: those are in `ticket_page.rs`.
async fn server() -> (TestDir, SocketAddr) {
    server_with(None).await
}

/// The same, with the ticket wizard on for the factories `wizard` names.
async fn server_with(wizard: Option<&[&str]>) -> (TestDir, SocketAddr) {
    server_full(wizard, true, None).await
}

/// The same, with the sign-in only when `signin`, and the gate's `usage`.
async fn server_full(
    wizard: Option<&[&str]>,
    signin: bool,
    usage: Option<Value>,
) -> (TestDir, SocketAddr) {
    let d = TestDir::new("workshop-bridge");
    let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_owned(), sink)]);
    if let Some(u) = usage {
        app.set_usage(serde_json::from_value(u).unwrap(), seconds())
            .unwrap();
    }
    if signin {
        app.sign_in_with(Arc::new(
            Auth::new(
                Oauth {
                    client_id: "client".into(),
                    client_secret: "secret".into(),
                    web: "https://github.com".into(),
                    origin: "http://industry.example.org".into(),
                },
                Arc::new(Gh::new(github_app::App {
                    id: 1,
                    pem: String::new(),
                })),
            )
            .with_factories([FACTORY.to_owned()])
            .with_host_label(Some("-host".to_owned())),
        ));
    }
    if let Some(on) = wizard {
        app.wizard_with(
            workshop::auth::WizardAccess::new("http://wizard.example".into(), "k".into())
                .with_factories(on.iter().map(|f| (*f).to_owned())),
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    (d, addr)
}

async fn get(addr: SocketAddr, host: &str, path: &str) -> (u16, hyper::HeaderMap, String) {
    let stream = TcpStream::connect(addr).await.unwrap();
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
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn a_factory_site_answers_the_bridge_without_a_session() {
    let (_d, addr) = server().await;
    let host = format!("{FACTORY}.example.org");
    let (status, headers, body) = get(addr, &host, "/host/bridge.json").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["content-type"], "application/json");
    let b: Bridge = serde_json::from_str(&body).unwrap();
    assert_eq!(breaches(&b, seconds()), Vec::<&str>::new(), "{body}");
    // No ticket pages are kept for it here, so it names none.
    assert_eq!(b.ticket_link, None, "{body}");
    // With a port, as a test or a forwarded name has it.
    let (status, _, _) = get(addr, &format!("{host}:8490"), "/host/bridge.json").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_factory_site_serves_only_host_paths() {
    let (_d, addr) = server().await;
    let host = format!("{FACTORY}.example.org");
    for path in [
        "/",
        "/health",
        workshop::assets::THEME_BEESKNEES26_CSS,
        "/api/factories",
        "/auth/signin",
        "/auth/take?code=x",
        "/auth/pass?state=x",
        "/factory/acme-web",
        "/usage.json",
        "/acme-web/ticket/1",
        "/wizard/who",
        "/host",
    ] {
        let (status, _, body) = get(addr, &host, path).await;
        assert_eq!(status, 404, "{path}: {body}");
    }
}

#[tokio::test]
async fn the_bridge_is_on_factory_sites_alone() {
    let (_d, addr) = server().await;
    for host in [
        "chat.example.org",
        "industry.example.org",
        "acme-api.example.org",
        "example.org",
    ] {
        let (status, _, body) = get(addr, host, "/host/bridge.json").await;
        assert_ne!(status, 200, "{host}: {body}");
        assert!(!body.contains("ticketLink"), "{host}: {body}");
    }
}

#[tokio::test]
async fn the_bridge_names_the_wizard_in_the_menu_where_it_is_on() {
    let host = format!("{FACTORY}.example.org");
    let (_d, addr) = server_with(Some(&[FACTORY])).await;
    let (status, _, body) = get(addr, &host, "/host/bridge.json").await;
    assert_eq!(status, 200, "{body}");
    let b: Bridge = serde_json::from_str(&body).unwrap();
    assert_eq!(breaches(&b, seconds()), Vec::<&str>::new(), "{body}");
    let menu = b.menu.expect("a menu");
    assert_eq!(menu.len(), 1);
    assert_eq!(
        (
            menu[0].id.as_str(),
            menu[0].label.as_str(),
            menu[0].url.as_str()
        ),
        ("ticket", "New ticket", "http://wizard.example/f/acme-web")
    );
    // The wizard on for other factories only, or not run: no menu.
    for on in [Some(&["other"][..]), None] {
        let (_d, addr) = server_with(on).await;
        let (_, _, body) = get(addr, &host, "/host/bridge.json").await;
        let b: Bridge = serde_json::from_str(&body).unwrap();
        assert!(b.menu.is_none(), "{on:?}: {body}");
    }
}

// --- token use (tehas-app/tehas#1797) ---------------------------------------

/// A gate's answer with rows of this factory and another on today's UTC date.
fn usage_today() -> Value {
    let now = chrono::DateTime::from_timestamp(seconds(), 0).unwrap();
    let today = now.format("%Y-%m-%d").to_string();
    let row = |factory: &str, model: &str, unknown: u64, input: u64| {
        serde_json::json!({"at": today, "factory": factory, "pool": "main",
            "model": model, "requests": 5, "unknown": unknown, "input": input,
            "output": 50, "cached": 100})
    };
    serde_json::json!({
        "at": now.to_rfc3339(), "behind_bytes": 0, "in_flight": [],
        "last_5m": [], "hours": [], "unreadable": 0, "first_error": null,
        "days": [row(FACTORY, "small", 1, 400), row("acme-api", "secret", 0, 9000)]
    })
}

#[tokio::test]
async fn the_bridge_carries_the_factorys_tokens_where_its_token_page_is_open() {
    let host = format!("{FACTORY}.example.org");
    let (_d, addr) = server_full(None, false, Some(usage_today())).await;
    let (status, _, body) = get(addr, &host, "/host/bridge.json").await;
    assert_eq!(status, 200, "{body}");
    let b: Bridge = serde_json::from_str(&body).unwrap();
    assert_eq!(breaches(&b, seconds()), Vec::<&str>::new(), "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let t = &v["tokens"];
    assert_eq!(t["days"].as_array().unwrap().len(), 1, "{body}");
    assert_eq!(t["days"][0]["input"], 400, "{body}");
    assert_eq!(t["models"][0]["model"], "small", "{body}");
    assert_eq!(t["unknown"], 1, "{body}");
    // Another factory's rows never show on this one's site.
    assert!(!body.contains("secret") && !body.contains("9000"), "{body}");
}

#[tokio::test]
async fn the_bridge_leaves_tokens_out_without_a_session_or_a_read() {
    let host = format!("{FACTORY}.example.org");
    // A sign-in is set up and the visitor has no session: the token page
    // would ask them to sign in, so the bridge says nothing of tokens.
    let (_d, addr) = server_full(None, true, Some(usage_today())).await;
    let (_, _, body) = get(addr, &host, "/host/bridge.json").await;
    assert!(!body.contains("tokens"), "{body}");
    // No usage read yet: no field, never zeros.
    let (_d, addr) = server_full(None, false, None).await;
    let (status, _, body) = get(addr, &host, "/host/bridge.json").await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains("tokens"), "{body}");
}
