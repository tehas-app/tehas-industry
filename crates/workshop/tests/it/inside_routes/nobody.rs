//! What somebody not signed in is told of a factory: no person, and no
//! sentence that somebody wrote or that a program said of a failure. Every
//! place such a word stands in holds one of its own. Every route of the
//! Interface's table, asked of the workshop and of the program, every call of
//! the program's socket and every address of a factory's own site is asked for
//! by nobody and by somebody who may read the factory, of the same workshop.
//! The second finds each word, so that each is one that could be told.

use std::collections::BTreeMap;

use http_body_util::Empty;
use serde_json::{Value, json};
use tehas_ports::{Outcome, Passing, Sent};
use tokio::net::UnixStream;
use workshop_sync::Act;

use super::*;
use crate::inside_calls;
use crate::inside_public::send;
use crate::inside_reads::READER;

/// What every word begins with.
const WORD: &str = "who-";
/// The words that stand in the board and that no answer has, whoever asks. Who
/// holds a factory and why stands on no page and in no call either: `industry
/// status` alone says it, so nothing here asks for it.
const TOLD_TO_NONE: [&str; 4] = [
    "who-analytics",
    "who-first-error",
    "who-status-alert",
    "who-plugins-fault",
];

/// A sentence with the four ways a person is named in: the login, the name,
/// the mail address and the picture's.
fn sentence(at: &str) -> String {
    format!(
        "{WORD}{at}-login ({WORD}{at}-name, {WORD}{at}-mail@example.org, \
         https://avatars.example.org/{WORD}{at}-face)"
    )
}

/// The words of `text`.
fn words(text: &str) -> BTreeSet<String> {
    let text = text.to_lowercase();
    let part = |c: &char| c.is_ascii_alphanumeric() || *c == '-';
    let starts = text.match_indices(WORD);
    starts
        .map(|(at, _)| text[at..].chars().take_while(part).collect())
        .collect()
}

/// Puts a word wherever a person or a sentence can stand on the board, and
/// gives all of them, the milestones' where they were read. The titles that are
/// at the code host are not among them.
fn fill(both: &Both, milestones: bool) -> BTreeSet<String> {
    let app = &both.r.w.app;
    let mut all = BTreeSet::new();
    let mut said = |at: &str| {
        let text = sentence(at);
        all.extend(words(&text));
        text
    };
    let mut status: Value = serde_json::to_value(app.board().status().unwrap()).unwrap();
    let f = &mut status["pools"][0]["factories"][0];
    assert_eq!(f["name"], FACTORY);
    f["problem"] = json!(said("problem"));
    f["blockers"] = json!([said("blocker")]);
    f["alerts"] = json!([{
        "kind": "paused",
        "since": 1,
        "text": format!("Takes no new work: {}.", said("pause")),
        "link": format!("https://github.com/{REPO}?q={}", said("link")),
    }]);
    f["analytics"] = json!("who-analytics");
    status["alerts"] = json!([
        {"at": 1, "part": "gateway", "factory": FACTORY, "failing": true, "text": "who-status-alert"}
    ]);
    status["liveness"] = json!([
        {"name": "session", "factory": FACTORY, "failing_since": 1, "why": said("liveness")}
    ]);
    status["lines"] = json!([
        {"factory": FACTORY, "record": null, "problem": said("record")}
    ]);
    status["annexes"] = json!([{
        "name": "obeya", "factories": [FACTORY], "release": null, "reachable": false,
        "view_list_at": null, "fault": said("fault"), "plugins": [],
        "plugins_fault": "who-plugins-fault", "door_fault": null,
    }]);
    app.set_status(serde_json::from_value(status).unwrap());

    let act = Act {
        seq: 1,
        at: NOW - 90,
        factory: FACTORY.to_owned(),
        issue: 9,
        verb: said("verb"),
        detail: said("detail"),
    };
    app.board().set_activity(vec![act], NOW - 40);

    let used = std::fs::read_to_string("tests/fixtures/usage.json").unwrap();
    let mut used: Value = serde_json::from_str(&used).unwrap();
    let mut name = |at: &str| {
        let name = format!("{WORD}{at}");
        all.insert(name.clone());
        name
    };
    for part in [
        "in_flight",
        "last_5m",
        "last_60m",
        "minutes",
        "hours",
        "days",
    ] {
        let from = if part == "minutes" { "hours" } else { part };
        let mut row = used[from][0].clone();
        row["factory"] = json!(FACTORY);
        row["person"] = json!(name(&format!("used-{}", part.replace('_', "-"))));
        if part == "minutes" {
            row["at"] = json!("2026-11-01T11:59");
        }
        used[part].as_array_mut().unwrap().push(row);
    }
    used["first_error"] = json!("who-first-error");
    let used = serde_json::from_value(used).unwrap();
    app.set_usage(used, NOW - 20).unwrap();

    let end = "2026-11-01T12:00:35Z";
    let row = |person: String| json!({"factory": FACTORY, "person": person, "pool": "main", "model": "small"});
    let (mut flight, mut seconds) = (row(name("live-flight")), row(name("live-seconds")));
    flight["requests"] = json!(2);
    seconds["tokens"] = json!(vec![7; wire::LIVE_SECONDS]);
    let line = json!({"at": end, "live_at": end, "in_flight": [flight],
        "seconds": {"end": end, "rows": [seconds]}});
    let line = serde_json::from_value(line).unwrap();
    app.board().set_live(line, net::now());

    if !milestones {
        return all;
    }
    let mut view = crate::web::milestone_view(true);
    view.current.as_mut().unwrap().title = format!("0.9 {TITLE}");
    let pending = json!({
        "version": "0.9.2", "kind": "patch", "pull": 12, "pressed_by": name("pressed"),
        "pressed_at": 1, "holds": [3], "head": "abc",
        "url": format!("https://github.com/{REPO}/pull/12"),
    });
    view.pending = Some(serde_json::from_value(pending).unwrap());
    app.milestones_read(FACTORY, Ok(view));
    all
}

