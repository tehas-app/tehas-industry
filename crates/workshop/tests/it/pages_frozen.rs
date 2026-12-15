//! The frozen pages (tehas-app/tehas-interface#20): the whole HTML of every
//! page and panel for fixed inputs, and each served file's type, cache rule
//! and sha256, compared with `tests/fixtures/pages-frozen.json`. The pages'
//! drawing moves to the Interface's crates, and this test, unchanged and
//! with the same fixture, shows that the move changes no byte.
//!
//! So it calls only what stays when they move: the router for everything
//! drawn from industry's own types (the landing page with its panels, a
//! factory's page, the JSON a page swaps its panels from), and for the rest
//! the names `workshop` and `site` keep, re-exported then: `workshop::pages`
//! (`chat`, `ticket`, `ticket_at`, `signin`, `room`, `factory`,
//! `milestones`, `releases`, `Shell`), `workshop::parts`, `workshop::Sent`,
//! `site::markdown`, `site::escape`. One path changes with the move, and
//! only the dump reads it: [`GENERATED`].
//!
//! What makes the bytes the same on every run: `App::draw_at` fixes the
//! moment the pages are drawn at, and every input is written here or in a
//! fixture. The foot names industry's version; [`masked`] puts `{version}`
//! in its place only where it is the one `crates/industry/Cargo.toml` says,
//! so a version bump changes nothing here and a foot with another version,
//! or none, fails.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use http_body_util::{BodyExt, Empty};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value, json};
use sha2::Digest;
use site::markdown::{self, Refs};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::pages::{self, MenuEntry, PluginFrame, Shell, TicketHome};
use workshop::web::{App, person_key};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::Sink;
use workshop_sync::obeya::ObeyaAccess;
use workshop_sync::{Act, Card, Cards, Closed, Known, Store};

use crate::achievements_panel::history_lines;
use crate::ports_fake::{closed_by, closed_items};
use crate::route_snapshots::{hand_off, raw, take_hand_off};
use crate::support::{FACTORY as WEB, OFF as API, Quiet, REPO};

/// 2026-11-03T12:00:00Z, when every page here is drawn.
const NOW: i64 = 1_793_707_200;
const MIN: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

const INDUSTRY: &str = "industry.example.org";
const CHAT: &str = "chat.example.org";
const HOST: &str = "acme-web-host.example.org";

/// Text that must never become markup, in every field a person or another
/// program writes.
const BAD: &str = "<img src=x onerror=alert(1)> & \"two\" 'one'";
/// A factory no settings would take, which a status may still name.
const ODD: &str = "odd<b>&\"'";

/// The generated list of the pages' files, which the dump reads for their
/// paths. In the Interface once the pages are drawn there.
const GENERATED: &str = "src/assets.rs";

// --- the fixture ---------------------------------------------------------------

fn file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages-frozen.json")
}

