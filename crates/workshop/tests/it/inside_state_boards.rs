//! The boards of the workshop and of the Interface's program in each state of
//! what they draw from: the landing page and a factory's, the token use, the
//! milestones and the releases, the queue and the deck, millwright's memory and
//! the chat's lines, and a bar that waits for the word who may read what.

use interface_pages::routes::{Handler, Site, core_routes};
use serde_json::json;
use tehas_ports::{Outcome, Passing, Sent};
use workshop_sessions::{Keep, Kind, Line};
use workshop_sync::milestones::{self, Epic, Kind as Bump, Milestone, Pending, Row, View};
use workshop_sync::{FailureKind, Known};

use crate::inside::State;
use crate::inside_reads::SECOND;
use crate::inside_routes::{
    Both, DEEDS_AWAITED, NO_FACTORY_YET, NO_VIEW_YET, NONE, NOT_REACHED_YET, PRESS_AWAITED,
    PRESS_NOT_REACHED, PRESS_OF_NONE, SET_OF_NO_USE, WHY_NOT_KNOWN, WHY_NOT_KNOWN_AT_HOME, Who,
};
use crate::inside_states::{EVERYBODY, Found, NASTY, few_models, odd, queue_of, same, whole};
use crate::pages_frozen::{
    BAD, NOW, acts, blank, each_status, failed, flight, flow, full_status, full_usage, span,
};
use crate::support::{FACTORY, OFF, REPO};
use crate::web::managed;

/// A factory of the settings that the workshop has no way to its repository of.
pub(crate) const NOBODYS: &str = "acme-nobodys";

/// What a wait of the deck may say: one with markup is none.
const WAITS: &str = "zebra \"'&amp;";

/// Asks both for each address that `of` takes, on every site and for each
/// factory it can name.
async fn all(found: &mut Found, both: &mut Both, of: &[Handler]) {
    let who = both.who;
    for site in Site::ALL {
        let routes = core_routes(site);
        let routes = routes.iter().filter(|r| of.contains(&r.handler));
        let routes: Vec<_> = routes
            .filter(|r| r.registration.methods.admits("GET"))
            .map(|r| (r.handler, r.registration.prefix.as_str().to_owned()))
            .collect();
        if routes.is_empty() {
            continue;
        }
        let cookies = both.cookies(site).await;
        for (handler, shape) in routes {
            let named = shape.contains("{factory}");
            for f in [FACTORY, SECOND].into_iter().take(1 + usize::from(named)) {
                let path = shape.replace("{factory}", f);
                let asked = (handler, "GET", path.as_str());
                let got = same(both, (site, f), asked, &[], &cookies).await;
                found.keep(who, &got);
            }
        }
    }
}

/// Both, whose settings name a second factory with a repository. It has no chat.
async fn both_known(who: Who) -> Both {
    let both = Both::of(who).await;
    let app = &both.r.w.app;
    let mut known = app.board().known.lock().unwrap().clone();
    known.factories.insert(SECOND.to_owned());
    known.repos.insert(SECOND.to_owned(), REPO.to_owned());
    app.set_known(known);
    both.r.second.hide(who == Who::Stranger);
    both
}

/// Each state of the pools, the parts, the annexes and the disk, a factory that
/// is drained, one that is stopped and one at its limit.
#[tokio::test]
async fn the_status_is_drawn_the_same_by_both_in_each_state() {
    let mut found = Found::default();
    let mut states: Vec<_> = each_status().into_iter().map(|(_, v)| v).collect();
    let mut held = full_status();
    let rows = &mut held["pools"][0]["factories"];
    let since = "2026-11-03T09:00:00Z";
    rows[0]["hold"] = json!({"since": since, "by": BAD, "reason": BAD});
    rows[0]["cycles"] = json!(0);
    rows[1]["hold"] = json!({"since": since, "by": "jules", "stopped": true});
    rows[1]["limit_at"] = json!(NOW - 60);
    rows[1]["waiting"] = json!(4);
    rows[1]["passed_over"] = json!(true);
    let mut silent = full_status();
    silent["at"] = json!(NOW - 7_200);
    states.extend([full_status(), held, silent]);
    for who in EVERYBODY {
        let mut both = both_known(who).await;
        for v in &states {
            let v = serde_json::from_value(odd(v.clone(), false)).unwrap();
            both.r.w.app.set_status(v);
            let of = [Handler::Landing, Handler::FactoryPage, Handler::Factories];
            all(&mut found, &mut both, &of).await;
        }
        found.over(both).await;
    }
    found.same();
    found.met(&["Hold in force", "No hold", "finding is stale"]);
}