/// What stands at the code host for all to read, where the repository is
/// public.
const TITLE: &str = "at-the-code-host";

/// Everything `answer` says, for a stream that of its first second.
async fn whole(answer: hyper::Response<hyper::body::Incoming>) -> (u16, String) {
    let status = answer.status().as_u16();
    let mut out = format!("{:?}\n", answer.headers());
    let mut body = answer.into_body();
    let end = tokio::time::Instant::now() + Duration::from_secs(1);
    let stream = out.contains("text/event-stream");
    loop {
        let next = body.frame();
        let next = match stream {
            true => tokio::time::timeout_at(end, next).await.ok().flatten(),
            false => next.await,
        };
        let Some(Ok(frame)) = next else { break };
        if let Some(data) = frame.data_ref() {
            out.push_str(&String::from_utf8_lossy(data));
        }
    }
    (status, out)
}

/// An answer, and where from.
struct Said {
    at: String,
    status: u16,
    text: String,
    /// Whether the table says that anybody may ask for it, of a public
    /// repository.
    follows: bool,
}

impl Said {
    /// Whether it is a part of a public factory's pages that anybody is shown. What the
    /// factory holds for a person is for its labellers.
    fn is_for_anybody(&self) -> bool {
        self.follows && self.at.contains("/factory/") && !self.at.ends_with("/held.json")
    }
}

/// The paths of a factory's own site, off the workshop's router.
fn own_site() -> Vec<String> {
    let source = include_str!("../../../src/web.rs");
    let paths = source.split(".route(\"/host/").skip(1);
    let paths = paths.map(|rest| rest.split_once('"').unwrap().0);
    paths
        .map(|rest| format!("/host/{}", rest.replace("{n}", "9")))
        .collect()
}

