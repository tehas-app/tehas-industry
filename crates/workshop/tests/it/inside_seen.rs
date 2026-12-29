//! What the calls and the pages of every factory say to whom: a factory whose
//! repository somebody may not read is in none of them, by its name, by its
//! numbers or in a text of another. Every text of a factory here has the
//! factory's name in it, and each type of the board is written out whole, so
//! that a field that is new does not compile before it is looked at.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::Request;
use hyper::header::HeaderMap;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, World};
use tehas_ports::{AccountKind, Actor, Outcome, PersonKey, Site, Standing};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};
use wire::{alerts, disk, refreshes};
use workshop_auth::{Auth, Person, Sites};
use workshop_sync::obeya::ObeyaAccess;
use workshop_sync::ticket_chat::Setup;
use workshop_sync::{Act, Known};

use crate::inside::{Workshop, own_uid};
use crate::inside_calls::routes;
use crate::ports_fake::PersonSite;
use crate::ports_forward::{Hooks, PassSite};
use crate::route_snapshots::own_gets;
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF};

/// The moment the workshops of `inside.rs` are drawn at.
const NOW: i64 = 1_793_534_437;
/// A factory nobody of these tests may read.
const HIDDEN: &str = "zqmark";
/// The handle and the login of somebody who reads [`FACTORY`], of one who
/// does not, and of one a factory takes work from beside.
const READER: (&str, &str) = ("handle-of-the-reader", "person-1");
const STRANGER: (&str, &str) = ("handle-of-a-stranger", "person-2");
const WORKER: (&str, &str) = ("handle-of-a-worker", "person-3");
/// The handle of another sign-in with the login of [`READER`], of an account
/// that reads what [`STRANGER`] reads.
const NEXT: &str = "handle-of-the-next-of-the-login";
const SEEN: &str = "x-industry-seen";

struct Rig {
    w: Workshop,
    /// The code host of each factory, as a person reaches it.
    sites: BTreeMap<&'static str, PersonSite>,
    /// The session cookie of each handle's person.
    cookies: BTreeMap<&'static str, String>,
    auth: Arc<Auth>,
    /// What each code host knows.
    worlds: Vec<World>,
}

/// A workshop of three factories: [`OFF`] is public, [`FACTORY`] is read by
/// two of the three people, and [`HIDDEN`] by none.
async fn rig() -> Rig {
    let w = Workshop::bare_of(own_uid(), &[FACTORY, OFF, HIDDEN]).await;
    let app = &w.app;
    let origin = format!("https://{LANDING}");
    let auth = Auth::new(Sites {
        origin: origin.clone(),
    });
    let auth = Arc::new(
        auth.with_factories([FACTORY, OFF, HIDDEN].map(str::to_owned))
            .with_host_sites(true),
    );
    app.sign_in_with(Arc::clone(&auth));
    app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into())
            .with_factories([FACTORY, OFF, HIDDEN].map(str::to_owned)),
    );
    let mut cookies = BTreeMap::new();
    let mut people = Vec::new();
    for (handle, login) in [READER, STRANGER, WORKER] {
        let person = Person::new(login.into(), "made-up".into());
        let id = auth.session_for(person.clone(), net::now()).unwrap();
        cookies.insert(
            handle,
            format!("{}={id}", workshop_auth::cookie_names(&origin).0),
        );
        people.push((handle.to_owned(), person));
    }
    let next = Person::signed_in(READER.1.into(), "9".into(), "made-up".into(), i64::MAX);
    people.push((NEXT.to_owned(), next));
    let mut worlds = Vec::new();
    let site = |f: &'static str| {
        let world = people.iter().fold(World::new(), |world, (_, p)| {
            let world = world.with_account(&p.login, AccountKind::Person, Standing::Read);
            world.person(p.key(), p.login.as_str())
        });
        let world = if f == OFF { world } else { world.private() };
        worlds.push(world.clone());
        let reads = |by: &str| f == OFF || (f == FACTORY && ![STRANGER.0, NEXT].contains(&by));
        let kept_out = people.iter().filter(|(by, _)| !reads(by));
        let kept_out: Vec<Actor> = kept_out
            .map(|(_, p)| Actor::Person(PersonKey::new(p.key().to_owned())))
            .collect();
        // The World hides a repository from nobody signed in.
        let hooks = Hooks {
            code_host: Some(Arc::new(move |site: &dyn Site, by, c| {
                match kept_out.contains(by) {
                    true => Err(Outcome::NotFound),
                    false => site.code_host(by, c),
                }
            })),
            ..Hooks::default()
        };
        let site = PassSite::with(Arc::new(FakeSite::new(&world)), hooks);
        (f, PersonSite::new(Arc::new(site)))
    };
    let sites = BTreeMap::from([FACTORY, OFF, HIDDEN].map(site));
    app.keep_tickets(
        vec![Setup {
            factory: FACTORY.into(),
            repo: format!("acme/{FACTORY}"),
            tickets: settings::Tickets::Labels,
            markers: [WORKER.1.to_owned()].into(),
            machine: Default::default(),
        }],
        sites
            .iter()
            .map(|(f, s)| ((*f).to_owned(), s.site()))
            .collect(),
    );
    *w.people.lock().unwrap() = people.into_iter().collect();
    app.set_known(known(&[FACTORY, OFF, HIDDEN]));
    app.set_status(status(&[FACTORY, OFF, HIDDEN]));
    // The board keeps the colour of a model that is used no more.
    let mut before = usage();
    before.hours[0].model = format!("model-of-{HIDDEN}");
    before.hours[0].input = 1000;
    app.set_usage(before, NOW - 50).unwrap();
    app.set_usage(usage(), NOW - 20).unwrap();
    app.board().set_live(live(), net::now());
    let acts = [OFF, FACTORY, HIDDEN].into_iter().enumerate();
    // The hidden factory's are the newest, and more than a page shows.
    let acts = acts.flat_map(|(i, f)| (0..30).map(move |n| act((i * 30 + n) as i64, f)));
    app.board().set_activity(acts.collect(), NOW - 20);
    Rig {
        w,
        sites,
        cookies,
        auth,
        worlds,
    }
}