/// The token use not read, failing, old, empty and full, with a model of no
/// speed, counts past the end and models that come and go.
#[tokio::test]
async fn the_token_use_is_drawn_the_same_by_both_in_each_state() {
    let mut found = Found::default();
    let person = json!({
        "hours": [span("2026-11-03T11", FACTORY, "small", [2, 2, 90, 10, 0], "jules", [0, 0])],
        "last_5m": [flow(FACTORY, "small", [2, 2, 90, 10, 0], [0, 0])],
        "in_flight": [flight(FACTORY, "small", 1)]});
    let most = u64::MAX;
    let nonsense = json!({"hours": [
        span("2026-11-03T10", FACTORY, "small", [1, 0, most, most, most], "-", [1, 1]),
        span("2026-11-03T10", OFF, "tiny", [1, 0, 0, 1, 0], "-", [1, 250_000])],
        "in_flight": [flight(FACTORY, "small", 3), flight(OFF, "tiny", 2)]});
    let later = |m: &str, n: u64| span("2026-11-03", FACTORY, m, [1, 0, n, 0, 0], "-", [0, 0]);
    let lately = json!({"behind_bytes": 1, "in_flight": [], "unreadable": 1000});
    let gone = json!({"days": [later("new-a", 30), later("large", 10)]});
    let states = [
        (blank(json!({})), NOW - 121),
        (blank(lately), NOW - 10_800),
        (blank(person), NOW),
        (blank(nonsense), NOW - 172_800),
        (few_models(full_usage()), NOW),
        (blank(gone), NOW),
    ];
    let of = [
        Handler::Landing,
        Handler::UsageJson,
        Handler::LandingLive,
        Handler::FactoryPage,
        Handler::FactoryUsage,
        Handler::FactoryLive,
    ];
    for who in EVERYBODY {
        for state in [
            State::UsageUnread,
            State::UsageNeverRead,
            State::GateDown,
            State::Seconds,
        ] {
            let mut both = Both::at(who, state).await;
            both.aside = &[&SET_OF_NO_USE];
            both.colours().await;
            all(&mut found, &mut both, &of).await;
            found.over(both).await;
        }
        let mut both = both_known(who).await;
        both.colours().await;
        all(&mut found, &mut both, &of).await;
        for (v, at) in &states {
            let used = serde_json::from_value(odd(v.clone(), false)).unwrap();
            both.r.w.app.set_usage(used, *at).unwrap();
            both.colours().await;
            all(&mut found, &mut both, &of).await;
        }
        let refused = failed(FailureKind::NoAnswer);
        both.r.w.app.board().usage_failed(refused);
        both.colours().await;
        all(&mut found, &mut both, &of).await;
        // One factory, and no model that the settings name.
        both.r.w.app.set_known(Known {
            factories: [FACTORY.to_owned()].into(),
            repos: [(FACTORY.to_owned(), REPO.to_owned())].into(),
            ..Known::default()
        });
        both.colours().await;
        all(&mut found, &mut both, &of).await;
        found.over(both).await;
    }
    found.same();
    found.met(&["event: second", "quagga &quot;", "large"]);
}

/// The milestones `every` as industry reads them, or as a person keeps them.
fn milestones_of(releases: bool, by_hand: bool, every: &[Milestone], waits: bool) -> View {
    let mut setup = managed(releases);
    if by_hand {
        setup.mode = settings::Milestones::Hand;
    }
    let title = |n: u64| format!("{NASTY} {n}");
    let row = |number: u64| Row {
        number,
        title: title(number),
    };
    let epic = |number: u64, milestone: Option<u64>| Epic {
        number,
        title: title(number),
        milestone,
        parts: vec![number + 1, number + 2],
    };
    let bump = Pending {
        version: "0.9.2".to_owned(),
        kind: Bump::Patch,
        pull: 77,
        pressed_by: NASTY.to_owned(),
        pressed_at: NOW - 60,
        holds: vec![9, 10],
        head: None,
        url: Some(format!("https://github.com/{REPO}/pull/77")),
        changes: Vec::new(),
        auto: !releases,
    };
    let tags = [(!every.is_empty()).then(|| "v0.9.1".to_owned())];
    let tags: Vec<String> = tags.into_iter().flatten().collect();
    let epics = [epic(40, Some(1)), epic(50, None)];
    let holds = vec![row(9), row(10)];
    milestones::view(&setup, every, &tags, &epics, holds, waits.then_some(bump))
}