/// Every answer to nobody, or to somebody signed in who may read the factory.
/// They are asked for nothing but reads, as a press would change the rest.
async fn all_of(both: &Both, signed_in: bool) -> Vec<Said> {
    let mut all = Vec::new();
    let doors = [(0, "workshop"), (1, "program")];
    for site in Site::ALL {
        let cookies = match signed_in {
            true => both.sessions_of(site, FACTORY).await,
            false => [None, None],
        };
        let at = host(site, FACTORY);
        let origin = format!("https://{at}");
        for route in core_routes(site) {
            let (method, mut path) = request_of(&route, FACTORY);
            if route.handler == Handler::AuthSignout || (signed_in && method != "GET") {
                continue;
            }
            if route.handler == Handler::Events {
                path.push_str("?viewer=w0123456789abcdef01234567");
            }
            for (n, door) in doors {
                let mut with = vec![
                    ("origin", origin.as_str()),
                    ("content-type", "application/json"),
                    ("x-viewer", "w0123456789abcdef01234567"),
                ];
                with.extend(cookies[n].as_deref().map(|c| ("cookie", c)));
                let body = if method == "POST" { "{}" } else { "" };
                let stream = TcpStream::connect(both.addrs()[n]).await.unwrap();
                let ask = (method, at.as_str(), path.as_str());
                let got = send(stream, ask, &with, Full::new(Bytes::from(body))).await;
                let (status, text) = whole(got).await;
                all.push(Said {
                    at: format!("{door}: {method} {at}{path}"),
                    status,
                    text,
                    follows: route.follows_repository(),
                });
            }
        }
    }
    for path in own_site() {
        let at = format!("{FACTORY}.example.org");
        for (n, door) in doors {
            let stream = TcpStream::connect(both.addrs()[n]).await.unwrap();
            let got = send(stream, ("GET", &at, &path), &[], Empty::<Bytes>::new()).await;
            let (status, text) = whole(got).await;
            all.push(Said {
                at: format!("{door}: GET {at}{path}"),
                status,
                text,
                follows: false,
            });
        }
    }
    let calls = inside_calls::routes().into_iter();
    let calls = calls.filter(|(method, _)| method == "GET" || method == "ANY");
    let mut paths: Vec<String> = calls.map(|(_, path)| path).collect();
    paths.push("/v1/live?factory={f}".to_owned());
    for path in paths {
        let path = path.replace("{f}", FACTORY).replace("{n}", "9");
        let path = path.replace("{*rest}", "health");
        let mut with = vec![("x-industry-viewer", "w0123456789abcdef01234567")];
        if signed_in {
            with.push(("x-industry-person", READER));
        }
        let stream = UnixStream::connect(&both.r.w.socket).await.unwrap();
        let got = send(
            stream,
            ("GET", "ui.sock", &path),
            &with,
            Empty::<Bytes>::new(),
        )
        .await;
        let (status, text) = whole(got).await;
        all.push(Said {
            at: format!("socket: GET {path}"),
            status,
            text,
            follows: false,
        });
    }
    all
}

/// Where each word was found.
fn found(all: &[Said]) -> BTreeMap<String, Vec<&str>> {
    let mut out: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for said in all {
        for word in words(&said.text) {
            out.entry(word).or_default().push(&said.at);
        }
    }
    out
}

fn with<'a>(all: &'a [Said], text: &str) -> Vec<&'a str> {
    let has = all.iter().filter(|said| said.text.contains(text));
    has.map(|said| said.at.as_str()).collect()
}

/// What nobody is told, that it holds none of `planted`, and that each of these
/// is told to who is signed in.
async fn alone(both: &Both, planted: &BTreeSet<String>) -> Vec<Said> {
    let theirs = found(&all_of(both, true).await).into_keys().collect();
    assert_eq!(
        *planted, theirs,
        "a word nobody could be told proves nothing"
    );
    let nobodys = all_of(both, false).await;
    // What is said in a chat is the chat's, and who may read one is asked by
    // the laws of the chat. The board's news stand among its lines.
    let (chats, rest): (Vec<Said>, Vec<Said>) = nobodys
        .into_iter()
        .partition(|said| said.at.ends_with("/lines"));
    assert_eq!(chats.len(), 3);
    assert_eq!(found(&rest), BTreeMap::new());
    rest
}

async fn the_words_reach_who_is_signed_in_alone(public: bool) {
    let who = if public { Who::Visitor } else { Who::Nobody };
    let both = Both::of(who).await;
    let planted = fill(&both, true);
    assert!(TOLD_TO_NONE.iter().all(|word| !planted.contains(*word)));
    let nobodys = alone(&both, &planted).await;
    let titles = with(&nobodys, TITLE);
    assert_eq!(titles.len(), if public { 6 } else { 0 }, "{titles:?}");
    for said in &nobodys {
        if public && said.is_for_anybody() {
            assert_eq!(said.status, 200, "{}", said.at);
        }
    }
    both.program.stop().await;

    // The same before the milestones are read, and where they did not read.
    let both = Both::at(who, State::MilestonesUnread).await;
    no_view(&all_of(&both, false).await, public);
    let mut planted = fill(&both, false);
    let why = sentence("unread");
    planted.extend(words(&why));
    both.r.w.app.milestones_read(FACTORY, Err(why));
    no_view(&alone(&both, &planted).await, public);
    both.program.stop().await;
}

/// The workshop, the program and the socket each say the same where there is no
/// view, whether it was not read yet or did not read.
fn no_view(nobodys: &[Said], public: bool) {
    let said = "There are no milestones to show now. They are read every few minutes.";
    let told = with(nobodys, said);
    assert_eq!(told.len(), if public { 3 } else { 0 }, "{told:?}");
}