fn known(factories: &[&str]) -> Known {
    let repo = |f: &&str| ((*f).to_owned(), format!("acme/{f}"));
    Known {
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        repos: factories.iter().map(repo).collect(),
        endpoints: vec![settings::view::Endpoint {
            pool: "main".into(),
            url: "https://gateway.example.org/main".into(),
            models: vec!["model".into()],
        }],
    }
}

/// A text about `f`. Those of [`OFF`] name no other; those of the others name
/// [`HIDDEN`].
fn text(f: &str, field: &str) -> String {
    match f {
        OFF => format!("the {field} of {f}"),
        _ => format!("the {field} of {f}, after acme/{HIDDEN}#7"),
    }
}

fn row(f: &str) -> wire::Factory {
    let text = |field: &str| text(f, field);
    wire::Factory {
        name: f.to_owned(),
        priority: "high".to_owned(),
        tag: "v1.0.0".to_owned(),
        installed: Some("v1.0.0".to_owned()),
        running: 2,
        cycles: Some(1),
        plan: Some(true),
        why: Some(text("why")),
        held: 5,
        passed_over: false,
        waiting: Some(3),
        stuck: true,
        stuck_for: 4000,
        blockers: vec![text("blocker")],
        problem: Some(text("problem")),
        limit_at: Some(NOW + 60),
        hold: Some(wire::Hold {
            since: "2026-11-01T12:00:00Z".to_owned(),
            by: format!("person-of-{HIDDEN}"),
            reason: Some(text("hold")),
            stopped: false,
        }),
        analytics: Some(format!("https://{HIDDEN}.example.org/")),
        versions: Some(factory_api::Versions {
            platform: factory_api::PlatformVersion {
                release: Some(format!("v1-{HIDDEN}")),
                latest: Some(format!("v2-{HIDDEN}")),
                behind: Some(true),
            },
            rukas: factory_api::RukasVersion {
                version: Some(format!("v1-{HIDDEN}")),
                latest: Some(format!("v2-{HIDDEN}")),
                behind: Some(true),
            },
        }),
        alerts: vec![alerts::Alert {
            kind: alerts::Kind::Frozen,
            since: NOW - 60,
            text: text("alert"),
            link: match f {
                OFF => format!("https://github.com/acme/{OFF}/issues/7"),
                _ => "https://github.com/acme/%7Aqmark/issues/7".to_owned(),
            },
        }],
        refreshes: refreshes::Refreshes {
            asks: vec![refreshes::Ask {
                pr: 7,
                head_sha: format!("sha-{HIDDEN}"),
                since: NOW,
                at: NOW,
                outcome: refreshes::AskOutcome::Asked,
                why: Some(text("ask")),
            }],
            hold: Some(refreshes::Hold {
                text: text("refresh"),
                since: NOW,
                lasts: false,
            }),
            held: vec![refreshes::Held {
                pr: 7,
                why: text("held"),
            }],
        },
        adapter: wire::AdapterRow {
            read: wire::AdapterRead::Row,
            tag: Some(format!("v1-{HIDDEN}")),
            commit: Some(format!("commit-{HIDDEN}")),
            asset_sha256: Some(format!("sha-{HIDDEN}")),
            component_sha256: Some(format!("sha-{HIDDEN}")),
            state: Some(wire::AdapterState::Refused),
            why: Some(text("adapter")),
        },
    }
}