fn fixture(name: &str) -> Value {
    let path = file().with_file_name(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// `html` with industry's version masked where the foot writes it.
fn masked(html: &str) -> String {
    let version = include_str!("../../../industry/Cargo.toml")
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("industry's version");
    html.replace(
        &format!("tehas industry v{version}</footer>"),
        "tehas industry v{version}</footer>",
    )
}

/// The cases as they are drawn: each a name of its own and its record.
#[derive(Default)]
struct Drawn(Map<String, Value>);

impl Drawn {
    fn put(&mut self, name: &str, mut record: Value, html: &str) {
        // A list of lines, so a change shows in a diff where it is. Joined
        // by "\n" they are the page's bytes.
        record["html"] = masked(html).split('\n').collect();
        let was = self.0.insert(name.to_owned(), record);
        assert!(was.is_none(), "two cases are called {name}");
    }

    fn html(&mut self, name: &str, html: &str) {
        self.put(name, json!({}), html);
    }
}

/// Where `got` leaves `want`: the first line apart, from a little before the
/// first character apart.
fn apart(want: &Value, got: &Value) -> String {
    let (Some(w), Some(g)) = (want.as_array(), got.as_array()) else {
        return format!("\n    was {want}\n    is  {got}");
    };
    let at = (0..w.len().max(g.len()))
        .find(|i| w.get(*i) != g.get(*i))
        .unwrap_or(0);
    let line = |v: &[Value]| -> Vec<char> {
        let text = match v.get(at) {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => "<no such line>".to_owned(),
        };
        text.chars().collect()
    };
    let (w, g) = (line(w), line(g));
    let same = w.iter().zip(&g).take_while(|(a, b)| a == b).count();
    let near =
        |l: &[char]| -> String { l.iter().skip(same.saturating_sub(40)).take(120).collect() };
    format!(
        " line {}, character {}\n    was …{}\n    is  …{}",
        at + 1,
        same + 1,
        near(&w),
        near(&g)
    )
}

/// Every record of `got` is the one the fixture's `part` holds under its
/// name, and the fixture holds no other.
fn same(part: &str, got: &Map<String, Value>) {
    let want = &fixture("pages-frozen.json")[part];
    let want = want.as_object().expect("a part of the fixture");
    // Read back as the fixture is, since a number may lose its last bit on
    // the way through text.
    let got = serde_json::to_string(got).unwrap();
    let got: Map<String, Value> = serde_json::from_str(&got).unwrap();
    let mut said = Vec::new();
    for (name, w) in want {
        let Some(g) = got.get(name) else {
            said.push(format!("{name}: gone"));
            continue;
        };
        for key in w
            .as_object()
            .unwrap()
            .keys()
            .chain(g.as_object().unwrap().keys())
        {
            if w.get(key) != g.get(key) {
                let none = Value::Null;
                let of = |v: &Value| v.get(key).unwrap_or(&none).clone();
                said.push(format!("{name}: {key}{}", apart(&of(w), &of(g))));
            }
        }
    }
    said.extend(
        got.keys()
            .filter(|n| !want.contains_key(*n))
            .map(|n| format!("{n}: not in the fixture")),
    );
    said.dedup();
    assert!(
        said.is_empty(),
        "{} of {part} are not as frozen:\n{}",
        said.len(),
        said.join("\n")
    );
}

#[tokio::test]
async fn every_page_and_panel_is_drawn_as_frozen() {
    same("pages", &pages_drawn().await.0);
}

#[tokio::test]
async fn every_file_is_served_as_frozen() {
    let frozen = fixture("pages-frozen.json");
    let paths = frozen["assets"].as_object().unwrap().keys().cloned();
    same("assets", &assets_served(paths.collect()).await);
    // A file a page or a style came to load is a served file too.
    let mut loaded = BTreeSet::new();
    for page in frozen["pages"].as_object().unwrap().values() {
        for line in page["html"].as_array().unwrap() {
            loaded.extend(named(line.as_str().unwrap(), &[".js", ".css", ".svg"]));
        }
    }
    for path in loaded.clone() {
        if path.ends_with(".css") {
            let (_, css) = pages::asset(&path).unwrap_or_else(|| panic!("{path} is not served"));
            loaded.extend(named(&String::from_utf8_lossy(css), &[".woff2", ".svg"]));
        }
    }
    assert!(loaded.len() > 30, "{loaded:?}");
    for path in loaded {
        assert!(
            !frozen["assets"][&path].is_null(),
            "{path} is loaded and not in the fixture"
        );
    }
}

#[test]
fn the_cards_are_built_as_frozen() {
    same("cards", &cards_built());
}

/// Writes the fixture: `PAGES_FROZEN=write cargo test -p workshop --test it
/// pages_frozen:: -- --ignored`. Only for a change that means to change what
/// a person sees or loads, never for a move or a repin, which this proves.
#[tokio::test]
#[ignore]
async fn dump_the_frozen_pages() {
    if std::env::var("PAGES_FROZEN").as_deref() != Ok("write") {
        return;
    }
    let generated = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(GENERATED));
    let mut paths = named(&generated.unwrap(), &[".js", ".css"]);
    paths.extend(["/favicon.svg".to_owned(), "/tehas-logotype.svg".to_owned()]);
    paths.insert(format!("/fonts/{}", site::theme::LICENCE_NAME));
    paths.extend(site::theme::FONTS.map(|(n, _)| format!("/fonts/{n}")));
    let v = json!({
        "pages": pages_drawn().await.0,
        "assets": assets_served(paths).await,
        "cards": cards_built(),
    });
    let text = serde_json::to_string_pretty(&v).unwrap();
    std::fs::write(file(), format!("{text}\n")).unwrap();
}

/// The quoted paths of `text` that start at the root and end as `ends`.
fn named(text: &str, ends: &[&str]) -> BTreeSet<String> {
    text.split('"')
        .filter(|s| s.starts_with('/') && !s.starts_with("//"))
        .filter(|s| !s.contains(char::is_whitespace) && ends.iter().any(|e| s.ends_with(e)))
        .map(str::to_owned)
        .collect()
}

// --- the served files ----------------------------------------------------------

/// Each of `paths` as the chat's, the landing and a host site serve it, the
/// same on each that does.
async fn assets_served(paths: BTreeSet<String>) -> Map<String, Value> {
    let r = Rig::new(true).await;
    let mut out = Map::new();
    for path in paths {
        let mut sites = Vec::new();
        let mut record = json!(null);
        for (site, host) in [("chat", CHAT), ("landing", INDUSTRY), ("host", HOST)] {
            let (status, headers, body) = raw(r.addr, "GET", host, &path, &[], None).await;
            if status != 200 {
                continue;
            }
            let head = |k: &str| headers.get(k).map(|v| v.to_str().unwrap().to_owned());
            let hash = sha2::Sha256::digest(&body);
            let got = json!({
                "type": head("content-type"),
                "cache": head("cache-control"),
                "sha256": hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            });
            assert!(record.is_null() || record == got, "{path} on {site}");
            record = got;
            sites.push(site);
        }
        if !record.is_null() {
            record["sites"] = json!(sites);
            out.insert(path, record);
        }
    }
    out
}

// --- the server the pages are asked of -----------------------------------------

struct Rig {
    _dir: TestDir,
    app: Arc<App>,
    addr: SocketAddr,
    cookie: Option<String>,
}

impl Rig {
    /// A workshop of two factories, drawn at [`NOW`], with a person signed
    /// in when `signed`, else with no sign-in set up.
    async fn new(signed: bool) -> Rig {
        let dir = TestDir::new("pages-frozen");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let tabs = [WEB, API].map(|f| (f.to_owned(), Arc::new(Quiet) as Arc<dyn Sink>));
        let app = App::new(store, notify, tabs.to_vec());
        app.draw_at(NOW);
        let mut cookie = None;
        if signed {
            let auth = Auth::new(Sites {
                origin: format!("http://{INDUSTRY}"),
            })
            .with_factories([WEB.to_owned()])
            .with_host_sites(true);
            // A session is checked against the clock, not the pages' moment.
            let person = Person::new("jules".into(), "gho_not_real".into());
            let id = auth.session_for(person, net::now()).unwrap();
            cookie = Some(format!("industry_session={id}"));
            app.sign_in_with(Arc::new(auth));
            let world = tehas_ports::fake::World::new()
                .private()
                .person(person_key("jules").as_str(), "jules");
            app.keep_tickets(
                vec![workshop_sync::ticket_chat::Setup {
                    factory: WEB.into(),
                    repo: REPO.into(),
                    tickets: settings::Tickets::Labels,
                    markers: Default::default(),
                    machine: Default::default(),
                }],
                BTreeMap::from([(
                    WEB.to_owned(),
                    Arc::new(tehas_ports::fake::FakeSite::new(&world))
                        as Arc<dyn tehas_ports::Site>,
                )]),
                None,
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(app.clone().serve(listener));
        Rig {
            _dir: dir,
            app,
            addr,
            cookie,
        }
    }

    async fn ask(&self, host: &str, path: &str, cookie: Option<&str>) -> (Value, String) {
        let with: Vec<(&str, &str)> = cookie.map(|c| ("cookie", c)).into_iter().collect();
        let (status, headers, body) = raw(self.addr, "GET", host, path, &with, None).await;
        assert_eq!(status, 200, "{host}{path}");
        let kept: Map<String, Value> = [
            "cache-control",
            "content-security-policy",
            "content-type",
            "x-content-type-options",
        ]
        .into_iter()
        .filter_map(|k| Some((k.to_owned(), json!(headers.get(k)?.to_str().unwrap()))))
        .collect();
        let body = String::from_utf8(body.to_vec()).unwrap();
        (json!({ "headers": kept }), body)
    }

    /// The page at `path` of `host`, for the rig's person when it has one.
    async fn page(&self, d: &mut Drawn, name: &str, host: &str, path: &str) {
        let (record, html) = self.ask(host, path, self.cookie.as_deref()).await;
        d.put(name, record, &html);
    }

    async fn landing(&self, d: &mut Drawn, name: &str) {
        self.page(d, &format!("landing, {name}"), INDUSTRY, "/")
            .await;
    }

    /// The panels a JSON answer carries for the page to swap in, and what
    /// else it says.
    async fn panels(&self, d: &mut Drawn, name: &str, path: &str) {
        let (_, text) = self.ask(INDUSTRY, path, self.cookie.as_deref()).await;
        let mut rest: Value = serde_json::from_str(&text).unwrap();
        for panel in ["achievements", "panel"] {
            if let Some(html) = rest.as_object_mut().unwrap().remove(panel) {
                let name = format!("{path} {panel}, {name}");
                d.put(&name, json!({}), html.as_str().unwrap());
            }
        }
        if rest != json!({}) {
            d.put(&format!("{path} beside the panel, {name}"), rest, "");
        }
    }

    /// The two blocks the first event of the stream at `path` carries.
    async fn seconds(&self, d: &mut Drawn, name: &str, path: &str) {
        let io = TokioIo::new(TcpStream::connect(self.addr).await.unwrap());
        let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(conn);
        let req = Request::get(path).header("host", INDUSTRY);
        let req = req.body(Empty::<Bytes>::new()).unwrap();
        let mut body = tx.send_request(req).await.unwrap().into_body();
        let mut text = String::new();
        while !text.contains("\n\n") {
            let frame = body.frame().await.expect("an event").unwrap();
            text.push_str(&String::from_utf8_lossy(&frame.into_data().unwrap()));
        }
        let data = text.split_once("data: ").expect("an event's data").1;
        let data: Value = serde_json::from_str(data.trim_end()).unwrap();
        for block in ["flight", "html"] {
            let name = format!("{path} {block}, {name}");
            d.html(&name, data[block].as_str().unwrap());
        }
    }
}

// --- every page and panel ------------------------------------------------------

async fn pages_drawn() -> Drawn {
    let mut d = Drawn::default();
    // The router first: its App is what names the version the foots say.
    signed_in(&mut d).await;
    not_read(&mut d).await;
    statuses(&mut d).await;
    token_use(&mut d).await;
    finished(&mut d).await;
    each_page(&mut d);
    ticket_parts(&mut d);
    markdown_drawn(&mut d);
    d
}

/// Every page as the sites serve it to a person, all of it read, and what
/// someone who is not signed in gets.
async fn signed_in(d: &mut Drawn) {
    let r = Rig::new(true).await;
    let app = &r.app;
    app.set_known(known());
    app.set_status(status(full_status()));
    app.set_usage(serde_json::from_value(full_usage()).unwrap(), NOW - 20)
        .unwrap();
    app.board().set_activity(acts());
    let (closed, lines) = (full_closed(), full_lines());
    for (f, issues) in &closed {
        let items = closed_items(issues.as_array().unwrap());
        app.board()
            .closed_read(f, Closed::read(items, NOW - 8 * DAY), NOW - 8 * MIN);
    }
    for (f, runs) in &lines {
        let runs = runs.as_array();
        let read = history_lines(runs.cloned().unwrap_or_default(), runs.is_none());
        app.board().history_read(f, read, NOW - 9 * MIN);
    }
    app.obeya_with(
        ObeyaAccess::new("http://obeya.tehas".into(), "obeya-key-not-real".into())
            .with_factories([WEB.to_owned()]),
    );
    app.keep_milestones(
        vec![workshop_sync::milestones::Setup {
            factory: WEB.to_owned(),
            repo: REPO.to_owned(),
            release: None,
            mode: settings::Milestones::Industry,
            control: None,
        }],
        BTreeMap::new(),
    );
    for (name, host, path) in [
        ("landing, everything read", INDUSTRY, "/"),
        ("landing, on a port", "industry.example.org:8443", "/"),
        ("landing, on a name alone", "industry", "/"),
        ("factory, with its history", INDUSTRY, "/factory/acme-web"),
        ("factory, without history", INDUSTRY, "/factory/acme-api"),
        ("milestones", INDUSTRY, "/factory/acme-web/milestones"),
        ("releases, framed", INDUSTRY, "/factory/acme-web/releases"),
        ("sign-in's own page", INDUSTRY, "/signin"),
        ("room", INDUSTRY, "/room"),
        ("ticket in the shell", INDUSTRY, "/f/acme-web/t/42"),
        ("chat", CHAT, "/"),
        ("ticket on the chat's site", CHAT, "/acme-web/ticket/42"),
    ] {
        r.page(d, name, host, path).await;
    }
    r.panels(d, "everything read", "/usage.json").await;
    r.panels(d, "with its history", "/factory/acme-web/usage.json")
        .await;

    let cookie = r.cookie.as_deref().unwrap();
    let (nonce, code) = hand_off(r.addr, cookie, HOST, "/ticket/42").await;
    let host_cookie = take_hand_off(r.addr, HOST, &nonce, &code).await;
    let (record, html) = r.ask(HOST, "/ticket/42", Some(&host_cookie)).await;
    d.put("ticket on its host site", record, &html);

    for path in ["/", "/factory/acme-web?a=%3Cb%3E&c=1", "/signin"] {
        let (record, html) = r.ask(INDUSTRY, path, None).await;
        d.put(&format!("signed out, {path}"), record, &html);
    }
}

/// Nothing read yet, and reads that failed before one worked.
async fn not_read(d: &mut Drawn) {
    let r = Rig::new(false).await;
    r.landing(d, "nothing read, no sign-in").await;
    r.panels(d, "not read", "/usage.json").await;
    r.app.set_known(known());
    r.app.board().usage_failed();
    r.app.board().activity_failed(format!("no memory: {BAD}"));
    r.app
        .board()
        .closed_failed(WEB, "no answer".to_owned(), NOW - MIN);
    r.landing(d, "every first read failed").await;
    r.page(d, "factory, nothing read", INDUSTRY, "/factory/acme-web")
        .await;
    r.page(d, "room, no sign-in", INDUSTRY, "/room").await;
    r.page(d, "chat, no sign-in", CHAT, "/").await;
}

/// The panels drawn from the status alone, each state on a landing page with
/// nothing else on it.
async fn statuses(d: &mut Drawn) {
    let r = Rig::new(false).await;
    let failing = |name: &str, since: i64| json!({"name": name, "failing_since": since});
    let annex = |name: &str, reachable: Value, fault: Value, list: Value| {
        json!({"name": name, "factories": [], "release": null, "reachable": reachable,
               "view_list_at": list, "fault": fault, "plugins": [], "plugins_fault": null})
    };
    let disk = |holding: bool, stale: bool, host: Value, fs: Value| {
        json!({"host": host, "holding": holding, "why": format!("the pool: {BAD}"),
               "at": NOW, "stale": stale, "fs": fs})
    };
    for (name, over) in [
        (
            "no pools, a turn ahead of the clock",
            json!({"at": NOW + 9}),
        ),
        (
            "every part working",
            json!({"liveness": [{"name": "workshop"}]}),
        ),
        (
            "parts failing for seconds, minutes, hours and days",
            json!({"liveness": [failing("a", NOW - 119), failing("b", NOW - 120),
                                failing("c", NOW - 2 * HOUR), failing("d", NOW - 2 * DAY),
                                failing("e", NOW + 60)]}),
        ),
        (
            "annexes, each way to be reached",
            json!({"annexes": [annex("a", json!(true), json!(null), json!(NOW)),
                               annex("b", json!(true), json!("late"), json!(null)),
                               annex("c", json!(false), json!(null), json!(null)),
                               annex("d", json!(null), json!("<b>"), json!(null)),
                               annex("e", json!(null), json!(null), json!(NOW - 3 * DAY))]}),
        ),
        (
            "the line alone, fresh",
            json!({"lines": [line(WEB, NOW - MIN)]}),
        ),
        (
            "no hold on a host not known",
            json!({"disk": disk(false, false, json!(null), json!(null))}),
        ),
        (
            "a hold, its finding stale",
            json!({"disk": disk(true, true, json!(BAD), json!({"source": "/p",
                "mount": "/mnt/<pool>", "total": 2_199_023_255_552_u64, "free": 900}))}),
        ),
    ] {
        let mut v = json!({"api": 2, "at": NOW, "pools": []});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        r.app.set_status(status(v));
        r.landing(d, name).await;
    }
}

/// The token panel in each state of its answer.
async fn token_use(d: &mut Drawn) {
    let r = Rig::new(false).await;
    let set = |v: Value, read: i64| {
        let answer = serde_json::from_value(v).unwrap();
        r.app.set_usage(answer, read).unwrap();
    };
    let blank = |over: Value| {
        let mut v = json!({"at": "2026-11-03T11:59:30Z", "live_at": null, "behind_bytes": 0,
            "in_flight": null, "last_5m": [], "last_60m": [], "minutes": [], "hours": [],
            "days": [], "by_issue": {}, "unreadable": 0, "first_error": null});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    set(blank(json!({})), NOW - 121);
    r.panels(d, "empty and old", "/usage.json").await;
    set(
        blank(json!({"behind_bytes": 1, "in_flight": [], "unreadable": 1})),
        NOW - 3 * HOUR,
    );
    r.app.board().usage_failed();
    r.panels(
        d,
        "still catching up, and the last ask failed",
        "/usage.json",
    )
    .await;

    // One model, its usage never known, all of it a person's.
    let person = json!({"hours": [span("2026-11-03T11", WEB, "small", [2, 2, 90, 10, 0], "jules", [0, 0])],
        "last_5m": [flow(WEB, "small", [2, 2, 90, 10, 0], [0, 0])],
        "in_flight": [flight(WEB, "small", 1)]});
    set(blank(person), NOW);
    r.panels(d, "one model with no speed", "/usage.json").await;

    // Counts no gate means, one that rounds to no rate, and more models in
    // flight than colours with no speed at all.
    let most = u64::MAX;
    let nonsense = json!({"hours": [
            span("2026-11-03T10", WEB, "small", [1, 0, most, most, most], "-", [1, 1]),
            span("2026-11-03T10", WEB, "tiny", [1, 0, 0, 1, 0], "-", [1, 250_000])],
        "in_flight": (0..7).map(|i| flight(WEB, &format!("new-{i}"), 1))
            .chain([flight(WEB, "small", 3), flight(WEB, "tiny", 2)]).collect::<Vec<_>>()});
    set(blank(nonsense), NOW - 2 * DAY);
    r.panels(d, "counts past the end", "/usage.json").await;

    // Six models hold the colours; the next answer's take the ones no
    // longer shown.
    set(full_usage(), NOW);
    let later = |m: &str, n: u64| span("2026-11-03", WEB, m, [1, 0, n, 0, 0], "-", [0, 0]);
    set(
        blank(json!({"days": [later("new-a", 30), later("new-b", 20), later("large", 10)]})),
        NOW,
    );
    r.panels(d, "new models take the free colours", "/usage.json")
        .await;

    // The live line is kept by the clock, so it is handed in as of now.
    set(full_usage(), NOW);
    let per_second: Vec<u64> = (0..300).map(|i| (i * 37) % 211).collect();
    let seconds = |tokens: &[u64]| {
        json!({"end": "2026-11-03T12:00:00Z", "rows": [
            {"factory": WEB, "person": "-", "pool": "main", "model": "large", "tokens": tokens},
            {"factory": API, "person": "-", "pool": "main", "model": "small", "tokens": tokens}]})
    };
    for (name, in_flight, seconds) in [
        (
            "a live line",
            json!([flight(WEB, "large", 2), flight(API, "small", 5)]),
            seconds(&per_second),
        ),
        ("a live line of nothing", json!(null), seconds(&[0; 300])),
        ("a live line with no seconds", json!([]), json!(null)),
    ] {
        let line = json!({"at": "2026-11-03T12:00:00Z", "live_at": null,
                          "in_flight": in_flight, "seconds": seconds});
        let live = serde_json::from_value(line).unwrap();
        r.app.board().set_live(live, net::now());
        r.seconds(d, name, "/live").await;
    }
    r.app.set_known(known());
    let line = json!({"at": "2026-11-03T12:00:00Z", "live_at": null,
        "in_flight": [flight(WEB, "large", 2), flight(API, "small", 5)],
        "seconds": seconds(&per_second)});
    let live = serde_json::from_value(line).unwrap();
    r.app.board().set_live(live, net::now());
    r.seconds(d, "its own line alone", "/factory/acme-web/live")
        .await;
    r.landing(d, "with a live line").await;
}

/// The Achievements panel past its limits, after a failed read and with the
/// history switched off.
async fn finished(d: &mut Drawn) {
    let closed = |r: &Rig, f: &str, issues: &[Value]| {
        let read = Closed::read(closed_items(issues), NOW - 8 * DAY);
        r.app.board().closed_read(f, read, NOW - DAY);
    };
    let done = |from: u64, n: u64, labels: &[&str]| -> Vec<Value> {
        (from..from + n)
            .map(|i| issue(i, "Done", "", NOW - DAY - i as i64, labels, &[], None))
            .collect()
    };

    // 24 cards and a line for the rest; 24 cards and none left.
    let r = Rig::new(false).await;
    r.app.set_known(known());
    let mut many = done(100, 26, &[]);
    many.extend(done(200, 25, &["epic"]));
    closed(&r, WEB, &many);
    closed(&r, API, &done(300, 24, &[]));
    for f in [WEB, API] {
        let path = format!("/factory/{f}/usage.json");
        r.panels(d, "cards at the limit", &path).await;
    }

    // Reads that failed after one worked, one card closed since.
    let r = Rig::new(false).await;
    r.app.set_known(known());
    let mut cards = done(1, 1, &[]);
    cards.push(issue(2, "Since", "", NOW - MIN, &[], &[], None));
    closed(&r, WEB, &cards);
    r.app
        .board()
        .closed_failed(WEB, format!("{BAD} {}", "x".repeat(120)), NOW - 10 * MIN);
    r.app
        .board()
        .history_failed(API, "the gate did not answer".to_owned(), NOW - 3 * HOUR);
    r.app.board().set_activity(Vec::new());
    r.app.board().activity_failed("locked".to_owned());
    r.landing(d, "the last reads failed").await;

    // No `[archive]`.
    let r = Rig::new(false).await;
    r.app.set_known(known());
    r.app.history_off();
    closed(&r, WEB, &done(1, 2, &[]));
    r.landing(d, "history not set up").await;

    // One factory alone has no switch between factories.
    r.app.set_known(Known {
        factories: [WEB.to_owned()].into(),
        ..Known::default()
    });
    r.landing(d, "one factory").await;
}

/// Each page's own function, under every bar the shell draws: none, as in a
/// frame, a person's, whose menu frames a plugin's view, and no one's.
fn each_page(d: &mut Drawn) {
    let entry = |label: &str, href: &str, current: bool, view: Option<PluginFrame>| MenuEntry {
        label: label.to_owned(),
        href: href.to_owned(),
        current,
        view,
    };
    let frame = PluginFrame {
        name: BAD.to_owned(),
        origin: "https://obeya-view.example.org".to_owned(),
        version: "v1".to_owned(),
        src: format!("https://obeya-view.example.org/_v/v1/{BAD}"),
    };
    let person = Shell::bar(
        Some("äiti<b>"),
        vec![
            entry("Industry", "/", true, None),
            entry(BAD, &format!("/{BAD}"), false, None),
            entry(BAD, "/framed", true, Some(frame)),
        ],
    );
    let no_one = Shell::bar(None, Vec::new());
    for (bar, shell) in [
        ("no bar", None),
        ("a person's bar", Some(&person)),
        ("no one's bar", Some(&no_one)),
    ] {
        let login = shell.and_then(|s| s.login.as_deref());
        let host = TicketHome::Host;
        for (name, html) in [
            ("chat", pages::chat(login, shell)),
            ("ticket", pages::ticket(ODD, 7, login, shell)),
            ("ticket, host", pages::ticket_at(host, WEB, 7, login, shell)),
            ("sign-in", pages::signin(&format!("/a?b={BAD}"), shell)),
            ("room", pages::room(shell)),
            (
                "factory",
                pages::factory(ODD, "<i>use</i>", "<i>won</i>", true, shell),
            ),
            (
                "factory, no milestones",
                pages::factory(WEB, "", "", false, shell),
            ),
            ("milestones", pages::milestones(ODD, Some(BAD), shell)),
            ("milestones, GitHub's", pages::milestones(WEB, None, shell)),
            ("releases", pages::releases(ODD, Some(BAD), shell)),
            ("releases, GitHub's", pages::releases(WEB, None, shell)),
        ] {
            d.html(&format!("drawn, {name}, {bar}"), &html);
        }
    }
    d.html("escape", &site::escape(BAD));
}

/// The ticket page's parts from its JSON.
fn ticket_parts(d: &mut Drawn) {
    for (name, v) in [
        ("everything on it", full_ticket()),
        ("locked and hostile", locked_ticket()),
        (
            "a first view",
            json!({"issue": 7, "title": "T", "partial": true, "assistant": {"on": false}}),
        ),
        (
            "a full view with little on it",
            json!({"issue": 7, "title": "T", "partial": false, "progress": {"stages": []},
                   "assistant": {"on": true}, "actions": [{"kind": "top", "text": "Top", "enabled": true}]}),
        ),
        ("no view at all", json!({})),
    ] {
        for (part, html) in workshop::parts(&v) {
            d.html(&format!("ticket's {part}, {name}"), &html);
        }
    }
    // A stream sends a part again only when its HTML changed.
    let mut sent = workshop::Sent::default();
    let mut v = full_ticket();
    let first = sent.changed(&v);
    v["title"] = json!("Renamed");
    let second = sent.changed(&v);
    for (name, events) in [("first", first), ("after a new title", second)] {
        let names: Vec<&str> = events.iter().map(|e| e.0).collect();
        d.html(&format!("the stream's parts, {name}"), &names.join("\n"));
    }
}

fn markdown_drawn(d: &mut Drawn) {
    for (name, refs) in [
        ("plain", Refs::Plain),
        ("tickets", Refs::Tickets),
        ("unlinked", Refs::Unlinked),
    ] {
        d.html(
            &format!("markdown, {name}"),
            &markdown::render(MARKDOWN, refs),
        );
        d.html(
            &format!("markdown's plain text, {name}"),
            &markdown::text(INLINE, refs),
        );
    }
    let deep = |mark: &str| {
        let lines = (0..20).map(|i| mark.replace('@', &"  ".repeat(i)) + &format!("level {i}"));
        lines.collect::<Vec<_>>().join("\n")
    };
    let quotes = format!("{} too deep", ">".repeat(40));
    d.html(
        "markdown, past the depth",
        &markdown::render(&format!("{quotes}\n\n{}", deep("@- ")), Refs::Plain),
    );
}

const INLINE: &str = "#1 a#2 (#3), #04 #5x #6-7 #1234567890 \"#8\" #9. é#10 # <b>&\"'";

const MARKDOWN: &str = "# One #\r\n## Two C#\n###### Six\n####### seven\n#none\n    # indented\n\n\
A line with `co<de`, ``, **strong *em* <b>**, __under__, __a__b c__, snake__case__x, a_b_c, _em_, * no *, *yes*,\n\
~~gone~~, [a **link** https://x.example](https://example.org/?a=1&b=\"2\"), [empty](https://), [js](javascript:alert), []( x\n\
https://example.org/path). http://example.org <https://example.org/a> https://... `open **open\r\
#12 and #0, x#4 (#5) [#6](https://example.org/6)\n\n\
***\n- - -\n--\n\n\
> quoted **text**\n> > twice\n>\n> - in a list\nafter\n\n\
- one\n  goes on\n- two\n  - nested\n  1. numbered inside\n\n- three\n* same list\n\n\
7. seven\n8) eight\n\n1. first\n\n1234567890. no item\n-none\n\n\
```rust\nlet a = \"<b>\";\n\n# no heading\n```\n~~~\ntilde\n~~~\n\
| a | b **c** |\n|:--|--:|\n| 1 | 2 | 3 |\n| <i> |\n|| no table\n\n| a |\nnot a divider\n\n```\nleft open <b>";

// --- what the pages are drawn from ---------------------------------------------

fn known() -> Known {
    let endpoint = |pool: &str, models: &[&str]| settings::view::Endpoint {
        pool: pool.to_owned(),
        url: format!("https://gateway.example.org/{pool}"),
        models: models.iter().map(|m| (*m).to_owned()).collect(),
    };
    Known {
        factories: [WEB, API, ODD, "plans"].map(str::to_owned).into(),
        repos: [WEB, ODD, "plans"]
            .map(|f| (f.to_owned(), REPO.to_owned()))
            .into(),
        endpoints: vec![endpoint("main", &["small", "<b>"]), endpoint("<i>", &[])],
    }
}

fn status(v: Value) -> wire::View {
    serde_json::from_value(v).expect("a status")
}

/// A factory's line as its last pass, at `at`, left it.
fn line(factory: &str, at: i64) -> Value {
    json!({"factory": factory, "problem": null, "record": {"factory": factory, "at": at,
        "fresh_for": 1800,
        "queue": {"read_at": at - 60, "slots": {"lanes": 3, "allowed": 2, "busy": 1},
            "counts": {"can_start": 1, "needs_approval": 2, "waits": 3, "stuck": 4, "running": 5},
            "oldest_approval": 1_382_400},
        "shift": {"started": at - HOUR, "minutes": 60, "start_context": 50_000, "peak": 900,
            "last_end": "context"},
        "holds": {"day": "2026-11-03", "count": 350}}})
}

fn full_status() -> Value {
    let factory = |name: &str, over: Value| {
        let mut v = json!({"name": name, "priority": "normal", "tag": "v2.1.0",
            "installed": "v2.1.0", "running": 0, "cycles": null, "plan": null, "why": null,
            "held": 0, "problem": null, "limit_at": null});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let alert = |kind: &str, since: i64, link: &str| json!({"kind": kind, "since": since, "text": format!("{kind}: {BAD}"), "link": link});
    let bare =
        json!({"factory": ODD, "at": NOW - HOUR, "fresh_for": 60, "queue": null, "shift": null});
    let (mut undecided, mut quiet) = (line(API, NOW - 60), line("plans", NOW - 60));
    undecided["record"]["queue"]["slots"]["allowed"] = json!(null);
    undecided["record"]["queue"]["oldest_approval"] = json!(null);
    undecided["record"]["shift"]["start_context"] = json!(null);
    undecided["record"]["shift"]["last_end"] = json!(null);
    quiet["record"] = json!(null);
    json!({
        "api": 2,
        "at": NOW - 42,
        "pools": [
            {"name": "main", "ceiling": 4, "max_wait": 86_400, "factories": [
                factory(WEB, json!({"priority": "high", "running": 1, "cycles": 2, "plan": true,
                    "why": format!("given {BAD}"), "alerts": [
                        alert("paused", NOW - 2 * HOUR, "https://acme-web.example.org/?a=1&b=\"2\""),
                        alert("held-by-one", NOW - 10, "http://example.org/plain"),
                        alert("frozen", NOW - 3 * DAY, ""),
                        alert("liveness", NOW - 10 * MIN, "javascript:alert(1)")]})),
                factory(API, json!({"cycles": 1, "plan": false, "why": "held for priority",
                    "installed": "v2.0.0<b>", "held": 600, "problem": format!("status: {BAD}")})),
                factory(ODD, json!({"priority": BAD, "tag": "", "installed": null, "running": 2,
                    "alerts": [alert("frozen", NOW, "https://example.org/")]}))]},
            {"name": "spare<i>", "ceiling": 1, "max_wait": 60, "factories": [
                factory("stuck", json!({"cycles": 0, "plan": true, "why": "given", "held": 5,
                    "stuck": true, "stuck_for": 4_000, "blockers": ["#1 waits", BAD]})),
                factory("stuck-too", json!({"tag": "v<1>", "installed": null, "stuck": true,
                    "stuck_for": 1}))]},
            {"name": "empty", "ceiling": 0, "max_wait": 0, "factories": []}],
        "liveness": [
            {"name": "workshop"},
            {"name": BAD, "factory": WEB, "failing_since": NOW - 600, "why": format!("why {BAD}")}],
        "annexes": [
            {"name": BAD, "factories": [WEB, ODD], "release": "v1<b>", "reachable": false,
             "view_list_at": NOW - 600, "fault": BAD, "plugins": [], "plugins_fault": null}],
        "features": ["archive", BAD],
        "lines": [line(WEB, NOW - 30 * MIN), undecided, quiet,
            {"factory": ODD, "record": bare, "problem": null},
            {"factory": "broken", "record": null, "problem": format!("unreadable: {BAD}")}],
        "disk": {"host": "host-1", "holding": true, "why": "the pool is at 91%", "at": NOW,
            "stale": false, "fs": {"source": "/pool", "mount": "/mnt/pool",
                "total": 1_099_511_627_776_u64, "free": 98_956_046_499_u64}},
    })
}

/// A row of a span: requests, unknown, input, output and cached, and the
/// speeds counted and added up.
fn span(
    at: &str,
    factory: &str,
    model: &str,
    counts: [u64; 5],
    person: &str,
    speed: [u64; 2],
) -> Value {
    let mut v = flow(factory, model, counts, speed);
    v["at"] = json!(at);
    v["person"] = json!(person);
    v["issue"] = json!(null);
    v
}

fn flow(factory: &str, model: &str, counts: [u64; 5], speed: [u64; 2]) -> Value {
    let [requests, unknown, input, output, cached] = counts;
    json!({"factory": factory, "pool": "main", "model": model, "person": "-",
        "requests": requests, "unknown": unknown, "input": input, "output": output,
        "cached": cached, "timed": speed[0], "rate_sum": speed[1]})
}

fn flight(factory: &str, model: &str, requests: u64) -> Value {
    json!({"factory": factory, "pool": "main", "model": model, "person": "-", "requests": requests})
}

/// Nine models, so three share no colour, over both spans, with a person's
/// own work, unknown usage, speeds on both sides of 100 and rows that count
/// nothing.
fn full_usage() -> Value {
    const MODELS: [&str; 9] = [
        "large", "small", BAD, "-", "m-five", "m-six", "m-seven", "m-eight", "m-nine",
    ];
    let mut v = fixture("usage.json");
    v["at"] = json!("2026-11-03T11:59:30Z");
    v["behind_bytes"] = json!(1_234_567);
    v["unreadable"] = json!(1_000);
    v["first_error"] = json!("a line no page may show");
    v["by_issue"] = json!({
        WEB: {"21": {"input": 1_234_567, "output": 300}, "22": {"input": 5, "output": 6}},
        API: {"40": {"input": 0, "output": 0}},
    });
    let each = |f: &dyn Fn(u64, &str) -> Value| -> Vec<Value> {
        MODELS
            .iter()
            .enumerate()
            .map(|(i, m)| f(i as u64, m))
            .collect()
    };
    // A model with a speed in the last minutes, one with it in the hours
    // alone, and one with none.
    v["last_5m"] = json!([
        flow(WEB, "large", [9, 0, 1_200, 30_000, 800], [2, 85_000]),
        flow(API, "m-nine", [2, 1, 90, 10, 0], [1, 120_000])
    ]);
    v["in_flight"] = json!(each(&|i, m| flight(WEB, m, 20 - i)));
    v["last_60m"] = json!(each(&|i, m| flow(
        if i % 2 == 0 { WEB } else { API },
        m,
        [10, i / 8, 9_000 - 900 * i, 100, 50 * i],
        [1, 150_000]
    )));
    let mut hours = each(&|i, m| {
        let (f, who) = [(WEB, "-"), (API, "jules"), (WEB, BAD)][(i % 3) as usize];
        let counts = [3, u64::from(i == 4), 40_000 >> i, 700, 20_000 >> i];
        span("2026-11-03T11", f, m, counts, who, [2, 60_000 + 90_000 * i])
    });
    hours.extend([
        span("2026-11-03T06", WEB, "large", [1, 0, 12, 0, 0], "-", [0, 0]),
        span("2026-11-02T18", WEB, "small", [4, 4, 0, 0, 0], "-", [0, 0]),
        span("2026-11-01T11", WEB, "small", [1, 0, 9, 9, 0], "-", [0, 0]),
    ]);
    v["hours"] = json!(hours);
    v["days"] = json!([
        span(
            "2026-11-03",
            WEB,
            "large",
            [9, 0, 3_000_000_000, 2_500_000, 1],
            "-",
            [0, 0]
        ),
        span(
            "2026-11-02",
            API,
            "small",
            [1, 0, 150_000_000, 5, 0],
            "-",
            [0, 0]
        ),
        span(
            "2026-10-20",
            WEB,
            "large",
            [2, 0, 900_000_000, 7, 0],
            "",
            [0, 0]
        ),
        span("2026-10-05", WEB, "m-six", [1, 0, 1, 1, 0], "-", [0, 0])
    ]);
    v
}

/// More acts than a view holds, one that is no action, one of no ticket, and
/// a why of each length.
fn acts() -> Vec<Act> {
    let act = |seq: i64, at: i64, factory: &str, issue: u64, verb: &str, detail: &str| Act {
        seq,
        at,
        factory: factory.to_owned(),
        issue,
        verb: verb.to_owned(),
        detail: detail.to_owned(),
    };
    let long = "a word ".repeat(30);
    let mut out = vec![
        act(1, NOW - 5, WEB, 7, "plan", "Short."),
        act(2, NOW - 5, WEB, 8, BAD, BAD),
        act(3, NOW - 119, ODD, 9, "hold", &long),
        act(
            4,
            NOW - 120,
            WEB,
            0,
            "retry",
            "\n  First   line\nsecond <line>",
        ),
        act(5, NOW - 2 * HOUR, API, 10, "start", &"x".repeat(161)),
        act(6, NOW - 2 * DAY, WEB, 11, "start", ""),
        act(7, NOW + MIN, WEB, 12, "note", "no action"),
        act(8, i64::MAX, WEB, 13, "start", "a moment past the calendar"),
        act(9, NOW - 5, "gone", 14, "start", &"é".repeat(160)),
    ];
    out.extend((10..30).map(|i| act(i, NOW - i * HOUR, API, i as u64, "start", "next")));
    out
}

/// A ticket as the closed issues' read gives it, closed at `at`. `pr` is the
/// lines its merged pull request changed.
fn issue(
    n: u64,
    title: &str,
    body: &str,
    at: i64,
    labels: &[&str],
    parts: &[u64],
    pr: Option<u64>,
) -> Value {
    let at = when(at);
    let prs: Vec<Value> = pr
        .map(|l| json!({"number": n + 1_000, "merged": true, "mergedAt": at, "additions": l, "deletions": 0}))
        .into_iter()
        .collect();
    json!({"__typename": "Issue", "number": n, "title": title, "state": "CLOSED",
        "stateReason": "COMPLETED", "closedAt": at, "body": body,
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "subIssues": {"nodes": parts.iter().map(|p| json!({"number": p})).collect::<Vec<_>>()},
        "closedByPullRequestsReferences": {"nodes": prs}})
}

/// A run of `issue` of `seconds`, which ended as `outcome`.
fn run(kind: &str, issue: u64, seconds: i64, outcome: &str) -> Value {
    json!({"kind": kind, "issue": issue, "started": when(NOW - DAY - seconds),
           "ended": when(NOW - DAY), "outcome": outcome})
}

fn when(at: i64) -> String {
    let t = chrono::DateTime::from_timestamp(at, 0).unwrap();
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// What each factory closed: cards of every medal and rate, an epic counted
/// by its parts and one by its own lines, and issues no cycle worked on.
fn full_closed() -> BTreeMap<String, Value> {
    let web = json!([
        issue(
            20,
            "Checkout rework",
            "## Why\n\nThe cart and the payment step, together.",
            NOW - 2 * HOUR,
            &["epic"],
            &[21, 22, 90],
            None
        ),
        issue(
            21,
            "Cart totals",
            "Worked out **once**.",
            NOW - 3 * HOUR,
            &[],
            &[],
            Some(1_234)
        ),
        issue(
            22,
            BAD,
            &format!("{BAD} {}", "more words ".repeat(40)),
            NOW - 50,
            &[],
            &[],
            Some(5)
        ),
        issue(23, "One line", "", NOW - 2 * DAY, &[], &[], Some(1)),
        issue(24, "Took four tries", "", NOW - 3 * DAY, &[], &[], None),
        issue(25, " ", "", NOW - 4 * DAY, &[], &[], Some(9)),
        issue(
            26,
            "By its own lines",
            "",
            NOW - 5 * DAY,
            &[],
            &[91],
            Some(40)
        ),
        issue(27, "By hand", "", NOW - DAY, &[], &[], None),
        issue(28, "By hand too", "", NOW - DAY, &[], &[], None)
    ]);
    let api = json!([issue(
        40,
        "No history",
        "Text.",
        NOW - DAY,
        &[],
        &[],
        Some(3)
    )]);
    let plans = json!([issue(50, "By hand", "", NOW - DAY, &[], &[], None)]);
    [(WEB, web), (API, api), ("plans", plans)]
        .map(|(f, v)| (f.to_owned(), v))
        .into()
}

/// Each factory's history, null for the one that has none.
fn full_lines() -> BTreeMap<String, Value> {
    let web = json!([
        run("plan", 20, 20 * MIN, "done"),
        run("work", 21, 90 * MIN, "closed"),
        run("work", 22, HOUR, "failed"),
        run("work", 22, HOUR, "failed-differently"),
        run("work", 22, HOUR, "closed"),
        run("work", 22, HOUR, "merged"),
        run("work", 22, HOUR, "finished"),
        run("work", 22, HOUR, "closed"),
        run("work", 23, HOUR, "failed"),
        run("work", 23, HOUR, "closed"),
        run("work", 24, HOUR, "failed"),
        run("work", 25, 5, "closed"),
        run("work", 26, 2 * HOUR, "closed"),
        {"kind": "telemetry-rename", "issue": 22},
        "no line of history"
    ]);
    let plans = json!([run("plan", 51, HOUR, "done")]);
    [(WEB, web), (API, json!(null)), ("plans", plans)]
        .map(|(f, v)| (f.to_owned(), v))
        .into()
}

/// A ticket's JSON with each stage, each part of the box, each row of the
/// chat and each entry of the logbook.
fn full_ticket() -> Value {
    let md = |t: &str| markdown::render(t, Refs::Tickets);
    let comment = "https://github.com/acme/acme-web/issues/7#issuecomment-1";
    let stage =
        |name: &str, mark: &str, fact: Value| json!({"name": name, "mark": mark, "fact": fact});
    let file = |kind: &str, size: u64, how: Value| json!({"kind": "file", "at": NOW, "who": "jules", "name": BAD, "file_kind": kind, "size": size, "how": how});
    json!({
        "factory": WEB, "issue": 7, "title": format!("A title {BAD}"), "you": "jules",
        "url": "https://github.com/acme/acme-web/issues/7", "partial": false, "lock": null,
        "state": {"says": "Waits <for> #3", "tone": "go"},
        "waits": {"text": "Waits for #3 & <b>."},
        "progress": {
            "stages": [
                stage("Idea", "done", json!({"text": ""})),
                stage("In line", "todo", json!({"text": "3rd", "ago": NOW - 60})),
                stage("Blueprint", "now", json!({"text": "", "ago": NOW - 60})),
                stage("Production", "stop", json!({"text": "step <4>"})),
                stage("Review", "wait", json!({"text": "", "at": NOW})),
                stage("Shipped", "end", json!(null))],
            "detail": {"at": 2, "tone": "plan", "ask": false, "ticks": {"at": 2, "total": 4}, "rows": [
                [{"kind": "what", "text": BAD}, {"kind": "text", "text": BAD},
                 {"kind": "value", "pre": "in <", "value": BAD, "post": ">"},
                 {"kind": "link", "pre": "by ", "text": "#4", "href": "http://example.org/?a=\'&b", "post": "."},
                 {"kind": "link", "text": "#5", "href": "https://"},
                 {"kind": "issues", "pre": "ahead: ", "issues": [3, 4], "more": 4},
                 {"kind": "issues", "issues": [3], "more": 0}],
                [{"kind": "since", "pre": "for ", "at": NOW - 60}, {"kind": "since"},
                 {"kind": "took", "pre": "took ", "seconds": 60}, {"kind": "took"},
                 {"kind": "tokens", "count": 950}, {"kind": "tokens", "count": 2_000},
                 {"kind": "tokens", "count": 1_840_000}, {"kind": "tokens"},
                 {"kind": "round", "at": 2, "limit": 3}, {"kind": "round", "at": 3, "limit": 3, "stopped": true},
                 {"kind": "round", "at": 1}, {"kind": "round"}, {"kind": "script", "text": "x"}]]}},
        "assistant": {"on": true, "thinking": true},
        "question": {"answers": [{"choice": "a", "label": "Yes <b>"}, {"choice": "b", "label": "No"}]},
        "stop": {"why": "Only an <admin> may.", "answers": [{"choice": "retry", "label": "Retry"}]},
        "actions": [
            {"kind": "start", "text": "Start", "enabled": false, "why": "It <runs>."},
            {"kind": "hold", "text": "Hold", "enabled": true, "why": null},
            {"kind": "plan", "text": "Ask for a blueprint", "enabled": true, "why": ""}],
        "chat": [
            {"kind": "line", "at": NOW - 9, "text": "asked of #3 <b>", "logged": comment},
            {"kind": "line", "at": null, "text": "said"},
            {"kind": "say", "id": 1, "at": NOW, "who": "jules", "text": format!("see #3 {BAD}")},
            {"kind": "say", "id": 2, "at": NOW, "who": "jules<b>", "text": "posted", "logged": comment},
            {"kind": "say", "id": 3, "at": NOW, "who": "jules", "text": "shaped", "shaped": true},
            {"kind": "press", "id": 4, "at": NOW, "who": "jules", "text": "held it"},
            {"kind": "assistant", "id": 5, "at": NOW, "text": "**a**", "html": md("**a** #3"), "may_log": true},
            {"kind": "assistant", "id": 6, "at": NOW, "html": md("b"), "logged": "https://example.org/"},
            {"kind": "assistant", "id": 7, "at": NOW, "html": md("c"), "may_log": false},
            file("image", 1_023, json!("vision")), file("image", 1_025, json!("ocr")),
            file("pdf", 1_572_864, json!(null)),
            {"kind": "propose", "text": "Hold <it>", "press": {"kind": "hold", "why": BAD}, "enabled": true},
            {"kind": "propose", "text": "Start", "press": {"kind": "start"}, "enabled": false, "why": "It <runs>."},
            {"kind": "edit", "title": BAD, "body": format!("{BAD}\n\nmore"), "shaped_with": ["a <skill>", "b"]},
            {"kind": "edit", "title": "T", "body": "", "saved": true}],
        "logbook": [
            {"kind": "opened", "at": NOW, "who": "jules", "url": "https://github.com/acme/acme-web/issues/7",
             "html": md("What it *asks*."), "more": 1_200},
            {"kind": "hold", "at": NOW, "who": BAD, "url": comment, "html": md(BAD), "more": 0},
            {"kind": "", "at": NOW, "who": "x", "url": "https://example.org/", "more": 3}],
    })
}

/// A ticket being worked on, with words no factory says and links that go
/// nowhere a page may lead.
fn locked_ticket() -> Value {
    let stage = json!({"name": BAD, "mark": "x onclick", "fact": {"text": BAD}});
    json!({
        "issue": 8, "title": BAD, "url": "https://github.com/acme/acme-web/issues/8?x",
        "state": {"says": BAD, "tone": BAD}, "lock": format!("A cycle runs {BAD}"),
        "progress": {"stages": vec![stage; 6], "detail": {"at": null, "tone": "x onclick",
            "ask": true, "ticks": {"at": 5, "total": 4}, "rows": [
                [{"kind": "what", "text": BAD},
                 {"kind": "link", "text": BAD, "href": "javascript:alert(1)"}]]}},
        "assistant": {"on": false},
        "actions": [{"kind": BAD, "text": BAD, "enabled": false}],
        "chat": [{"kind": "say", "id": 1, "at": NOW, "who": "jules", "text": "hi"}],
        "logbook": [{"kind": BAD, "at": null, "who": "x", "url": "javascript:x", "more": 3}],
    })
}

// --- the cards -----------------------------------------------------------------

/// The cards built from the reads of `achievements-panel.json`, and of the
/// full landing page here, as the Interface's `model::achievements::Cards`
/// writes them: its drawing tests start from these and not from the rule.
fn cards_built() -> Map<String, Value> {
    let f = fixture("achievements-panel.json");
    let by_factory = |v: &Value| -> BTreeMap<String, Value> {
        v.as_object().unwrap().clone().into_iter().collect()
    };
    let usage = full_usage();
    let build =
        |closed: &BTreeMap<String, Value>, lines: &BTreeMap<String, Value>, tokens: &Value| {
            let issues = closed
                .iter()
                .map(|(f, v)| (f.clone(), v.as_array().unwrap().clone()))
                .collect();
            let read: BTreeMap<String, _> = lines
                .iter()
                .filter_map(|(f, v)| Some((f.clone(), history_lines(v.as_array()?.clone(), false))))
                .collect();
            let histories = read.iter().map(|(f, l)| (f.clone(), Some(l))).collect();
            let tokens = by_factory(tokens)
                .into_iter()
                .map(|(f, v)| {
                    (
                        f,
                        workshop_sync::read_tokens(&serde_json::from_value(v).unwrap()),
                    )
                })
                .collect();
            cards_json(&workshop_sync::cards(
                &closed_by(&issues),
                &histories,
                &tokens,
                NOW,
            ))
        };
    [
        (
            "achievements-panel.json",
            build(
                &by_factory(&f["issues"]),
                &by_factory(&f["lines"]),
                &f["tokens"],
            ),
        ),
        (
            "everything read",
            build(&full_closed(), &full_lines(), &usage["by_issue"]),
        ),
    ]
    .map(|(name, v)| (name.to_owned(), v))
    .into_iter()
    .collect()
}

fn cards_json(c: &Cards) -> Value {
    let tokens = |t: &Option<workshop_sync::Tokens>| {
        t.map(|t| json!({"input": t.input, "output": t.output}))
    };
    let card = |c: &Card| {
        json!({"factory": c.factory, "issue": c.issue, "title": c.title,
            "description": c.description, "closed_at": c.closed_at, "epic": c.epic,
            "parts": c.parts, "parts_done": c.parts_done, "hours": c.hours,
            "seconds": c.seconds, "throughput": c.throughput, "lines": c.lines,
            "parts_per_day": c.parts_per_day, "success": c.success,
            "mark": format!("{:?}", c.mark), "tokens": tokens(&c.tokens)})
    };
    let heads = c.heads.iter().map(|h| {
        json!({"factory": h.factory, "epics": h.epics, "tickets": h.tickets,
            "uncredited": h.uncredited, "hours": h.hours, "tokens": tokens(&h.tokens),
            "success": h.success, "unreadable": h.unreadable})
    });
    json!({
        "epics": c.epics.iter().map(card).collect::<Vec<_>>(),
        "tickets": c.tickets.iter().map(card).collect::<Vec<_>>(),
        "heads": heads.collect::<Vec<_>>(),
    })
}