/// The milestones and the releases of a factory: not read, not answered, none,
/// kept by industry and by hand, and with a release that waits.
#[tokio::test]
async fn milestones_and_releases_are_the_same_from_both_in_each_state() {
    let mut found = Found::default();
    let m = |number, title: &str, open_issues, open, due| Milestone {
        number,
        title: title.to_owned(),
        open,
        open_issues,
        closed_issues: 3,
        due,
    };
    let four = [
        m(1, "0.9 Ripeä Ilves", 2, true, None),
        m(2, "0.10 Rohkea Karhu", 0, true, Some(NOW + 86_400)),
        m(3, "0.11 Tyyni Kuikka", 7, true, None),
        m(4, "0.8 Vikkelä Kettu", 0, false, None),
    ];
    let named = [
        m(5, &format!("Spring {NASTY}"), 1, true, Some(NOW)),
        four[1].clone(),
    ];
    let states = [
        Err(format!("the board did not answer: {NASTY}")),
        Ok(milestones_of(true, false, &[], false)),
        Ok(milestones_of(false, false, &four, false)),
        Ok(milestones_of(true, false, &four, false)),
        Ok(milestones_of(true, false, &four, true)),
        Ok(milestones_of(false, false, &four[..1], true)),
        Ok(milestones_of(true, true, &named, false)),
    ];
    let of = [
        Handler::FactoryPage,
        Handler::MilestonesPage,
        Handler::MilestonesJson,
        Handler::ReleasesPage,
        Handler::ReleasesJson,
    ];
    for who in EVERYBODY {
        let mut both = Both::at(who, State::MilestonesUnread).await;
        all(&mut found, &mut both, &of).await;
        for read in &states {
            both.r.w.app.milestones_read(FACTORY, read.clone());
            all(&mut found, &mut both, &of).await;
        }
        found.over(both).await;
    }
    found.same();
    found.met(&[
        "has not been read yet",
        "the board did not answer",
        "\"hand\":true",
        "\"backlog\":{",
        "\"pressed_by\":\"zebra",
        "\"patch\":\"0.9.2\"",
    ]);
}