/// A status of `factories`, in one pool, and [`HIDDEN`] in one of its own.
fn status(factories: &[&str]) -> wire::View {
    let sample = include_str!("../../../../api/status.sample.json");
    let sample: Value = serde_json::from_str(sample).unwrap();
    let line = |f: &&str| {
        let mut record = sample["lines"][0]["record"].clone();
        record["factory"] = json!(f);
        wire::Line {
            factory: (*f).to_owned(),
            record: Some(serde_json::from_value(record).unwrap()),
            problem: Some(text(f, "line")),
        }
    };
    let part = |f: &&str| wire::Part {
        name: text(f, "part"),
        factory: Some((*f).to_owned()),
        failing_since: Some(NOW - 60),
        why: Some(text(f, "failure")),
    };
    let alert = |f: &&str| wire::Alert {
        at: NOW - 60,
        part: text(f, "part"),
        factory: Some((*f).to_owned()),
        failing: true,
        text: text(f, "failure"),
    };
    let pool = |name: &str, factories: &[&str]| wire::Pool {
        name: name.to_owned(),
        ceiling: 4,
        max_wait: 60,
        factories: factories.iter().map(|f| row(f)).collect(),
    };
    let mut pools = vec![pool("main", factories)];
    if factories.contains(&HIDDEN) {
        pools.push(pool(&format!("{HIDDEN}-pool"), &[HIDDEN]));
    }
    // Of no factory, and its text names one.
    let hosts = wire::Part {
        name: "disk".to_owned(),
        factory: None,
        failing_since: Some(NOW - 60),
        why: Some(text(HIDDEN, "failure")),
    };
    wire::View {
        api: 2,
        at: NOW,
        pools,
        liveness: factories.iter().map(part).chain([hosts]).collect(),
        alerts: factories.iter().map(alert).collect(),
        features: vec!["swap".to_owned()],
        lines: factories.iter().map(line).collect(),
        disk: Some(wire::Disk {
            host: Some("the-host".to_owned()),
            hold: disk::Hold {
                holding: true,
                why: text(HIDDEN, "disk"),
                at: Some(NOW),
                stale: false,
                fs: Some(disk::Fs {
                    source: "/dev/the-disk".to_owned(),
                    mount: "/the-mount".to_owned(),
                    total: 100,
                    free: 1,
                }),
            },
        }),
        skill_repos: vec![wire::SkillRepo {
            repo: format!("acme/{HIDDEN}"),
            commit: format!("commit-{HIDDEN}"),
            git_ref: HIDDEN.to_owned(),
            skills: vec![HIDDEN.to_owned()],
        }],
        view_lists: vec![wire::view_list::Entry {
            part: HIDDEN.to_owned(),
            views: Vec::new(),
            at: Some(NOW),
            fault: Some(text(HIDDEN, "list")),
        }],
        annexes: vec![wire::Annex {
            name: "obeya".to_owned(),
            factories: factories.iter().map(|f| (*f).to_owned()).collect(),
            release: Some("v1.0.0".to_owned()),
            reachable: Some(false),
            view_list_at: None,
            fault: Some(text(HIDDEN, "annex")),
            plugins: vec![wire::AnnexPlugin {
                name: HIDDEN.to_owned(),
                digest: HIDDEN.to_owned(),
                delivered: true,
            }],
            plugins_fault: Some(text(HIDDEN, "plugin")),
            door_fault: Some(text(HIDDEN, "door")),
        }],
        // An event is not made here: no page and no call reads one.
        events: Vec::new(),
        apis: [(HIDDEN.to_owned(), HIDDEN.to_owned())].into(),
    }
}

/// Where the use of `f` ran: [`HIDDEN`]'s in its own pool too.
fn pools(f: &str) -> Vec<String> {
    let own = (f == HIDDEN).then(|| format!("{HIDDEN}-pool"));
    ["main".to_owned()].into_iter().chain(own).collect()
}

fn each<T>(make: impl Fn(&str, String) -> T) -> Vec<T> {
    let of = |f| pools(f).into_iter().map(move |pool| (f, pool));
    let all = [FACTORY, OFF, HIDDEN].into_iter().flat_map(of);
    all.map(|(f, pool)| make(f, pool)).collect()
}

fn usage() -> wire::Answer {
    let groups = |at: &str| {
        each(|f, pool| wire::Group {
            at: at.to_owned(),
            factory: f.to_owned(),
            person: format!("person-of-{f}"),
            issue: Some(7),
            pool,
            model: "model".to_owned(),
            requests: 10,
            unknown: 1,
            input: 100,
            output: 10,
            cached: 5,
            timed: 4,
            rate_sum: 8,
        })
    };
    let flows = || {
        each(|f, pool| wire::Flow {
            factory: f.to_owned(),
            person: format!("person-of-{f}"),
            pool,
            model: "model".to_owned(),
            requests: 10,
            unknown: 1,
            input: 100,
            output: 10,
            cached: 5,
            timed: 4,
            rate_sum: 8,
        })
    };
    let issues = |f: &str| {
        let tokens = wire::IssueTokens {
            input: 100,
            output: 10,
        };
        (f.to_owned(), [(7, tokens)].into())
    };
    wire::Answer {
        at: "2026-11-01T12:00:07Z".to_owned(),
        live_at: Some("2026-11-01T12:00:05Z".to_owned()),
        behind_bytes: 0,
        in_flight: Some(flights()),
        last_5m: flows(),
        last_60m: flows(),
        minutes: groups("2026-11-01T11:59"),
        hours: groups("2026-11-01T11"),
        days: groups("2026-11-01"),
        by_issue: [FACTORY, OFF, HIDDEN].map(issues).into(),
        unreadable: 1,
        first_error: Some(text(HIDDEN, "record")),
    }
}

fn flights() -> Vec<wire::Flight> {
    each(|f, pool| wire::Flight {
        factory: f.to_owned(),
        person: format!("person-of-{f}"),
        pool,
        model: "model".to_owned(),
        requests: 3,
    })
}

