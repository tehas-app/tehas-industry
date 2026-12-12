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
use workshop::web::{
    App, RELEASES_ITEM, RELEASES_LABEL, TICKET_LINK, WIZARD_ITEM, WIZARD_LABEL, bridge_answer,
};
use workshop_auth::{Auth, Sites};
use workshop_sessions::Sink;
use workshop_sync::Store;

use crate::support::{FACTORY, Quiet, seconds};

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
    ticket_notes: Option<Vec<TicketNote>>,
    menu: Option<Vec<MenuItem>>,
}

#[derive(Debug, Deserialize)]
struct MenuItem {
    id: String,
    label: String,
    url: String,
    open: Option<String>,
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
            if m.open
                .as_deref()
                .is_some_and(|o| o != "dock" && o != "page")
            {
                out.push("menu.open");
            }
        }
    }
    out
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
    assert!(full.ticket_link.is_some() && full.ticket_notes.is_some() && full.menu.is_some());
    let bare: Bridge = serde_json::from_str(BARE).unwrap();
    assert!(bare.ticket_link.is_none() && bare.ticket_notes.is_none() && bare.menu.is_none());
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
        let v = bridge_answer(tickets, wizard, rel, now);
        // Every field is one the contract names, as the full sample has it.
        for k in v.as_object().unwrap().keys() {
            assert!(full.get(k).is_some(), "{k} is not the contract's");
        }
        let b: Bridge = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(breaches(&b, now), Vec::<&str>::new(), "{v}");
        assert_eq!(b.host, "industry");
        assert_eq!(b.ticket_link.is_some(), tickets, "{v}");
        assert!(b.ticket_notes.is_none(), "{v}");
        assert!(v.get("notices").is_none(), "{v}");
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
    let with: Bridge = serde_json::from_value(bridge_answer(true, None, None, now)).unwrap();
    assert_eq!(with.ticket_link.as_deref(), Some(TICKET_LINK));
}

