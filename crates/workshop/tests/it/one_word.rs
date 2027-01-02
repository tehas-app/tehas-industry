//! One word stands in every text a factory gives: its tickets, its chat, its
//! queue, its milestones, its status and its use. Every read of the program's
//! socket, and every one of an annex, is asked for by somebody who may read the
//! factory, by a signed-in person who may not, and by somebody not signed in.
//! The word reaches the first alone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::Response;
use hyper::body::Incoming;
use queue::{Epic, Item, State, View};
use serde_json::json;
use tehas_ports::Site;
use tehas_ports::fake::{FakeSite, World};
use workshop_auth::{Person, challenge};
use workshop_sessions::{Keep, Kind, Line, WaitRow};
use workshop_sync::obeya::ObeyaAccess;

use crate::inside_public::VERIFIER;
use crate::landing_reads::{ALONE, CHAT, LANDING, OPEN, Rig, SHUT, futures_all, rig, word};
use crate::support::{OBEYA, OBEYA_KEY, obeya_keys, seconds_now};

/// Who asks: somebody signed in, or nobody.
type Who<'a> = Option<&'a Person>;

/// Every read of the socket but `hello`, which tells the program its sites and
/// is for no person, and whether who may read the factory finds its word there.
/// One that answers them no word has none for anybody, and stays in the table so
/// that this is known.
const READS: [(&str, bool); 18] = [
    ("/v1/status", true),
    ("/v1/usage", true),
    ("/v1/live", true),
    ("/v1/live?factory={f}", true),
    ("/v1/known", true),
    ("/v1/activity", true),
    ("/v1/line", true),
    ("/v1/annexes", false),
    ("/v1/people/reads/{f}", false),
    ("/v1/factories", true),
    ("/v1/f/{f}/milestones", true),
    ("/v1/f/{f}/releases", true),
    ("/v1/f/{f}/held", false),
    ("/v1/f/{f}/ticket/{n}", true),
    ("/v1/f/{f}/ticket/{n}/events", true),
    ("/v1/f/{f}/lines", true),
    ("/v1/f/{f}/queue", true),
    ("/v1/f/{f}/waits", true),
];

/// The chat's stream, which wants a window.
const EVENTS: &str = "/v1/f/{f}/events";

/// The table has every read that the router has.
#[test]
fn every_read_is_asked_for_the_word() {
    let routes = crate::inside_calls::routes().into_iter();
    let gets = routes.filter(|(method, _)| method == "GET");
    let gets: BTreeSet<String> = gets.map(|(_, path)| path).collect();
    let own = READS
        .iter()
        .map(|(path, _)| path.split('?').next().unwrap());
    let own = own.chain([EVENTS, "/v1/hello"]);
    assert_eq!(gets, own.map(str::to_owned).collect());
}

/// What the annex asks for a person, with its key and the person's session.
const ANNEX: [(&str, bool); 11] = [
    ("tickets", false),
    ("queue", true),
    // The boards were never read, and it says so.
    ("releases", false),
    ("skills", false),
    ("ticket/1", true),
    ("ticket/1/entry/1", false),
    ("ticket/1/debug", true),
    ("ticket/1/session", false),
    ("report", false),
    ("activity?issue=7", true),
    ("events", true),
];