fn live() -> wire::LiveLine {
    wire::LiveLine {
        at: "2026-11-01T12:00:35Z".to_owned(),
        live_at: Some("2026-11-01T12:00:35Z".to_owned()),
        in_flight: Some(flights()),
        seconds: Some(wire::UsageSeconds {
            end: "2026-11-01T12:00:35Z".to_owned(),
            rows: each(|f, pool| wire::SecondsRow {
                factory: f.to_owned(),
                person: format!("person-of-{f}"),
                pool,
                model: "model".to_owned(),
                tokens: vec![2; wire::LIVE_SECONDS],
            }),
        }),
    }
}

fn act(seq: i64, f: &str) -> Act {
    Act {
        seq,
        at: NOW - 3600 + seq,
        factory: f.to_owned(),
        issue: 7,
        verb: text(f, "verb"),
        detail: text(f, "detail"),
    }
}

/// One GET, and what came of it: all of an answer, and of a stream what came
/// in a moment.
async fn get<S>(
    stream: S,
    host: &str,
    path: &str,
    with: &[(&str, &str)],
) -> (u16, HeaderMap, String)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let io = TokioIo::new(stream);
    let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(conn);
    let mut req = Request::get(path).header("host", host);
    for (name, value) in with {
        req = req.header(*name, *value);
    }
    let req = req.body(Empty::<bytes::Bytes>::new()).unwrap();
    let mut got = tx.send_request(req).await.unwrap();
    let (status, headers) = (got.status().as_u16(), got.headers().clone());
    let mut text = Vec::new();
    let streams = headers
        .get("content-type")
        .is_some_and(|t| t.to_str().unwrap().starts_with("text/event-stream"));
    let wait = Duration::from_millis(if streams { 300 } else { 10_000 });
    let read = async {
        while let Some(frame) = got.body_mut().frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                text.extend_from_slice(&data);
            }
        }
    };
    let whole = tokio::time::timeout(wait, read).await.is_ok();
    assert!(streams || whole, "{path}");
    (status, headers, String::from_utf8_lossy(&text).into_owned())
}

impl Rig {
    /// The code hosts have said which repositories are public.
    async fn public_words(&self) {
        let ahead = [FACTORY, OFF, HIDDEN].map(str::to_owned).into_iter();
        let ahead = ahead.zip(&self.worlds).map(|(f, world)| {
            let site: Arc<dyn Site> = Arc::new(FakeSite::new(world));
            (f, site)
        });
        self.w.app.read_public_words(&ahead.collect()).await;
    }

    async fn call(&self, handle: &str, path: &str) -> (u16, HeaderMap, String) {
        let with = [("x-industry-person", handle)];
        let with = if handle.is_empty() { &with[..0] } else { &with };
        let stream = UnixStream::connect(&self.w.socket).await.unwrap();
        get(stream, "ui.sock", path, with).await
    }