// --- served on a factory site ------------------------------------------------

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
            Auth::new(Sites {
                origin: "http://industry.example.org".into(),
            })
            .with_factories([FACTORY.to_owned()])
            .with_host_sites(true),
        ));
    }
    if let Some(on) = wizard {
        app.wizard_with(
            workshop_auth::WizardAccess::new("http://wizard.example".into(), "k".into())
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
        workshop::THEME_BEESKNEES26_CSS,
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

// --- no token use (#829) ----------------------------------------------------

/// A gate's answer with rows of this factory on today's UTC date.
fn usage_today() -> Value {
    let now = chrono::DateTime::from_timestamp(seconds(), 0).unwrap();
    let today = now.format("%Y-%m-%d").to_string();
    serde_json::json!({
        "at": now.to_rfc3339(), "behind_bytes": 0, "in_flight": [],
        "last_5m": [], "hours": [], "unreadable": 0, "first_error": null,
        "days": [{"at": today, "factory": FACTORY, "pool": "main",
            "model": "small", "requests": 5, "unknown": 1, "input": 400,
            "output": 50, "cached": 100}]
    })
}

/// Token spend is shown in the workshop only: the bridge never carries
/// `tokens`, even with a usage read and no sign-in, for any factory version.
#[tokio::test]
async fn the_bridge_carries_no_tokens() {
    let host = format!("{FACTORY}.example.org");
    for signin in [false, true] {
        let (_d, addr) = server_full(None, signin, Some(usage_today())).await;
        let (status, _, body) = get(addr, &host, "/host/bridge.json").await;
        assert_eq!(status, 200, "{body}");
        let b: Bridge = serde_json::from_str(&body).unwrap();
        assert_eq!(breaches(&b, seconds()), Vec::<&str>::new(), "{body}");
        assert!(!body.contains("tokens"), "{signin}: {body}");
    }
}

// --- Obeya's fragment ---------------------------------------------------------

const OBEYA_KEY: &str = "obeya-test-key";

/// Obeya's fragment for `factory` as tehas-obeya's `bridge::fragment` makes
/// it, at `time`.
fn obeya_fragment(origin: &str, factory: &str, time: &str) -> Value {
    serde_json::json!({
        "fragment": 1,
        "factory": factory,
        "time": time,
        "menu": [{"id": "obeya", "label": "Obeya", "url": format!("{origin}/f/{factory}/"), "open": "page"}],
        "ticketNotes": [
            {"issue": 418, "text": "A question waits for an answer"},
            {"issue": 431, "text": "Stopped, waiting for a person"}
        ]
    })
}

fn rfc3339(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[test]
fn the_merged_answer_has_the_samples_fields_and_passes_every_rule() {
    let now = seconds();
    let full: Value = serde_json::from_str(FULL).unwrap();
    let origin = "http://obeya.example.org";
    let kept = workshop::fragment::Kept {
        at: now,
        fragment: obeya_fragment(origin, FACTORY, &rfc3339(now)),
    };
    for (tickets, wizard, rel) in [
        (
            true,
            Some("http://wizard.example/f/acme-web"),
            Some("http://industry.example/x"),
        ),
        (false, None, None),
    ] {
        let v = workshop::fragment::merge(
            bridge_answer(tickets, wizard, rel, now),
            Some(&kept),
            origin,
            FACTORY,
            now,
        );
        for k in v.as_object().unwrap().keys() {
            assert!(full.get(k).is_some(), "{k} is not the contract's");
        }
        let sample = full["menu"].as_array().unwrap();
        for m in v["menu"].as_array().unwrap() {
            for k in m.as_object().unwrap().keys() {
                assert!(
                    sample.iter().any(|s| s.get(k).is_some()),
                    "menu.{k} is not the contract's"
                );
            }
        }
        let b: Bridge = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(breaches(&b, now), Vec::<&str>::new(), "{v}");
        assert_eq!(b.menu.unwrap().last().unwrap().id, "obeya");
        let links: Vec<String> = b
            .ticket_notes
            .unwrap()
            .into_iter()
            .map(|n| n.link.unwrap())
            .collect();
        assert_eq!(links, ["/host/obeya/ticket/418", "/host/obeya/ticket/431"]);
    }
}

/// What the fake Obeya answers, changed as a test goes on.
#[derive(Clone)]
struct Says {
    status: u16,
    body: Option<String>,
    delay: std::time::Duration,
}

/// Where Obeya is served for people: the name the workshop's asks of it
/// carry in `Host`, though they go to its door on the bridge.
const OBEYA_ORIGIN: &str = "https://obeya.example.org";

/// A fake Obeya at the returned door, answering `/bridge/<f>.json` with
/// what `says` holds, its fragment made fresh when `body` is None. Counts
/// the asks that came with the key and Obeya's name, and those that did
/// not, which it refuses.
async fn fake_obeya() -> (
    SocketAddr,
    Arc<std::sync::Mutex<Says>>,
    Arc<std::sync::Mutex<(u32, u32)>>,
) {
    let says = Arc::new(std::sync::Mutex::new(Says {
        status: 200,
        body: None,
        delay: std::time::Duration::ZERO,
    }));
    let asks = Arc::new(std::sync::Mutex::new((0, 0)));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let door = listener.local_addr().unwrap();
    let (s, a) = (Arc::clone(&says), Arc::clone(&asks));
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let (s, a) = (Arc::clone(&s), Arc::clone(&a));
            tokio::spawn(async move {
                let service =
                    hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                        let (s, a) = (Arc::clone(&s), Arc::clone(&a));
                        async move {
                            let keyed = req
                                .headers()
                                .get("x-industry-annex-key")
                                .is_some_and(|k| k == OBEYA_KEY)
                                && req
                                    .headers()
                                    .get("host")
                                    .is_some_and(|h| h == "obeya.example.org");
                            {
                                let mut a = a.lock().unwrap();
                                if keyed { a.0 += 1 } else { a.1 += 1 }
                            }
                            let says = s.lock().unwrap().clone();
                            tokio::time::sleep(says.delay).await;
                            let factory = req
                                .uri()
                                .path()
                                .strip_prefix("/bridge/")
                                .and_then(|p| p.strip_suffix(".json"))
                                .unwrap_or_default()
                                .to_owned();
                            let body = says.body.unwrap_or_else(|| {
                                obeya_fragment(OBEYA_ORIGIN, &factory, &rfc3339(seconds()))
                                    .to_string()
                            });
                            let status = if keyed { says.status } else { 401 };
                            Ok::<_, std::convert::Infallible>(
                                hyper::Response::builder()
                                    .status(status)
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            )
                        }
                    });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (door, says, asks)
}

/// The workshop of [`server`], with Obeya served at `origin`, asked at
/// `door` when there is one, and on for `on`.
async fn server_obeya_at(
    origin: &str,
    door: Option<SocketAddr>,
    key: &str,
    on: &[&str],
) -> (TestDir, SocketAddr, Arc<App>) {
    let d = TestDir::new("workshop-bridge-obeya");
    let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_owned(), sink)]);
    let mut access = workshop_sync::obeya::ObeyaAccess::new(origin.to_owned(), key.to_owned())
        .with_factories(on.iter().map(|f| (*f).to_owned()));
    if let Some(door) = door {
        access = access.with_door(door);
    }
    app.obeya_with(access);
    app.annex_keys_with(
        workshop_sync::obeya::AnnexKeys::new()
            .with_key("obeya".into(), key.to_owned())
            .with_grants("obeya".into(), crate::support::person_grants()),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    (d, addr, app)
}

/// The workshop with Obeya at [`OBEYA_ORIGIN`], asked at `door`.
async fn server_obeya(door: SocketAddr, key: &str, on: &[&str]) -> (TestDir, SocketAddr, Arc<App>) {
    server_obeya_at(OBEYA_ORIGIN, Some(door), key, on).await
}

async fn bridge_of(addr: SocketAddr) -> Value {
    let (status, _, body) = get(addr, &format!("{FACTORY}.example.org"), "/host/bridge.json").await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let b: Bridge = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(breaches(&b, seconds()), Vec::<&str>::new(), "{body}");
    v
}

fn menu_ids(v: &Value) -> Vec<String> {
    v["menu"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn obeyas_fragment_reaches_the_bridge_and_its_last_good_one_is_kept() {
    let (door, says, asks) = fake_obeya().await;
    let origin = OBEYA_ORIGIN;
    let (_d, addr, app) = server_obeya(door, OBEYA_KEY, &[FACTORY]).await;
    // Not read yet: industry's answer alone.
    let v = bridge_of(addr).await;
    assert!(
        v.get("menu").is_none() && v.get("ticketNotes").is_none(),
        "{v}"
    );
    app.read_fragments().await;
    assert_eq!(
        *asks.lock().unwrap(),
        (1, 0),
        "asked at its door, with the key and its name"
    );
    let v = bridge_of(addr).await;
    assert_eq!(
        v["menu"],
        serde_json::json!([{"id": "obeya", "label": "Obeya", "url": format!("{origin}/f/{FACTORY}/"), "open": "page"}])
    );
    assert_eq!(v["ticketNotes"][0]["link"], "/host/obeya/ticket/418");
    let good = v;
    // Malformed, another factory's, an error or a refusal of the key: the
    // last good one stays until it is old.
    for (status, body) in [
        (200, Some("not json".to_owned())),
        (
            200,
            Some(obeya_fragment(origin, "acme-api", &rfc3339(seconds())).to_string()),
        ),
        (
            200,
            Some(obeya_fragment(origin, FACTORY, "2020-01-01T00:00:00Z").to_string()),
        ),
        (500, None),
    ] {
        *says.lock().unwrap() = Says {
            status,
            body,
            delay: std::time::Duration::ZERO,
        };
        app.read_fragments().await;
        let v = bridge_of(addr).await;
        assert_eq!(
            (&v["menu"], &v["ticketNotes"]),
            (&good["menu"], &good["ticketNotes"])
        );
    }
    // Obeya no longer serves the factory: nothing of it.
    *says.lock().unwrap() = Says {
        status: 404,
        body: Some("{}".into()),
        delay: std::time::Duration::ZERO,
    };
    app.read_fragments().await;
    let v = bridge_of(addr).await;
    assert!(
        v.get("menu").is_none() && v.get("ticketNotes").is_none(),
        "{v}"
    );
}

#[tokio::test]
async fn a_slow_dead_or_unkeyed_obeya_leaves_industrys_answer_as_it_is() {
    // Slow.
    let (door, says, _) = fake_obeya().await;
    says.lock().unwrap().delay = std::time::Duration::from_secs(5);
    let (_d, addr, app) = server_obeya(door, OBEYA_KEY, &[FACTORY]).await;
    let started = std::time::Instant::now();
    app.read_fragments().await;
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    // Dead: nothing listens there.
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = gone.local_addr().unwrap();
    drop(gone);
    let (_d, addr, app) = server_obeya(dead, OBEYA_KEY, &[FACTORY]).await;
    app.read_fragments().await;
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    // The wrong key: refused, so nothing.
    let (door, _, asks) = fake_obeya().await;
    let (_d, addr, app) = server_obeya(door, "another-key", &[FACTORY]).await;
    app.read_fragments().await;
    assert_eq!(*asks.lock().unwrap(), (0, 1));
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    // Another name than Obeya's: refused, so nothing.
    let (door, _, asks) = fake_obeya().await;
    let (_d, addr, app) = server_obeya_at(
        "https://elsewhere.example.org",
        Some(door),
        OBEYA_KEY,
        &[FACTORY],
    )
    .await;
    app.read_fragments().await;
    assert_eq!(*asks.lock().unwrap(), (0, 1));
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    // Told no door: Obeya is not asked at all, not even at its public name.
    let (door, _, asks) = fake_obeya().await;
    let (_d, addr, app) =
        server_obeya_at(&format!("http://{door}"), None, OBEYA_KEY, &[FACTORY]).await;
    app.read_fragments().await;
    assert_eq!(*asks.lock().unwrap(), (0, 0));
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    // Obeya on for another factory: this one is not asked about.
    let (door, _, asks) = fake_obeya().await;
    let (_d, addr, app) = server_obeya(door, OBEYA_KEY, &["other"]).await;
    app.read_fragments().await;
    assert_eq!(*asks.lock().unwrap(), (1, 0));
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
}

#[tokio::test]
async fn the_bridge_answers_while_a_poll_of_obeya_waits() {
    let (door, says, asks) = fake_obeya().await;
    says.lock().unwrap().delay = std::time::Duration::from_millis(1500);
    let (_d, addr, app) = server_obeya(door, OBEYA_KEY, &[FACTORY]).await;
    let poll = tokio::spawn({
        let app = Arc::clone(&app);
        async move { app.read_fragments().await }
    });
    while asks.lock().unwrap().0 == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let started = std::time::Instant::now();
    assert!(menu_ids(&bridge_of(addr).await).is_empty());
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "the bridge waited on Obeya"
    );
    poll.await.unwrap();
    assert_eq!(menu_ids(&bridge_of(addr).await), ["obeya"]);
}

#[tokio::test]
async fn an_obeya_note_link_goes_on_to_the_tickets_chat() {
    let origin = "http://obeya.example.org";
    let host = format!("{FACTORY}.example.org");
    let (_d, addr, _app) = server_obeya_at(origin, None, OBEYA_KEY, &[FACTORY]).await;
    let (status, headers, _) = get(addr, &host, "/host/obeya/ticket/42").await;
    assert_eq!(status, 303);
    assert_eq!(
        headers["location"],
        "http://obeya.example.org/f/acme-web/t/42"
    );
    for path in [
        "/host/obeya/ticket/",
        "/host/obeya/ticket/4x",
        "/host/obeya/ticket/-1",
        "/host/obeya/ticket/42/more",
        "/host/obeya/",
    ] {
        let (status, _, body) = get(addr, &host, path).await;
        assert_eq!(status, 404, "{path}: {body}");
    }
    // Obeya on for other factories only, or not run at all.
    let (_d, addr, _app) = server_obeya_at(origin, None, OBEYA_KEY, &["other"]).await;
    assert_eq!(get(addr, &host, "/host/obeya/ticket/42").await.0, 404);
    let (_d, addr) = server().await;
    assert_eq!(get(addr, &host, "/host/obeya/ticket/42").await.0, 404);
    // Never on the industry site.
    let (_d, addr, _app) = server_obeya_at(origin, None, OBEYA_KEY, &[FACTORY]).await;
    assert_ne!(
        get(addr, "industry.example.org", "/host/obeya/ticket/42")
            .await
            .0,
        303
    );
}

/// The example settings with `[workshop]` asking Obeya for `acme-web` and
/// `[annex.obeya]` at [`OBEYA_ORIGIN`], loaded from a copy in `d`.
fn settings_with_obeya(d: &TestDir) -> settings::Settings {
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let repo = d.join("repo");
    copy_tree(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let text = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let text = format!(
        "{text}\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"{FACTORY}\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
         annexes = [\"obeya\"]\n\
         \n[annex.obeya]\nurl = \"{OBEYA_ORIGIN}\"\nlisten = \"127.0.0.1:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
    );
    std::fs::write(&toml, text).unwrap();
    std::fs::write(
        repo.join(format!("factories/{FACTORY}/millwright.env")),
        "MW_REPO=acme/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL=http://127.0.0.1:9/mcp\n",
    )
    .unwrap();
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0))
}

#[tokio::test]
async fn the_workshops_asks_of_obeya_send_the_annex_key_when_the_2_0_key_is_there_too() {
    // #2263 part 2: a host on its way from 2.0 holds both key files, each
    // its own value, until the guide's last step removes the 2.0 one. The
    // boot reads the annex's own file alone, so the access the workshop
    // asks Obeya with carries that value: the fake Obeya counts an ask as
    // keyed only when it carries OBEYA_KEY, the annex file's value.
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("workshop-bridge-obeya-boot");
    let s = settings_with_obeya(&d);
    let secrets = d.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    for (name, value) in [
        ("INDUSTRY_ANNEX_OBEYA_KEY", OBEYA_KEY),
        ("INDUSTRY_OBEYA_KEY", "legacy-old-key"),
    ] {
        std::fs::write(secrets.join(name), value).unwrap();
        std::fs::set_permissions(secrets.join(name), std::fs::Permissions::from_mode(0o600))
            .unwrap();
    }
    let mut problems = Vec::new();
    let boot = workshop::obeya_boot(&s, &secrets, &mut problems);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(boot.key.as_deref(), Some(OBEYA_KEY));
    let (door, _, asks) = fake_obeya().await;
    // The boot's access, asked at the fake's door: Caddy's port on the
    // bridge is not one a test can listen on.
    let access = boot.access.expect("Obeya's access").with_door(door);
    let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_owned(), sink)]);
    app.obeya_with(access);
    app.annex_keys_with(boot.keys);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    app.read_fragments().await;
    assert_eq!(
        *asks.lock().unwrap(),
        (1, 0),
        "the ask carried the annex file's value, not the 2.0 file's"
    );
    assert_eq!(menu_ids(&bridge_of(addr).await), vec!["obeya".to_owned()]);
}
