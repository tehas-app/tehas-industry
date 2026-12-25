//! One word stands in every text a factory gives: its tickets, its chat, its
//! queue, its milestones, its status and its use. Every page, file and
//! stream of every site is asked for by somebody who may read the factory,
//! by a signed-in person who may not, and by somebody not signed in. The
//! word reaches the first alone.

use std::collections::BTreeMap;
use std::time::Duration;

use http_body_util::BodyExt;
use queue::{Epic, Item, State, View};
use workshop_auth::Person;
use workshop_sessions::{Keep, Kind, Line, WaitRow};
use workshop_sync::obeya::ObeyaAccess;

use crate::landing_reads::{ALONE, CHAT, LANDING, OPEN, Rig, SHUT, futures_all, rig, word};
use crate::route_snapshots::{frame_session, hand_off, take_hand_off};
use crate::support::{OBEYA, OBEYA_KEY, obeya_keys, seconds_now};

/// Who asks: somebody signed in, or nobody.
type Who<'a> = Option<&'a Person>;

/// What an address is asked for.
struct Ask {
    host: String,
    path: String,
    /// Whether who may read the factory finds its word there. An address
    /// that answers them no word has none for anybody, and stays in the
    /// table so that this is known.
    says: bool,
}

/// Every address that answers a GET, for the factory `f`.
fn addresses(f: &str) -> Vec<Ask> {
    let chat = f != ALONE;
    let at = |host: &str, path: String, says: bool| Ask {
        host: host.to_owned(),
        path,
        says,
    };
    let page = format!("/factory/{f}");
    let mut all = vec![
        at(LANDING, "/".into(), true),
        at(LANDING, "/usage.json".into(), true),
        // Totals by model, which name nobody.
        at(LANDING, "/live".into(), false),
        at(LANDING, "/room".into(), false),
        at(LANDING, "/chat".into(), false),
        at(LANDING, "/auth/signin".into(), false),
        at(LANDING, "/auth/frame".into(), false),
        at(LANDING, "/health".into(), false),
        at(LANDING, "/nonsense".into(), false),
        at(LANDING, page.clone(), true),
        at(LANDING, format!("{page}/usage.json"), true),
        at(LANDING, format!("{page}/live"), false),
        at(LANDING, format!("{page}/milestones"), false),
        at(LANDING, format!("{page}/milestones.json"), true),
        at(LANDING, format!("{page}/releases"), false),
        at(LANDING, format!("{page}/releases.json"), true),
        // The page is a frame that its script fills from the ticket's file.
        at(LANDING, format!("/f/{f}/t/1"), false),
        at(CHAT, "/".into(), false),
        at(CHAT, "/chat".into(), false),
        at(CHAT, format!("/chat/{f}"), false),
        at(CHAT, "/api/factories".into(), chat),
        at(CHAT, format!("/{f}/ticket/1"), false),
        at(CHAT, format!("/api/{f}/ticket/1"), chat),
        at(CHAT, format!("/api/{f}/ticket/1/events"), chat),
        at(CHAT, format!("/api/{f}/lines"), chat),
        at(CHAT, format!("/api/{f}/events?viewer=w1&tail=100"), chat),
        at(CHAT, format!("/api/{f}/queue"), chat),
        at(CHAT, format!("/api/{f}/waits"), chat),
        // A program's own message, asked for with its key.
        at(CHAT, format!("/api/{f}/messages/1"), false),
    ];
    if chat {
        let (own, host) = (format!("{f}.example.org"), format!("{f}-host.example.org"));
        all.extend([
            // The factory's own site takes no sign-in: it answers links.
            at(&own, "/".into(), false),
            at(&own, "/host/bridge.json".into(), false),
            at(&own, "/host/ticket/1".into(), false),
            at(&own, "/host/obeya/ticket/1".into(), false),
            at(&host, "/".into(), false),
            at(&host, "/ticket/1".into(), false),
            at(&host, "/api/ticket/1".into(), true),
            at(&host, "/api/ticket/1/events".into(), true),
        ]);
    }
    all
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

/// All that an address answers: the status, the headers and the body, of a
/// stream what comes in a little more than a second, in which each stream
/// here says all that it says of its own.
async fn answer(r: &Rig, host: &str, path: &str, headers: Vec<(&str, String)>) -> String {
    let mut resp = r.ask(host, path, headers).await;
    let mut out = format!("{} {:?}\n", resp.status().as_u16(), resp.headers());
    let end = tokio::time::Instant::now() + Duration::from_millis(1300);
    while let Ok(Some(frame)) = tokio::time::timeout_at(end, resp.frame()).await {
        if let Some(d) = frame.unwrap().data_ref() {
            out.push_str(&String::from_utf8_lossy(d));
        }
    }
    out
}

/// What every address answers `who`, by its host and path.
async fn answers(r: &Rig, f: &str, who: Who<'_>) -> Vec<(String, bool, String)> {
    let landing = who.map(|p| r.cookie(p));
    let host = format!("{f}-host.example.org");
    let own = match &landing {
        Some(cookie) if f != ALONE => {
            let (nonce, code) = hand_off(r.addr, cookie, &host, "/ticket/1").await;
            Some(take_hand_off(r.addr, &host, &nonce, &code).await)
        }
        _ => None,
    };
    let mut asks: Vec<(Ask, Vec<(&str, String)>)> = Vec::new();
    for a in addresses(f) {
        let cookie = if a.host == host { &own } else { &landing };
        let mut headers: Vec<_> = cookie.iter().map(|c| ("cookie", c.clone())).collect();
        // As every window does. The queue answers a call without it from
        // this machine alone, which is millwright's own.
        headers.push(("x-viewer", "w1".to_owned()));
        asks.push((a, headers));
    }
    // The annex's door, with its key: for a person it has a session of, and
    // with none.
    let mut door = vec![
        ("x-industry-annex", "obeya".to_owned()),
        ("x-industry-annex-key", OBEYA_KEY.to_owned()),
    ];
    if let Some(cookie) = &landing {
        let take = "/annex/obeya/take";
        let key = "x-industry-annex-key";
        let id = frame_session(r.addr, cookie, OBEYA, take, key, OBEYA_KEY).await;
        door.push(("x-industry-session", id.expect("a session of the annex")));
    }
    let annex = ANNEX.iter();
    let annex = annex.map(|(rest, says)| (format!("f/{f}/{rest}"), *says && f != ALONE));
    let whole = [
        (format!("who?factory={f}"), false),
        ("serves".into(), false),
    ];
    for (rest, says) in annex.chain(whole) {
        let ask = Ask {
            host: LANDING.to_owned(),
            path: format!("/annex/obeya/{rest}"),
            says,
        };
        asks.push((ask, door.clone()));
    }
    let got = std::sync::Mutex::new(Vec::new());
    let all = asks.into_iter().map(|(a, headers)| {
        let got = &got;
        async move {
            let said = answer(r, &a.host, &a.path, headers).await;
            let at = format!("{}{}", a.host, a.path);
            got.lock().unwrap().push((at, a.says, said));
        }
    });
    futures_all(all.collect()).await;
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

/// Who may read a factory finds its word on every address that has one, and
/// nobody else finds it on any.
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
            if said.contains(&w) {
                wrong.push(format!("{name}, {at}: {}", around(&said, &w)));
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