    async fn json(&self, handle: &str, path: &str) -> Value {
        let (status, _, body) = self.call(handle, path).await;
        assert_eq!(status, 200, "{path}: {body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn page(&self, handle: &str, host: &str, path: &str) -> (u16, HeaderMap, String) {
        let cookie = self.cookies.get(handle).map(String::as_str);
        let with: Vec<_> = cookie.map(|c| ("cookie", c)).into_iter().collect();
        let stream = TcpStream::connect(self.w.addr).await.unwrap();
        get(stream, host, path, &with).await
    }

    async fn mark(&self, handle: &str, path: &str) -> String {
        let (status, headers, body) = self.call(handle, path).await;
        assert_eq!(status, 200, "{path}: {body}");
        headers[SEEN].to_str().unwrap().to_owned()
    }
}

/// The calls of every factory that say what they were made from.
const EVERY: [&str; 7] = [
    "/v1/status",
    "/v1/usage",
    "/v1/live",
    "/v1/known",
    "/v1/activity",
    "/v1/line",
    "/v1/annexes",
];

/// No answer to a GET has a word of a factory its reader may not read, on the
/// socket and on the workshop's own sites: every path of the router, and
/// every one of the table of the routes. `hello` is left out, which tells the
/// program its sites and names no person.
#[tokio::test]
async fn no_answer_has_a_word_of_a_factory_its_reader_may_not_read() {
    let r = rig().await;
    let mut read = 0;
    for (handle, not) in [
        (READER.0, &[HIDDEN][..]),
        (STRANGER.0, &[HIDDEN, FACTORY]),
        ("", &[HIDDEN, FACTORY]),
    ] {
        let clean = |path: &str, headers: &HeaderMap, body: &str| {
            for word in not {
                let head = headers.values().any(|v| v.to_str().unwrap().contains(word));
                assert!(!head, "{handle:?}: {word} heads {path}: {headers:?}");
                assert!(
                    !body.contains(word),
                    "{handle:?}: {word} is in {path}: {body}"
                );
            }
        };
        for (method, pattern) in routes() {
            if method != "GET" || pattern == "/v1/hello" {
                continue;
            }
            let path = pattern.replace("{f}", OFF).replace("{n}", "7");
            let (status, headers, body) = r.call(handle, &path).await;
            clean(&path, &headers, &body);
            read += u32::from(status == 200);
            if EVERY.contains(&path.as_str()) {
                assert_eq!((status, headers.contains_key(SEEN)), (200, true), "{path}");
            }
        }
        for (host, path) in own_gets() {
            let path = path.replace(FACTORY, OFF);
            let (status, headers, body) = r.page(handle, host, &path).await;
            clean(&path, &headers, &body);
            read += u32::from(status == 200);
        }
    }
    assert!(read > 60, "{read} answers");
}

/// What is left is whole: the texts of a factory that name no other, the sums
/// of the pools and of the use, and the newest of what somebody may read.
#[tokio::test]
async fn what_they_may_read_is_whole() {
    let r = rig().await;
    let status = r.json(STRANGER.0, "/v1/status").await;
    let pools = status["pools"].as_array().unwrap();
    let [pool] = &pools[..] else {
        panic!("{pools:?}");
    };
    assert_eq!(
        (&pool["name"], &pool["running"]),
        (&json!("main"), &json!(6))
    );
    let row = &pool["factories"][0];
    assert_eq!(row["name"], OFF);
    assert_eq!(row["why"], text(OFF, "why"));
    assert_eq!(row["blockers"], json!([text(OFF, "blocker")]));
    assert_eq!(row["problem"], text(OFF, "problem"));
    assert_eq!(row["alerts"][0]["text"], text(OFF, "alert"));
    assert_eq!(status["lines"].as_array().unwrap().len(), 1);
    // The part of the host stays, with a text for the one that names another.
    let parts = status["liveness"].as_array().unwrap();
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert_eq!(parts[0]["why"], text(OFF, "failure"));
    assert_eq!(parts[1]["why"], "Not shown here.");

    // The reader's row stays too, and its texts name another.
    let status = r.json(READER.0, "/v1/status").await;
    let row = &status["pools"][0]["factories"][0];
    assert_eq!(
        (&row["name"], &row["why"]),
        (&json!(FACTORY), &json!("Not shown here."))
    );
    assert_eq!(row["alerts"][0]["link"], "");

    let sum = |rows: &Value, key: &str| -> u64 {
        let rows = rows.as_array().unwrap().iter();
        rows.map(|r| r[key].as_u64().unwrap()).sum()
    };
    let got = r.json(STRANGER.0, "/v1/usage").await;
    let whole = serde_json::to_value(usage()).unwrap();
    for part in ["last_5m", "last_60m", "minutes", "hours", "days"] {
        for key in [
            "requests", "unknown", "input", "output", "cached", "timed", "rate_sum",
        ] {
            assert_eq!(sum(&got[part], key), sum(&whole[part], key), "{part} {key}");
        }
        // Their own row, and those of the others in each pool as one.
        let rows = got[part].as_array().unwrap();
        assert_eq!(rows.len(), 3, "{part}: {rows:?}");
        let others = rows.iter().filter(|r| r["factory"] == "");
        let others: Vec<_> = others
            .map(|r| (&r["pool"], &r["person"], &r["requests"]))
            .collect();
        // A total names nobody, and says that it is people's local work.
        let nobody = json!("others");
        let want = [
            (&json!("main"), &nobody, &json!(20)),
            (&json!(""), &nobody, &json!(10)),
        ];
        assert_eq!(others, want, "{part}");
        // The local work of a factory's own people names them to its readers.
        let own = rows.iter().find(|r| r["factory"] == OFF);
        let person = format!("person-of-{OFF}");
        assert_eq!(own.expect("their own row")["person"], person, "{part}");
        assert!(
            rows.iter()
                .all(|r| r["factory"] == OFF || r["issue"].is_null())
        );
    }
    assert_eq!(
        sum(&got["in_flight"], "requests"),
        sum(&whole["in_flight"], "requests")
    );
    assert_eq!(
        got["by_issue"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        [OFF]
    );

    let acts = r.json(STRANGER.0, "/v1/activity").await;
    let acts = acts.as_array().unwrap();
    assert!(acts.len() >= 20, "{acts:?}");
    assert!(acts.iter().all(|a| a["factory"] == OFF));
    let known = r.json(STRANGER.0, "/v1/known").await;
    assert_eq!(known["factories"], json!([OFF]));
    let annexes = r.json("", "/v1/annexes").await;
    assert_eq!(
        annexes["annexes"].as_array().unwrap().len(),
        0,
        "none is registered"
    );
    let tabs = r.json(STRANGER.0, "/v1/factories").await;
    assert_eq!(
        (tabs.as_array().unwrap().len(), &tabs[0]["name"]),
        (1, &json!(OFF))
    );
}

/// The colours are of the models that stand in the very answer, each with the
/// number the board keeps for it: nobody is told of a model that is gone.
#[tokio::test]
async fn the_colours_name_the_models_of_the_answer_alone() {
    let r = rig().await;
    let gone = format!("model-of-{HIDDEN}");
    let kept = r.w.store.colours().unwrap();
    assert_eq!(
        (kept[0].as_deref(), kept[1].as_deref()),
        (Some(&*gone), Some("model"))
    );
    for handle in ["", STRANGER.0, READER.0, WORKER.0] {
        let got = r.json(handle, "/v1/usage").await;
        assert_eq!(got["colours"], json!({"model": 2}), "{handle}");
        assert!(!got.to_string().contains(&gone), "{handle}: {got}");
    }
    // One that only the line of seconds has is in the answer too.
    let mut line = live();
    line.in_flight.as_mut().unwrap()[0].model = gone.clone();
    r.w.app.board().set_live(line, net::now());
    let got = r.json(READER.0, "/v1/usage").await;
    assert_eq!(got["colours"], json!({"model": 2, &*gone: 1}));

    // So is one that stands in a single row of the answer, whichever part has it.
    type Put = for<'a> fn(&'a mut wire::Answer, &'a mut wire::LiveLine) -> &'a mut String;
    let places: [(&str, Put); 7] = [
        ("last_5m", |u, _| &mut u.last_5m[0].model),
        ("last_60m", |u, _| &mut u.last_60m[0].model),
        ("minutes", |u, _| &mut u.minutes[0].model),
        ("hours", |u, _| &mut u.hours[0].model),
        ("days", |u, _| &mut u.days[0].model),
        ("in_flight", |u, _| {
            &mut u.in_flight.as_mut().unwrap()[0].model
        }),
        ("seconds", |_, l| {
            &mut l.seconds.as_mut().unwrap().rows[0].model
        }),
    ];
    for (n, (place, model)) in places.into_iter().enumerate() {
        let (mut read, mut line) = (usage(), live());
        model(&mut read, &mut line).clone_from(&gone);
        r.w.app.set_usage(read, NOW - 19 + n as i64).unwrap();
        r.w.app.board().set_live(line, net::now());
        let got = r.json(READER.0, "/v1/usage").await;
        assert_eq!(got["colours"], json!({"model": 2, &*gone: 1}), "{place}");
    }

    // More models than there are colours.
    let mut many = usage();
    let row = many.hours[0].clone();
    many.hours.extend((0..9).map(|n| wire::Group {
        model: format!("model-{n}"),
        input: 1000 - n,
        ..row.clone()
    }));
    r.w.app.set_usage(many, NOW - 10).unwrap();
    let got = r.json(READER.0, "/v1/usage").await;
    let colours = got["colours"].as_object().unwrap();
    let mut numbers: Vec<_> = colours.values().map(|n| n.as_u64().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6], "{colours:?}");
}

/// The endpoints, the host and its disk are for somebody a factory takes work
/// from. That the disk guard holds is everybody's to know.
#[tokio::test]
async fn the_host_s_own_is_for_those_who_work_here() {
    let r = rig().await;
    for (handle, works) in [("", false), (READER.0, false), (WORKER.0, true)] {
        let status = r.json(handle, "/v1/status").await;
        assert_eq!(status["hold"], true, "{handle:?}");
        assert_eq!(status["disk"].is_object(), works, "{handle:?}: {status}");
        let known = r.json(handle, "/v1/known").await;
        assert_eq!(
            known["endpoints"] != json!([]),
            works,
            "{handle:?}: {known}"
        );
        if handle.is_empty() {
            continue;
        }
        let (_, _, page) = r.page(handle, LANDING, "/").await;
        for word in ["the-host", "/the-mount", "https://gateway.example.org/main"] {
            assert_eq!(page.contains(word), works, "{handle:?}: {word}: {page}");
        }
        assert!(page.contains("The disk guard is on"), "{handle:?}: {page}");
    }
    let mut free = status(&[FACTORY, OFF, HIDDEN]);
    free.disk.as_mut().unwrap().hold.holding = false;
    r.w.app.set_status(free);
    let status = r.json(READER.0, "/v1/status").await;
    assert_eq!(status.get("hold"), None, "{status}");
}

/// The header says nothing of a factory that is not in the set: it is the
/// same when one comes and when it goes, and each set has its own.
#[tokio::test]
async fn the_mark_is_of_what_they_may_read_alone() {
    let r = rig().await;
    r.public_words().await;
    let mut marks = Vec::new();
    for (handle, _) in [READER, STRANGER, ("", "")] {
        let want = r.mark(handle, "/v1/status").await;
        let (word, digits) = want.split_once(' ').unwrap();
        assert_eq!((word, digits.len()), ("whole", 16), "{want}");
        for path in EVERY {
            assert_eq!(r.mark(handle, path).await, want, "{handle:?} {path}");
        }
        for factories in [&[FACTORY, OFF][..], &[FACTORY, OFF, HIDDEN]] {
            r.w.app.set_known(known(factories));
            r.w.app.set_status(status(factories));
            assert_eq!(r.mark(handle, "/v1/status").await, want, "{handle:?}");
        }
        marks.push(want);
    }
    assert_ne!(marks[0], marks[1]);
    // What a stranger reads is what anybody does.
    assert_eq!(marks[1], marks[2]);
    r.w.app.set_known(known(&[FACTORY]));
    assert_ne!(r.mark(STRANGER.0, "/v1/status").await, marks[1]);
}

/// However often the board is asked for at once, each person's right to each
/// factory is asked for once while its word is kept, also when no word came.
#[tokio::test]
async fn each_right_is_asked_for_once() {
    let r = rig().await;
    r.sites[HIDDEN].facts_fail(Some(Fault::Timeout.outcome()));
    for (round, (handle, _)) in (1..).zip([READER, STRANGER]) {
        for _ in 0..2 {
            let ((status, _, _), a, b, c, d) = tokio::join!(
                r.page(handle, LANDING, "/"),
                r.mark(handle, "/v1/status"),
                r.mark(handle, "/v1/known"),
                r.mark(handle, "/v1/activity"),
                r.mark(handle, "/v1/factories"),
            );
            assert_eq!(status, 200);
            for mark in [a, b, c, d] {
                assert!(mark.starts_with("waiting "), "{mark}");
            }
        }
        for (f, site) in &r.sites {
            assert_eq!(site.facts_asked(), round, "{f}");
        }
    }
}

/// While a word is missing the page says so and comes again by itself, and
/// what is known is on it.
#[tokio::test]
async fn a_page_says_that_a_word_is_missing() {
    let r = rig().await;
    let wait = r.sites[FACTORY].hold();
    let says = "Industry is still finding out which factories you may read. \
                What is missing comes by itself.";
    let all = r.sites[OFF].hold();
    let (_, _, page) = r.page(READER.0, LANDING, "/").await;
    assert!(page.contains(says), "{page}");
    assert!(!page.contains("No pools") && !page.contains(OFF), "{page}");
    drop(all);
    let (_, headers, page) = r.page(READER.0, LANDING, "/").await;
    assert!(page.contains(says), "{page}");
    // The page's script looks again by itself.
    assert!(page.contains("class=\"shell-few\""), "{page}");
    assert!(!headers.contains_key("refresh"), "{headers:?}");
    assert!(page.contains(OFF) && !page.contains(FACTORY), "{page}");
    drop(wait);
    let whole = async {
        while !r.mark(READER.0, "/v1/status").await.starts_with("whole ") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), whole)
        .await
        .unwrap();
    let (_, headers, page) = r.page(READER.0, LANDING, "/").await;
    assert!(!page.contains(says) && page.contains(FACTORY), "{page}");
    assert!(!headers.contains_key("refresh"), "{headers:?}");
}