/// The shapes of a factory's pages that the workshop itself opens to nobody, as
/// `page_factory` writes them: `*` is any name, and `**` at the end is all that
/// stands under it.
fn opened() -> Vec<(Site, Vec<String>)> {
    let source = include_str!("../../../src/web/reader.rs");
    let (_, body) = source.split_once("fn page_factory(").unwrap();
    let (body, _) = body.split_once("\n}\n").unwrap();
    let (_, body) = body.split_once("match site {").unwrap();
    let mut out = Vec::new();
    let mut sites = Vec::new();
    for of_a_site in body.split("Site::").skip(1) {
        let (name, arms) = of_a_site.split_once(" => match parts {").unwrap();
        let site = match name {
            "Industry" => Site::Landing,
            "Chat" => Site::Chat,
            "Host(f)" => Site::Host,
            other => panic!("this test knows no site {other}"),
        };
        sites.push(name);
        let (arms, _) = arms.split_once("_ => None").unwrap();
        // What a shape gives is a call or a field, and has no bracket.
        for shape in arms.split('[').skip(1) {
            let (shape, _) = shape.split_once(']').unwrap();
            let mut all = vec![Vec::new()];
            let parts = shape.split(',').map(str::trim);
            for part in parts.filter(|part| !part.is_empty()) {
                let names: Vec<String> = match part {
                    ".." => vec!["**".to_owned()],
                    one if !one.contains('"') => vec!["*".to_owned()],
                    names => {
                        let names = names.split('|').map(|name| name.trim());
                        names.map(|name| name.replace('"', "")).collect()
                    }
                };
                let longer = |so_far: &Vec<String>| {
                    let longer = |name| [&so_far[..], &[name]].concat();
                    names.iter().cloned().map(longer).collect::<Vec<_>>()
                };
                all = all.iter().flat_map(longer).collect();
            }
            out.extend(all.into_iter().map(|parts| (site, parts)));
        }
    }
    assert_eq!(sites, ["Industry", "Chat", "Host(f)"]);
    out
}

/// What nobody is told is asked by the Interface's table, so a page of a factory
/// that the workshop opens to nobody and the table does not have would be asked
/// by no test here.
#[test]
fn every_page_the_workshop_opens_to_nobody_is_in_the_table() {
    let opened = opened();
    assert!(opened.len() > 12, "{opened:?}");
    for (site, shape) in opened {
        let routes = core_routes(site).into_iter();
        let shown = routes.filter(Route::follows_repository).map(|route| {
            let path = route.registration.prefix.as_str().to_owned();
            let part = |part: &str| match part.starts_with('{') {
                true => "*".to_owned(),
                false => part.to_owned(),
            };
            path.trim_start_matches('/').split('/').map(part).collect()
        });
        let shown: Vec<Vec<String>> = shown.collect();
        let is = match shape.split_last() {
            Some((last, under)) if last == "**" => shown.iter().any(|s| s.starts_with(under)),
            _ => shown.contains(&shape),
        };
        assert!(is, "the table has no {site:?} {shape:?}");
    }
}

#[tokio::test]
async fn nobody_is_told_of_a_person_where_the_repository_is_public() {
    the_words_reach_who_is_signed_in_alone(true).await;
}

#[tokio::test]
async fn nobody_is_told_of_a_person_where_the_repository_is_private() {
    the_words_reach_who_is_signed_in_alone(false).await;
}

/// Whom the code host does not say of that they may read a public repository has it as
/// anybody does: no page, no call and no stream tells them a person or a sentence,
/// at the first try as at those after it. Before, as its reader, they find each word.
#[tokio::test]
async fn whom_the_code_host_refuses_is_told_of_no_person() {
    let away = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    for outcome in [Outcome::Forbidden, away] {
        let both = Both::of(Who::Guest).await;
        let planted = fill(&both, true);
        let as_a_reader = all_of(&both, true).await;
        let theirs = found(&as_a_reader).into_keys().collect();
        assert_eq!(planted, theirs);
        both.program.stop().await;

        let both = Both::of(Who::Guest).await;
        both.r.persons.facts_fail(Some(outcome.clone()));
        fill(&both, true);
        for turn in 0..2 {
            let all = all_of(&both, true).await;
            assert_eq!(found(&all), BTreeMap::new(), "{outcome:?}, turn {turn}");
            for said in all.iter().filter(|said| said.is_for_anybody()) {
                assert_eq!(said.status, 200, "{outcome:?}, turn {turn}: {}", said.at);
            }
        }
        both.program.stop().await;
    }
}