/// The queue empty and full, the deck empty and with a card of each shape,
/// millwright's memory in each state, and a line of each kind in the chat.
#[tokio::test]
async fn the_chat_s_boards_are_the_same_from_both_in_each_state() {
    let mut found = Found::default();
    let of = [
        Handler::Landing,
        Handler::FactoryPage,
        Handler::ChatPage,
        Handler::Factories,
        Handler::Events,
        Handler::Lines,
        Handler::Queue,
        Handler::Waits,
    ];
    let at = format!("https://github.com/{REPO}");
    let decks = [
        "What waits:\n\nNothing waits.".to_owned(),
        format!("What waits:\n\n- #9 {at}/pull/9 {WAITS} choices: a | b | c | d | e\n"),
        format!(
            "What waits:\n\n- #9 {at}/pull/9 {WAITS} choices: {WAITS} | b | c | d\n\
             - #10 {at}/issues/10 A name? choices:\n"
        ),
    ];
    for who in EVERYBODY {
        for state in [
            State::ActivityUnread,
            State::ActivityNeverRead,
            State::ActivityFailed,
        ] {
            let mut both = Both::at(who, state).await;
            all(&mut found, &mut both, &of).await;
            found.over(both).await;
        }
        let mut both = both_known(who).await;
        for (n, deck) in decks.iter().enumerate() {
            let (app, store) = (&both.r.w.app, &both.r.w.store);
            let mut held = store.waits(FACTORY).unwrap();
            held.record(workshop_sessions::waits_of(deck, net::now()));
            store.set_waits(FACTORY, &held).unwrap();
            let queue = match n {
                0 => queue::View::default(),
                n => queue_of(|t| format!("{NASTY} {n} {t}")),
            };
            app.synced(FACTORY, queue, vec![9]).await.unwrap();
            let mut done = acts();
            done.truncate(n * 8);
            for act in &mut done {
                act.detail = act.detail.replace(BAD, NASTY);
            }
            app.board().set_activity(done, NOW - 20);
            all(&mut found, &mut both, &of).await;
        }
        for kind in [
            Kind::Millwright,
            Kind::Admin,
            Kind::Factory,
            Kind::Folded,
            Kind::Working,
            Kind::Question,
            Kind::Note,
            Kind::Sender,
        ] {
            let line = Line {
                kind,
                text: format!("{NASTY}\n\n- **a** `b`\n\nhttps://example.org/?a=1&b=\"2\""),
                links: vec![format!("{at}/issues/9")],
                at: NOW,
                from: Some(NASTY.to_owned()),
            };
            let (app, store) = (&both.r.w.app, &both.r.w.store);
            app.board().append(store, FACTORY, &line).unwrap();
        }
        all(&mut found, &mut both, &of).await;
        let cookies = both.cookies(Site::Chat).await;
        let mut lines = Vec::new();
        for query in [
            "",
            "after=0",
            "after=3",
            "after=9999",
            "after=x",
            "after=-1",
            "after=",
            "after=3&after=5",
            "from=3",
        ] {
            let path = format!("/api/{FACTORY}/lines?{query}");
            let asked = (Handler::Lines, "GET", path.as_str());
            let got = same(&mut both, (Site::Chat, FACTORY), asked, &[], &cookies).await;
            found.keep(who, &got);
            lines.push((got[1].status, got[1].body.matches("\"seq\":").count()));
        }
        // The two lines that were there, and the eight of above.
        if [Who::Operator, Who::Reader].contains(&who) {
            let all = [(200, 10), (200, 10), (200, 7), (200, 0), (400, 0)];
            assert_eq!(lines[..5], all, "{who:?}");
        }
        found.over(both).await;
    }
    found.same();
    found.met(&[
        "\"kind\":\"sender\"",
        "\"kind\":\"folded\"",
        "\"options\":[]",
        "\"options\":[\"zebra",
    ]);
}

/// The workshop has a way to no code host for [`NOBODYS`], of which it knows since a
/// moment.
pub(crate) fn know_nobodys(both: &Both) {
    let app = &both.r.w.app;
    let mut known = app.board().known.lock().unwrap().clone();
    known.factories.insert(NOBODYS.to_owned());
    known.repos.insert(NOBODYS.to_owned(), REPO.to_owned());
    app.set_known(known);
}

/// While nobody can say yet what somebody may read, the bar waits for the word,
/// and what hangs on it alone is refused. So it is of a factory for which nobody
/// is ever asked. The program says the same of each name, on every route and to each
/// person, and a press that is not done says so.
#[tokio::test]
async fn a_bar_that_waits_for_a_word_is_the_same_from_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Reader, Who::Stranger] {
        let mut both = Both::of(who).await;
        let cookies = both.signed_in().await;
        both.r.persons.facts_fail(Some(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }));
        know_nobodys(&both);
        // In this state alone.
        both.aside = &[
            &WHY_NOT_KNOWN,
            &WHY_NOT_KNOWN_AT_HOME,
            &NOT_REACHED_YET,
            &NO_FACTORY_YET,
            &NO_VIEW_YET,
            &PRESS_AWAITED,
            &PRESS_OF_NONE,
            &PRESS_NOT_REACHED,
            &DEEDS_AWAITED,
        ];
        let names = [FACTORY, NOBODYS, SECOND, NONE];
        whole(&mut found, &mut both, &cookies, &names).await;
        // Each person hears it of each name, on each route: no one of them is told more.
        for known in both
            .aside
            .iter()
            .filter(|known| known.name != DEEDS_AWAITED.name)
        {
            let gone = known.gone(&both.met);
            assert!(gone.is_none(), "{who:?}: no more {gone:?}\n{}", both.wrong);
        }
        found.over(both).await;
    }
    found.same();
    found.met(&["class=\"shell-few\""]);
}