/// A session of the web that began while a page's question was under way is not
/// ended by its refusal, nor by the pages that come after it.
#[tokio::test]
async fn a_session_newer_than_a_refused_question_stays() {
    let mut r = rig().await;
    let site = &r.sites[FACTORY];
    let wait = site.hold();
    let page = r.page(READER.0, LANDING, "/").await;
    assert_eq!(page.0, 200, "{}", page.2);
    let newer = Person::new(READER.1.into(), "made-up".into());
    for world in &r.worlds {
        let _ = world.clone().person(newer.key(), READER.1);
    }
    let newer = r.auth.session_for(newer, net::now()).unwrap();
    let name = workshop_auth::cookie_names(&format!("https://{LANDING}")).0;
    let newer = format!("{name}={newer}");
    let lives = |cookie: &str| {
        let origin = format!("https://{LANDING}");
        let person = r.auth.person_at(&origin, Some(cookie), net::now());
        person.is_some()
    };
    let before = &r.cookies[READER.0];
    assert!(lives(before) && lives(&newer));
    site.facts_fail(Some(Outcome::SignedOut));
    drop(wait);
    let ended = async {
        while lives(before) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), ended)
        .await
        .unwrap();
    assert!(lives(&newer));
    // Its pages, drawn at once with a token that is good, are whole.
    site.facts_fail(None);
    r.cookies.insert(READER.0, newer.clone());
    let (status, _, page) = r.page(READER.0, LANDING, "/").await;
    assert_eq!(status, 200, "{page}");
    assert!(
        page.contains(FACTORY) && !page.contains("class=\"shell-few\""),
        "{page}"
    );
    let origin = format!("https://{LANDING}");
    let person = r.auth.person_at(&origin, Some(&newer), net::now());
    assert!(person.is_some());
}