/// The rig with every read filled, each factory with its own word.
async fn told() -> Rig {
    let r = rig().await;
    r.fill();
    let app = &r.app;
    let flights = [OPEN, SHUT, ALONE].map(|f| {
        json!({"factory": f, "person": format!("person-{}", word(f)),
               "pool": "main", "model": "m", "requests": 1})
    });
    let at = chrono::Utc::now().to_rfc3339();
    let live = json!({"at": at, "live_at": at, "in_flight": flights, "seconds": null});
    let live = serde_json::from_value(live).unwrap();
    app.board().set_live(live, seconds_now());
    app.annex_keys_with(obeya_keys());
    app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into())
            .with_factories([OPEN.to_owned(), SHUT.to_owned()]),
    );
    let setup = |f: &str| workshop_sync::milestones::Setup {
        factory: f.to_owned(),
        repo: format!("acme/{}", word(f)),
        release: None,
        mode: settings::Milestones::Industry,
        control: None,
        allowed: Default::default(),
    };
    app.keep_milestones([OPEN, SHUT, ALONE].map(setup).into(), BTreeMap::new());
    for f in [OPEN, SHUT, ALONE] {
        let w = word(f);
        let milestone = workshop_sync::milestones::Milestone {
            number: 1,
            title: format!("0.9 Milestone {w}"),
            open: true,
            open_issues: 1,
            closed_issues: 0,
            due: None,
        };
        let tags = ["v0.8.0".to_owned()];
        let view =
            workshop_sync::milestones::view(&setup(f), &[milestone], &tags, &[], vec![], None);
        app.milestones_read(f, Ok(view));
    }
    for f in [OPEN, SHUT] {
        let (w, now) = (word(f), seconds_now());
        let item = |issue: u64, title: &str| Item {
            issue,
            title: format!("{title} {w}"),
            state: State::CanStart,
        };
        let epic = Epic {
            epic: 2,
            title: format!("epic {w}"),
            parts: vec![item(3, "part")],
        };
        let view = View {
            epics: [(2, epic)].into(),
            loose: [(1, item(1, "loose"))].into(),
            ..View::default()
        };
        app.synced(f, view, vec![1]).await.unwrap();
        for kind in [Kind::Millwright, Kind::Admin, Kind::Question, Kind::Note] {
            let line = Line {
                kind,
                text: format!("line {w}"),
                links: vec![format!("https://example.org/{w}")],
                at: now,
                from: Some(w.clone()),
            };
            r.store.append(f, &line).unwrap();
        }
        let mut waits = r.store.waits(f).unwrap();
        waits.record(vec![WaitRow {
            issue: 1,
            question: format!("question {w}"),
            options: vec![format!("option {w}")],
            link: format!("acme/{w}/pull/1"),
            at: now,
        }]);
        r.store.set_waits(f, &waits).unwrap();
    }
    r
}

/// All that an answer has: the status, the headers and the body, of a stream
/// what comes in a little more than a second, in which each stream here says
/// all that it says of its own.
async fn whole(mut resp: Response<Incoming>) -> String {
    let mut out = format!("{} {:?}\n", resp.status().as_u16(), resp.headers());
    let end = tokio::time::Instant::now() + Duration::from_millis(1300);
    while let Ok(Some(frame)) = tokio::time::timeout_at(end, resp.frame()).await {
        if let Some(d) = frame.unwrap().data_ref() {
            out.push_str(&String::from_utf8_lossy(d));
        }
    }
    out
}

/// A read at an old address: its host and path, whether the word is there, and
/// the headers that go with it.
type Asked<'a> = (&'a str, String, bool, &'a [(&'a str, &'a str)]);

/// What every read answers `who`, by its path, and whether who may read `f`
/// finds its word there.
async fn answers(r: &Rig, f: &str, who: Who<'_>) -> Vec<(String, bool, String)> {
    let (chat, doors) = (f != ALONE, &r.doors);
    let handle = who.map(|p| doors.handle(p.clone()));
    let person = handle.as_deref();
    // The annex's door, with its key: for a person it has a session of, and
    // with none.
    let mut door = vec![
        ("x-industry-annex", "obeya".to_owned()),
        ("x-industry-annex-key", OBEYA_KEY.to_owned()),
    ];
    if let Some(handle) = person {
        let code = doors.frame(handle, OBEYA, &challenge(VERIFIER)).await;
        let body = json!({"code": code, "verifier": VERIFIER}).to_string();
        let key = [(door[0].0, &*door[0].1), (door[1].0, &*door[1].1)];
        let take = ("POST", LANDING, "/annex/obeya/take");
        let took = doors.ask(take, None, &key, &body).await;
        let session = took.json()["session"].as_str().map(str::to_owned);
        door.push((
            "x-industry-session",
            session.expect("a session of the annex"),
        ));
    }
    let door: Vec<(&str, &str)> = door.iter().map(|(k, v)| (*k, v.as_str())).collect();
    // The old address of each call that is not asked for by its own path, and
    // what goes with it.
    let site = format!("{f}.example.org");
    let mut asks: Vec<Asked<'_>> = vec![
        // The factory's own site takes no sign-in: it answers links.
        (&site, "/host/bridge.json".into(), false, &[]),
        (&site, "/host/ticket/1".into(), false, &[]),
        (&site, "/host/obeya/ticket/1".into(), false, &[]),
        // A program's own message, asked for with its key.
        (CHAT, format!("/api/{f}/messages/1"), false, &[]),
        (
            LANDING,
            format!("/annex/obeya/who?factory={f}"),
            false,
            &door,
        ),
        (LANDING, "/annex/obeya/serves".into(), false, &door),
    ];
    for (rest, says) in ANNEX {
        let path = format!("/annex/obeya/f/{f}/{rest}");
        asks.push((LANDING, path, says && chat, &door));
    }
    let got = std::sync::Mutex::new(Vec::new());
    let keep = &|at, says, said| got.lock().unwrap().push((at, says, said));
    let reads = async {
        let all = READS.iter().map(|(path, says)| async move {
            let own = path.starts_with("/v1/f/") && !path.ends_with("milestones");
            let own = own && !path.ends_with("releases");
            // The chat's list and the repositories have no factory without one.
            let named = ["/v1/factories", "/v1/known"].contains(path);
            let says = *says && (chat || !(own || named));
            let path = path.replace("{f}", f).replace("{n}", "1");
            let said = whole(doors.read(&path, person).await).await;
            keep(path, says, said);
        });
        futures_all(all.collect()).await;
    };
    let events = async {
        let path = format!("/api/{f}/events?viewer=w1&tail=100");
        let ask = ("GET", CHAT, path.as_str());
        let got = doors.open(ask, person, &[], Empty::<Bytes>::new()).await;
        keep(EVENTS.replace("{f}", f), chat, whole(got).await);
    };
    let others = async {
        let all = asks.iter().map(|(host, path, says, with)| async move {
            let none = Empty::<Bytes>::new();
            let got = doors.open(("GET", host, path), None, with, none).await;
            keep(format!("{host}{path}"), *says, whole(got).await);
        });
        futures_all(all.collect()).await;
    };
    tokio::join!(reads, events, others);
    got.into_inner().unwrap()
}