/// The factory's app asks the last question about a person. When the code host
/// refuses the app, that factory could not be found out: the person stays signed
/// in, and reads their other one.
#[tokio::test]
async fn a_refused_app_says_nothing_of_the_person() {
    let r = rig().await;
    let origin = format!("https://{LANDING}");
    for refused in [Outcome::SignedOut, Outcome::Forbidden] {
        r.sites[FACTORY].standing_fails(Some(refused.clone()));
        for _ in 0..2 {
            let mark = r.mark(READER.0, "/v1/status").await;
            assert!(mark.starts_with("waiting "), "{refused:?}: {mark}");
            let path = format!("/v1/people/reads/{FACTORY}");
            let (status, _, said) = r.call(READER.0, &path).await;
            assert_eq!((status, said.as_str()), (200, r#"{"reads":"unsure"}"#));
            let (status, _, page) = r.page(READER.0, LANDING, "/").await;
            assert_eq!(status, 200, "{refused:?}");
            assert!(page.contains("class=\"shell-few\""), "{refused:?}: {page}");
            assert!(page.contains(OFF) && !page.contains(FACTORY), "{page}");
            let path = format!("/factory/{FACTORY}");
            let (status, _, page) = r.page(READER.0, LANDING, &path).await;
            assert_eq!(status, 502, "{refused:?}: {page}");
        }
        let cookie = &r.cookies[READER.0];
        let person = r.auth.person_at(&origin, Some(cookie), net::now());
        assert!(person.is_some(), "{refused:?}");
    }
}

/// The live lines of one factory end with its reader's sign-in, and with their
/// right to read it: here it is known by no repository any more, and they are
/// not on its own list of people.
#[tokio::test]
async fn the_stream_of_a_factory_ends_with_the_right_to_read_it() {
    for signs_out in [true, false] {
        let r = rig().await;
        let stream = UnixStream::connect(&r.w.socket).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::get(format!("/v1/live?factory={FACTORY}")).header("host", "ui.sock");
        let req = req.header("x-industry-person", READER.0);
        let req = req.body(Empty::<bytes::Bytes>::new()).unwrap();
        let mut got = tx.send_request(req).await.unwrap();
        assert_eq!(got.status(), 200);
        let first = tokio::time::timeout(Duration::from_secs(5), got.body_mut().frame()).await;
        assert!(first.is_ok_and(|frame| frame.is_some()), "it is open");
        if signs_out {
            r.w.people.lock().unwrap().remove(READER.0);
        } else {
            let mut known = known(&[FACTORY, OFF, HIDDEN]);
            known.repos.remove(FACTORY);
            r.w.app.set_known(known);
        }
        let over = async { while got.body_mut().frame().await.is_some() {} };
        let over = tokio::time::timeout(Duration::from_secs(10), over).await;
        assert!(over.is_ok(), "signs out: {signs_out}");
    }
}

/// What is drawn for one sign-in is that sign-in's alone, also where another
/// has the same login: here one that reads [`FACTORY`], and one of another
/// account that does not.
#[tokio::test]
async fn each_sign_in_of_a_login_is_drawn_its_own_answer() {
    let r = rig().await;
    let live = format!("/v1/live?factory={FACTORY}");
    let reads = format!("/v1/people/reads/{FACTORY}");
    for _ in 0..2 {
        for (handle, theirs) in [(READER.0, true), (NEXT, false)] {
            for path in EVERY.into_iter().chain(["/v1/factories"]) {
                let (status, _, body) = r.call(handle, path).await;
                assert_eq!(status, 200, "{handle}: {path}: {body}");
                if path == "/v1/annexes" {
                    continue; // None is registered here.
                }
                assert_eq!(body.contains(FACTORY), theirs, "{handle}: {path}: {body}");
                assert!(body.contains(OFF), "{handle}: {path}: {body}");
            }
            let (status, _, body) = r.call(handle, &live).await;
            assert_eq!(status, if theirs { 200 } else { 404 }, "{handle}: {body}");
            let (_, _, body) = r.call(handle, &reads).await;
            assert_eq!(body.contains("yes"), theirs, "{handle}: {body}");
        }
    }
}

/// The stream of every factory says first what it is drawn from, and again
/// when that changes, before the rows that are new; it ends with the sign-in.
#[tokio::test]
async fn the_stream_says_what_it_is_drawn_from() {
    let r = rig().await;
    let wait = r.sites[FACTORY].hold();
    let stream = UnixStream::connect(&r.w.socket).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let req = Request::get("/v1/live").header("host", "ui.sock");
    let req = req.header("x-industry-person", READER.0);
    let req = req.body(Empty::<bytes::Bytes>::new()).unwrap();
    let mut got = tx.send_request(req).await.unwrap();
    let head = got.headers()[SEEN].to_str().unwrap().to_owned();
    let mut held = String::new();
    // The next event as its name and its data; None at the end.
    let mut next = async || loop {
        if let Some((block, rest)) = held.split_once("\n\n") {
            let (block, rest) = (block.to_owned(), rest.to_owned());
            held = rest;
            assert!(!block.contains("id:"), "{block}");
            if let Some(rest) = block.strip_prefix("event: ") {
                let (name, data) = rest.split_once("\ndata: ").unwrap();
                return Some((
                    name.to_owned(),
                    serde_json::from_str::<Value>(data).unwrap(),
                ));
            }
            continue;
        }
        let frame = tokio::time::timeout(Duration::from_secs(20), got.body_mut().frame());
        let data = frame.await.expect("in time")?.unwrap().into_data().unwrap();
        held.push_str(std::str::from_utf8(&data).unwrap());
    };
    let names = |line: &Value| line.to_string().contains(FACTORY);
    let (name, first) = next().await.unwrap();
    assert_eq!((name.as_str(), &first), ("seen", &json!({ "seen": head })));
    assert!(head.starts_with("waiting "), "{head}");
    let (name, line) = next().await.unwrap();
    assert!(name == "second" && !names(&line), "{name}: {line}");
    drop(wait);
    let mut line = Value::Null;
    while line["seen"].is_null() {
        r.w.app.board().set_live(live(), net::now());
        let (_, data) = next().await.unwrap();
        assert!(!names(&data), "{data}");
        line = data;
    }
    assert!(
        line["seen"].as_str().unwrap().starts_with("whole "),
        "{line}"
    );
    r.w.app.board().set_live(live(), net::now());
    let (name, line) = next().await.unwrap();
    assert!(name == "second" && names(&line), "{name}: {line}");
    r.w.people.lock().unwrap().remove(READER.0);
    let over = async { while next().await.is_some() {} };
    tokio::time::timeout(Duration::from_secs(10), over)
        .await
        .expect("the stream ends with the sign-in");
}