/// The line of `text` that holds `word`, shortened.
fn around(text: &str, word: &str) -> String {
    let at = text.find(word).unwrap_or_default();
    let from: String = text[..at].chars().rev().take(80).collect();
    let from: String = from.chars().rev().collect();
    let to: String = text[at..].chars().take(60).collect();
    format!("{from}{to}").replace('\n', " ")
}

/// Who may read a factory finds its word on every read that has one, and nobody
/// else finds it on any, nor the factory's name where they did not write it.
async fn the_word_of(f: &str) {
    let r = told().await;
    let w = word(f);
    let mut wrong = Vec::new();
    for (at, says, said) in answers(&r, f, Some(&r.jules)).await {
        if says != said.contains(&w) {
            let start: String = said.chars().take(700).collect();
            wrong.push(format!("jules, {at}: {says} is not so: {start}"));
        }
    }
    for (name, who) in [("the stranger", Some(&r.stranger)), ("nobody", None)] {
        for (at, _, said) in answers(&r, f, who).await {
            for word in [w.as_str(), f] {
                // What an annex serves is told to the annex.
                let theirs = at.contains(f) || at.ends_with("/annex/obeya/serves");
                if said.contains(word) && !(word == f && theirs) {
                    wrong.push(format!("{name}, {at}: {}", around(&said, word)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn the_word_of_a_factory_reaches_its_readers_alone() {
    the_word_of(SHUT).await;
}

#[tokio::test]
async fn the_word_of_a_factory_with_no_known_repository_reaches_its_list_alone() {
    the_word_of(ALONE).await;
}

/// The reads of a public repository that want somebody signed in: its chat,
/// its tickets and the chat's list.
const OF_A_PERSON: [&str; 8] = [
    "/v1/factories",
    "/v1/f/{f}/held",
    "/v1/f/{f}/ticket/{n}",
    "/v1/f/{f}/ticket/{n}/events",
    "/v1/f/{f}/lines",
    EVENTS,
    "/v1/f/{f}/queue",
    "/v1/f/{f}/waits",
];

/// The reads that tell anybody a word of a public repository: what industry read
/// from the repository, and what it says itself of the factory. All the others
/// leave out for nobody signed in who a person is, and what a person or an agent
/// wrote.
const TO_ANYBODY: [&str; 4] = [
    "/v1/status",
    "/v1/known",
    "/v1/f/{f}/milestones",
    "/v1/f/{f}/releases",
];

/// Nobody signed in finds the word of a factory with a public repository on
/// what is shown of such a repository to anybody, and on nothing of its chat:
/// not its lines, its queue or its questions, and not on the chat's list.
/// Everybody signed in may read it, and finds it on all that has it.
#[tokio::test]
async fn the_chat_of_a_public_repository_reaches_who_is_signed_in_alone() {
    let r = told().await;
    let w = word(OPEN);
    for (at, says, said) in answers(&r, OPEN, Some(&r.stranger)).await {
        assert_eq!(says, said.contains(&w), "the stranger, {at}: {said:.700}");
    }
    let public: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
    let sites = BTreeMap::from([(OPEN.to_owned(), public)]);
    r.app.read_public_words(&sites).await;
    let shut = OF_A_PERSON.map(|path| path.replace("{f}", OPEN).replace("{n}", "1"));
    let open = TO_ANYBODY.map(|path| path.replace("{f}", OPEN));
    let all = answers(&r, OPEN, None).await;
    let found = all.iter().filter(|(_, _, said)| said.contains(&w));
    let found: BTreeSet<&String> = found.map(|(at, ..)| at).collect();
    assert_eq!(found, open.iter().collect());
    let refused = all.iter().filter(|(at, ..)| shut.contains(at));
    let refused: Vec<_> = refused.map(|(at, _, said)| (at, said)).collect();
    assert_eq!(refused.len(), shut.len());
    for (at, said) in refused {
        let sign_in = said.starts_with("401 ") && said.contains("industry:sign-in");
        assert!(sign_in, "{at}: {said:.300}");
    }
}

/// Nobody signed in finds what a person or an agent wrote of a public factory, nor
/// who a person is, on the status or beside the factories' names: no blocker, no
/// problem, no hold, no alert's text, no error. That there is a problem is said, in
/// words of the workshop's own. Who is signed in and may read it finds each.
#[tokio::test]
async fn nobody_is_told_what_was_written_of_a_public_factory() {
    let r = told().await;
    let public: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
    let sites = BTreeMap::from([(OPEN.to_owned(), public)]);
    r.app.read_public_words(&sites).await;
    let jules = r.doors.handle(r.jules.clone());
    let get = async |path: &str, who: Option<&str>| {
        let got = r.doors.get(path, who).await;
        assert_eq!(got.status, 200, "{path}: {got:?}");
        got.json()
    };
    let w = word(OPEN);
    let written = ["blocker", "problem", "alert", "fails", "line"].map(|t| format!("{t} {w}"));
    let written = written.into_iter().chain([
        format!("fault annex {w}"),
        format!("person-{w}"),
        format!("https://example.org/{w}"),
    ]);
    let own = |status: &serde_json::Value| {
        let all = status["pools"].as_array().unwrap().iter();
        let mut all = all.flat_map(|p| p["factories"].as_array().unwrap());
        all.find(|f| f["name"] == OPEN).expect("its row").clone()
    };
    let (theirs, status) = (
        get("/v1/status", Some(&jules)).await,
        get("/v1/status", None).await,
    );
    let known = get("/v1/known", None).await;
    assert!(known.to_string().contains(OPEN), "{known}");
    for text in written {
        let is_use = text.starts_with("person-");
        let there = theirs.to_string().contains(&text);
        assert!(is_use || there, "who may read it does not find {text:?}");
        for (path, said) in [("status", &status), ("known", &known)] {
            assert!(!said.to_string().contains(&text), "{path}: {text}");
        }
    }
    let row = own(&status);
    // The status has it for nobody at all.
    assert!(own(&theirs)["hold"].is_null() && row["hold"].is_null());
    assert_eq!(row["problem"], "It has a problem.");
    let none = row["blockers"].as_array().is_none_or(Vec::is_empty);
    assert!(none && row["stuck"] == true, "{row}");
}

/// The chat's calls tell nobody signed in which names are factories: one with
/// a public repository, one with a private one, one without a chat and a name
/// that is none are answered the same.
#[tokio::test]
async fn the_chat_tells_nobody_which_names_are_factories() {
    let r = told().await;
    let public: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
    let sites = BTreeMap::from([(OPEN.to_owned(), public)]);
    r.app.read_public_words(&sites).await;
    for path in OF_A_PERSON {
        let mut all = Vec::new();
        for f in [OPEN, SHUT, ALONE, "acme-none"] {
            let path = path.replace("{f}", f).replace("{n}", "1");
            let mut got = r.doors.get(&path, None).await;
            assert_eq!(got.refusal(), (401, "sign-in".to_owned()), "{path}");
            got.headers.remove("date");
            all.push((f, (got.headers, got.body)));
        }
        for (f, got) in &all {
            assert_eq!(*got, all[0].1, "{path} of {f}");
        }
    }
}
