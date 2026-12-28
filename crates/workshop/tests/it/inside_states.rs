//! The workshop's answers and the Interface's program's, in the states in which
//! a page looks different: a ticket that runs, one that asks something, one that
//! is held, names that have to be escaped, and so on. The states are those that
//! the templates tell apart. How the two may differ is the one list of
//! `inside_routes.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use interface_pages::routes::{Handler, Site, core_routes};
use queue::{Item, State as Queued, View};
use serde_json::{Value, json};
use tehas_ports::{AccountKind, Outcome};
use testing::TestDir;
use workshop::web::ViewListAnnexes;
use workshop_sessions::Keep;
use workshop_sync::ticket_chat::Fut;
use workshop_sync::{ChatKind, Floor, GatePlace, Whose};

use crate::annex_door::settings_with;
use crate::inside::{ACCOUNT, PERSON, Workshop};
use crate::inside_routes::{
    Both, FAILED_SIGN_IN, Got, Known, Met, PRESS_AWAITED, VIEW_KEEPS_ITS_QUERY, VIEW_NOT_THEIRS,
    VIEW_OF_NOTHING_THEIRS, Who, request_of,
};
use crate::inside_state_boards::{NOBODYS, know_nobodys};
use crate::pages_frozen::{BAD, ODD};
use crate::ports_fake;
use crate::support::{FACTORY, OFF, REPO};
use crate::ticket_page::{QUESTION_PARK, QUESTION_PLAN, comment, hold_comment, issue};

pub(crate) const EVERYBODY: [Who; 5] = [
    Who::Operator,
    Who::Reader,
    Who::Stranger,
    Who::Nobody,
    Who::Visitor,
];

/// A word that stands in every name and text that these tests make up of the
/// factory.
const TOLD: &str = "zebra";

/// A text that would leave an attribute, an element and a script.
pub(crate) const NASTY: &str = "zebra \"'><b>&amp;</script><!-- \u{e4}";
/// The same of what is no factory's, as a model, a pool or an annex is.
const NASTY_OF_ALL: &str = "quagga \"'><b>&amp;</script><!-- \u{e4}";

/// What the two say of one state, and which words were met.
#[derive(Default)]
pub(crate) struct Found {
    said: String,
    asked: usize,
    /// How the two differed, and which of the known differences were met.
    wrong: String,
    known: Met,
    /// Those that these states alone may meet.
    aside: Vec<&'static Known>,
}

/// Asks both for `path`, once: an answer that wavers is a difference.
pub(crate) async fn same(
    both: &mut Both,
    (site, f): (Site, &str),
    (handler, method, path): (Handler, &str, &str),
    more: &[(&str, &str)],
    cookies: &[Option<String>; 2],
) -> [Got; 2] {
    let asked = (handler, method, path);
    both.ask_at((site, f), asked, cookies, more).await
}

impl Found {
    /// Keeps the two answers `got` to `who`, and looks at each: where [`TOLD`]
    /// stands, and that a page has no text of somebody else's as it is.
    pub(crate) fn keep(&mut self, who: Who, got: &[Got; 2]) {
        for (side, got) in ["workshop", "program"].into_iter().zip(got) {
            self.said += &got.body;
            let page = got.headers.iter().any(|(_, v)| v.starts_with("text/html"));
            for text in [NASTY, NASTY_OF_ALL, BAD, LABEL] {
                let raw = text.split('&').next().unwrap();
                assert!(
                    !page || !got.body.contains(raw),
                    "{raw} by the {side}: {got:?}"
                );
            }
            let whole = format!("{got:?}");
            if matches!(who, Who::Stranger | Who::Nobody) && whole.contains(TOLD) {
                panic!("TOLD {who:?} by the {side}: {whole}");
            }
        }
        self.asked += 1;
    }

    /// All was asked of `both`.
    pub(crate) async fn over(&mut self, both: Both) {
        self.wrong += &both.wrong;
        self.known.extend(both.met);
        self.aside.extend(both.aside);
        both.program.stop().await;
    }

    /// The two said the same, and each difference that these states may meet is
    /// still there, on each of its routes.
    pub(crate) fn same(&self) {
        self.same_but(|known| known.gone(&self.known));
    }

    /// The same where only the routes `asked` were asked.
    pub(crate) fn same_on(&self, asked: &[Handler]) {
        self.same_but(|known| known.gone_of(asked, &self.known));
    }

    fn same_but(&self, gone: impl Fn(&Known) -> Option<String>) {
        let (asked, wrong) = (self.asked, &self.wrong);
        assert!(wrong.is_empty(), "of {asked} answers:\n{wrong}");
        let gone: BTreeSet<_> = self.aside.iter().filter_map(|known| gone(known)).collect();
        assert!(gone.is_empty(), "no more: {gone:#?}");
    }

    /// Each of `words` was drawn at least once: one that is not is a state that
    /// nothing here makes any more.
    pub(crate) fn met(&self, words: &[&str]) {
        let gone: Vec<_> = words.iter().filter(|w| !self.said.contains(**w)).collect();
        assert!(gone.is_empty(), "no answer has {gone:#?}");
    }
}

// --- the tickets ----------------------------------------------------------------

/// The factory as its commands answer: a cycle on #11, a planning turn on #12,
/// and a question on each ticket that asks one.
struct Floors;

const RUNS: u64 = 11;
const PLANS: u64 = 12;
const ASKS: u64 = 13;
const ASKS_UNREAD: u64 = 14;
const STOPPED: u64 = 15;
const ANSWERED: u64 = 16;
const HELD: u64 = 17;
const WAITS: u64 = 18;
const BLOCKED: u64 = 19;
const EPIC: u64 = 20;
const IN_REVIEW: u64 = 21;
const SHIPPED: u64 = 22;
const CLOSED: u64 = 23;
const NOT_READY: u64 = 24;
const PHASE: u64 = 25;
const REFRESHES: u64 = 26;
const ESCAPED: u64 = 27;
const LONG: u64 = 28;
const PENDING: u64 = 29;
const HELD_BY_ME: u64 = 30;
const NOWHERE: u64 = 999;

fn moment() -> String {
    let at = chrono::DateTime::from_timestamp(net::now(), 0).unwrap();
    at.to_rfc3339()
}

impl Floor for Floors {
    fn status<'a>(&'a self, _: &'a str, _: GatePlace) -> Fut<'a, factory_api::Status> {
        Box::pin(async {
            // One moment for both, whenever each asks.
            let since = "2026-11-04T09:00:00Z";
            let status = json!({
                "api": 1, "time": moment(), "age": 1, "stale": false, "state": "pass",
                "reasons": [], "paused": {"local": false, "label": false},
                "limit": {"state": "none"},
                "running": [{"issue": RUNS, "since": since, "progress": {
                    "step": "lens-review", "stepNumber": 9, "stepTotal": 11, "round": 2,
                    "roundLimit": 3, "stepSince": since}}],
                "planning": [{"issue": PLANS, "since": since}],
            });
            factory_api::Status::parse(&status.to_string()).map_err(|e| e.to_string())
        })
    }

    fn history<'a>(&'a self, _: &'a str, n: u64, _: GatePlace) -> Fut<'a, factory_api::History> {
        Box::pin(async move {
            let runs = json!({"api": 1, "runs": [
                {"kind": "plan", "issue": n, "turn": 1,
                 "started": "2026-11-04T08:00:00Z", "ended": "2026-11-04T08:10:00Z"}]});
            factory_api::History::parse(&runs.to_string()).map_err(|e| e.to_string())
        })
    }

    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
        _: GatePlace,
    ) -> Fut<'a, factory_api::PluginSkills> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn question<'a>(
        &'a self,
        _: &'a str,
        n: u64,
        _: GatePlace,
    ) -> Fut<'a, factory_api::factory::QuestionOutcome> {
        let printed = match n {
            ASKS | ESCAPED => QUESTION_PLAN,
            STOPPED => QUESTION_PARK,
            ANSWERED => "",
            _ => "{",
        };
        Box::pin(async move {
            let printed = printed.replace(r#""issue": 12"#, &format!(r#""issue": {n}"#));
            let out = factory_api::factory::Output {
                // tehas ends with 3, and prints nothing, when none waits.
                status: Some(if printed.is_empty() { 3 } else { 0 }),
                stdout: printed.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            factory_api::factory::QuestionOutcome::read(n, &out)
        })
    }
}

/// A comment with an address of its own.
fn named(who: &str, id: u64, body: &str) -> Value {
    let mut c = comment(who, body);
    c["url"] = json!(format!(
        "https://github.com/{REPO}/issues/{LONG}#issuecomment-{id}"
    ));
    c
}

/// The tickets, one in each state that its page tells apart.
fn tickets() -> Vec<Value> {
    use queue::ticket::NEEDS_PERSON;
    let made = |n: u64, labels: &[&str], comments: Vec<Value>| {
        let mut v = issue(n, labels, comments);
        v["title"] = json!(format!("{TOLD} {n}"));
        v
    };
    let hold = hold_comment("person-2", "not before the fair", &[]);
    let mine = hold_comment(PERSON, "not before the fair", &[RUNS]);
    let pull = |v: Value, pull: Value| {
        let mut v = v;
        v["closedByPullRequestsReferences"] = json!({"nodes": [pull]});
        v
    };
    let closed = |mut v: Value, why: &str| {
        v["state"] = json!("CLOSED");
        v["stateReason"] = json!(why);
        v["timelineItems"] = json!({"nodes": [{"__typename": "ClosedEvent",
            "actor": {"login": "person-2"}, "createdAt": "2026-11-04T10:00:00Z"}]});
        v
    };
    let mut escaped = made(
        ESCAPED,
        &["tehas:question", "a<b>&\"'"],
        vec![
            comment(
                "person-2",
                &format!("{NASTY}\n\n[{NASTY}](javascript:alert(1)) #9 `{NASTY}`"),
            ),
            comment("person-2", BAD),
        ],
    );
    escaped["title"] = json!(format!("{NASTY} {}", "\u{e4}<".repeat(120)));
    escaped["body"] = json!(format!("# {NASTY}\n\n- {BAD}\n\n<script>alert(1)</script>"));
    let mut many: Vec<Value> = (0..60)
        .map(|n| named("person-2", 100 + n, &format!("{TOLD}, word {n}")))
        .collect();
    many.push(named("person-2", 300, &"abcd".repeat(1250)));
    let mut epic = made(EPIC, &["tehas:ready"], vec![]);
    epic["subIssues"] = json!({"nodes": [{"number": RUNS}, {"number": WAITS}]});
    vec![
        made(9, &["tehas:ready"], vec![]),
        made(RUNS, &["tehas:ready", "tehas:running"], vec![]),
        made(PLANS, &["tehas:planning"], vec![]),
        made(
            ASKS,
            &["tehas:question"],
            vec![named(
                "tehas-app[bot]",
                4002,
                "Which one, the first or the second?",
            )],
        ),
        made(ASKS_UNREAD, &["tehas:question"], vec![]),
        made(STOPPED, &[NEEDS_PERSON], vec![]),
        made(ANSWERED, &["tehas:question"], vec![]),
        made(HELD, &[], vec![comment("person-2", &hold)]),
        made(HELD_BY_ME, &[], vec![comment(PERSON, &mine)]),
        made(WAITS, &["tehas:ready"], vec![]),
        made(BLOCKED, &["tehas:ready", "tehas:blocked"], vec![]),
        epic,
        pull(
            made(IN_REVIEW, &["tehas:awaiting-merge"], vec![]),
            json!({"number": 121, "state": "OPEN", "additions": 5, "deletions": 2}),
        ),
        closed(
            pull(
                made(SHIPPED, &["tehas:shipped"], vec![]),
                json!({"number": 122, "state": "MERGED", "mergedAt": "2026-11-04T10:00:00Z",
                    "mergedBy": {"login": "person-2"}}),
            ),
            "COMPLETED",
        ),
        closed(made(CLOSED, &[], vec![]), "NOT_PLANNED"),
        made(NOT_READY, &[], vec![]),
        made(PHASE, &["tehas:p-room-cook"], vec![]),
        made(REFRESHES, &["tehas:refreshing"], vec![]),
        escaped,
        made(LONG, &["tehas:ready"], many),
        made(PENDING, &["tehas:ready"], vec![]),
    ]
}

/// The queue with those tickets.
pub(crate) fn queue_of(title: impl Fn(u64) -> String) -> View {
    let item = |n: u64, state: Queued| Item {
        issue: n,
        title: title(n),
        state,
    };
    let mut view = View::default();
    view.epics.insert(
        EPIC,
        queue::Epic {
            epic: EPIC,
            title: title(EPIC),
            parts: vec![
                item(RUNS, Queued::Running),
                item(WAITS, Queued::Waits(vec![RUNS])),
            ],
        },
    );
    for (n, state) in [
        (9, Queued::CanStart),
        (PLANS, Queued::Planning),
        (BLOCKED, Queued::Unnamed(queue::Unnamed::NoMarker)),
        (HELD, Queued::Held),
        (IN_REVIEW, Queued::InReview),
        (NOT_READY, Queued::NeedsApproval),
        (PHASE, Queued::Phase("tehas:p-room-cook".to_owned())),
        (LONG, Queued::CanStart),
        (PENDING, Queued::CanStart),
    ] {
        view.loose.insert(n, item(n, state));
    }
    view.working.insert(RUNS);
    view
}

/// Both in front of a factory whose commands answer as [`Floors`] says.
pub(crate) async fn with_floors(who: Who) -> Both {
    let both = Both::of(who).await;
    let app = &both.r.w.app;
    app.keep_floor(Arc::new(Floors), Arc::default());
    app.board().answer_read(FACTORY, true);
    let world = both.r.world.clone();
    let may = tehas_ports::Standing::Write;
    let _ = world.with_account("person-2", AccountKind::Person, may);
    both
}

/// Both in front of the tickets of [`tickets`].
async fn with_tickets(who: Who) -> Both {
    let both = with_floors(who).await;
    let r = &both.r;
    let app = &r.w.app;
    let all = tickets();
    for v in &all {
        ports_fake::replace(&r.world, v);
    }
    app.synced(
        FACTORY,
        queue_of(|n| format!("{TOLD} {n}")),
        vec![9, LONG, PENDING],
    )
    .await
    .unwrap();
    let store = &r.w.store;
    let mine = Whose {
        login: PERSON,
        account: ACCOUNT,
    };
    let other = Whose {
        login: "person-2",
        account: "2",
    };
    for (n, who, text) in [
        (LONG, mine, format!("{PERSON} held this: {NASTY}")),
        (
            LONG,
            other,
            format!("person-2 asked for a blueprint {NASTY}"),
        ),
        (ESCAPED, mine, NASTY.to_owned()),
        (ESCAPED, other, format!("{BAD} #9")),
    ] {
        let press = ChatKind::Press;
        let id = store.chat_add(FACTORY, n, who, 1_793_800_000, press, &text);
        let at = format!("https://github.com/{REPO}/issues/{n}#issuecomment-{n}");
        store.chat_logged(id.unwrap(), &at).unwrap();
    }
    let press = workshop_sync::ticket_chat::Pending {
        kind: "start".to_owned(),
        choice: None,
        by: PERSON.to_owned(),
        at: net::now(),
    };
    store.set_pending(FACTORY, PENDING, &press).unwrap();
    both
}

/// A ticket in each state, by whoever may give the factory work, whoever may
/// read it alone, and by those who may not: its data on every site, with the
/// buttons that the state offers and why one may not be pressed.
#[tokio::test]
async fn a_ticket_is_the_same_from_both_in_every_state() {
    let mut found = Found::default();
    let mut buttons = BTreeMap::new();
    let numbers = tickets();
    let numbers = numbers.iter().map(|v| v["number"].as_u64().unwrap());
    let numbers: Vec<u64> = numbers.chain([NOWHERE]).collect();
    for who in EVERYBODY {
        let mut both = with_tickets(who).await;
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for route in core_routes(site) {
                use Handler::{ChatTicketPage, HostTicketPage, ShellTicketPage, TicketJson};
                let of_ticket = [ChatTicketPage, HostTicketPage, ShellTicketPage, TicketJson];
                if !of_ticket.contains(&route.handler) {
                    continue;
                }
                let shape = route.registration.prefix.as_str();
                let shape = shape.replace("{factory}", FACTORY);
                for n in &numbers {
                    let path = shape.replace("{n}", &n.to_string());
                    let asked = (route.handler, "GET", path.as_str());
                    let got = same(&mut both, (site, FACTORY), asked, &[], &cookies).await;
                    found.keep(who, &got);
                    if route.handler == TicketJson && got[0].status == 200 {
                        let v: Value = serde_json::from_str(&got[0].body).unwrap();
                        let seen = buttons
                            .entry((format!("{who:?}"), *n))
                            .or_insert(Value::Null);
                        *seen = v["actions"].clone();
                    }
                }
            }
        }
        found.over(both).await;
    }
    found.same();
    let offered = |who: Who, n: u64| -> Vec<String> {
        let all = buttons[&(format!("{who:?}"), n)].as_array().unwrap().iter();
        let on = all.filter(|a| a["enabled"] == true);
        on.map(|a| a["kind"].as_str().unwrap().to_owned()).collect()
    };
    // What a state offers whoever gives the factory work. Who only reads the
    // repository may hold what is not held, and nothing else.
    let hold = &["hold", "top", "plan"][..];
    let offers: [(&[u64], &[&str]); 8] = [
        (&[9, EPIC, LONG, PENDING], hold),
        (&[WAITS, BLOCKED], &["hold", "top"]),
        (
            &[ASKS, ASKS_UNREAD, ANSWERED, ESCAPED],
            &["hold", "top", "reply"],
        ),
        (&[STOPPED], &["hold", "top", "retry"]),
        (&[HELD, HELD_BY_ME], &["release", "top"]),
        (&[IN_REVIEW, PHASE], &["top"]),
        (&[NOT_READY], &["start", "hold", "top", "plan"]),
        (&[RUNS, PLANS, REFRESHES, SHIPPED, CLOSED], &[]),
    ];
    let told: usize = offers.iter().map(|(all, _)| all.len()).sum();
    assert_eq!(told, numbers.len() - 1, "each ticket's buttons");
    for (all, want) in offers {
        for n in all {
            assert_eq!(offered(Who::Operator, *n), want, "#{n}");
            let held = want.iter().filter(|kind| **kind == "hold");
            let held: Vec<&str> = held.copied().collect();
            assert_eq!(offered(Who::Reader, *n), held, "#{n}, who only reads");
        }
    }
    found.met(&[
        "\"question\":{",
        "\"stop\":{",
        "\"lock\":\"",
        "\"waits\":{",
        "\"pending\":{",
        "\"kind\":\"press\"",
        "\"kind\":\"line\"",
        "\"kind\":\"release\"",
        "\"kind\":\"reply\"",
        "\"more\":3000",
    ]);
}

// --- the sign-in ----------------------------------------------------------------

/// A sign-in that fails, as a browser asks for it and as a program does.
#[tokio::test]
async fn a_failed_sign_in_is_the_same_from_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Nobody] {
        let mut both = Both::of(who).await;
        both.aside = &[&FAILED_SIGN_IN];
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for route in core_routes(site) {
                use Handler::{AuthCallback, AuthFrame, AuthPass, AuthTake};
                if ![AuthCallback, AuthFrame, AuthPass, AuthTake].contains(&route.handler) {
                    continue;
                }
                let at = route.registration.prefix.as_str();
                for query in [
                    "",
                    "?code=c&state=s",
                    "?error=access_denied&error_description=%3Cb%3Ezebra",
                    "?error=server_error&state=%22%3E%3Cscript%3E",
                    "?to=%2F%2Felsewhere.example&code=c",
                    "?nonce=%3Cb%3E&back=https%3A%2F%2Felsewhere.example%2F",
                ] {
                    for accept in ["text/html,application/xhtml+xml", "application/json"] {
                        let path = format!("{at}{query}");
                        let asked = (route.handler, "GET", path.as_str());
                        let more = [("accept", accept)];
                        let got = same(&mut both, (site, FACTORY), asked, &more, &cookies).await;
                        found.keep(Who::Operator, &got);
                    }
                }
            }
        }
        found.over(both).await;
    }
    found.same();
}

// --- names ----------------------------------------------------------------------

/// Every name and text that somebody else writes, as one that has to be escaped,
/// on every page and in all that a page reads.
#[tokio::test]
async fn odd_names_are_escaped_the_same_by_both() {
    let mut found = Found::default();
    for who in EVERYBODY {
        let mut both = with_tickets(who).await;
        odd_board(&both).await;
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for route in core_routes(site) {
                if !route.registration.methods.admits("GET") || route.handler == Handler::Events {
                    continue;
                }
                let shape = route.registration.prefix.as_str();
                let path = shape
                    .replace("{factory}", FACTORY)
                    .replace("{n}", &ESCAPED.to_string())
                    .replace("{id}", "1")
                    .replace("{part}", "obeya")
                    .replace("{view}", "room");
                let asked = (route.handler, "GET", path.as_str());
                let got = same(&mut both, (site, FACTORY), asked, &[], &cookies).await;
                found.keep(who, &got);
            }
        }
        found.over(both).await;
    }
    found.same();
    found.met(&["zebra &quot;&#39;&gt;&lt;b&gt;&amp;amp;&lt;/script&gt;"]);
}

/// `v` with each odd text in it another one, whose first word says whether it
/// is a factory's: all there is in a row that names one, and what is said of a
/// person.
pub(crate) fn odd(v: Value, of_factory: bool) -> Value {
    match v {
        Value::String(text) => {
            let new = if of_factory { NASTY } else { NASTY_OF_ALL };
            json!(text.replace(BAD, new))
        }
        Value::Array(all) => all.into_iter().map(|v| odd(v, of_factory)).collect(),
        Value::Object(all) => {
            // A model is the gateway's, whoever uses it.
            let used = all.contains_key("model");
            let of = |key: &str| {
                let whole = ["factories", "lines", "person"].contains(&key);
                whole || (of_factory || all.contains_key("factory")) && !used
            };
            let of: Vec<bool> = all.keys().map(|key| of(key)).collect();
            let new = all.into_iter().zip(of);
            Value::Object(new.map(|((k, v), of)| (k, odd(v, of))).collect())
        }
        other => other,
    }
}

/// `used` with as many models as there are colours: which of more go without one
/// hangs on what each of the two has drawn before.
pub(crate) fn few_models(mut used: Value) -> Value {
    for rows in used.as_object_mut().unwrap().values_mut() {
        if let Some(rows) = rows.as_array_mut() {
            rows.retain(|r| {
                !["m-seven", "m-eight", "m-nine"]
                    .iter()
                    .any(|m| r["model"] == *m)
            });
        }
    }
    used
}

/// Odd names and texts, in all that the board holds of the factory.
async fn odd_board(both: &Both) {
    use crate::pages_frozen::{acts, full_status, full_usage};
    let app = &both.r.w.app;
    app.draw_at(crate::pages_frozen::NOW);
    app.set_status(serde_json::from_value(odd(full_status(), false)).unwrap());
    let now = crate::pages_frozen::NOW;
    let used = few_models(full_usage());
    let usage = serde_json::from_value(odd(used, false)).unwrap();
    app.set_usage(usage, now - 20).unwrap();
    let mut all = acts();
    for act in &mut all {
        act.detail = act.detail.replace(BAD, NASTY);
    }
    app.board().set_activity(all, now - 20);
    let mut known = app.board().known.lock().unwrap().clone();
    known.factories.insert(ODD.to_owned());
    known.endpoints = vec![settings::view::Endpoint {
        pool: NASTY_OF_ALL.to_owned(),
        url: format!("https://gateway.example.org/{NASTY_OF_ALL}"),
        models: vec![NASTY_OF_ALL.to_owned()],
    }];
    app.set_known(known);
    app.synced(FACTORY, queue_of(|n| format!("{NASTY} {n}")), vec![9])
        .await
        .unwrap();
    app.note(FACTORY, NASTY);
    let text = format!(
        "What waits:\n\n- #9 https://github.com/{REPO}/pull/9 {NASTY} choices: {NASTY} | Leave it\n"
    );
    let store = &both.r.w.store;
    let mut held = store.waits(FACTORY).unwrap();
    held.record(workshop_sessions::waits_of(&text, net::now()));
    store.set_waits(FACTORY, &held).unwrap();
}

// --- the chat's windows ---------------------------------------------------------

/// A chat whose queue is not read any more, while another window has control:
/// what it shows, and each press from a window without control, which names who
/// has it.
#[tokio::test]
async fn a_window_without_control_is_told_the_same_by_both() {
    let mut found = Found::default();
    for who in EVERYBODY {
        let mut both = Both::of(who).await;
        let app = &both.r.w.app;
        app.board().paused(FACTORY, format!("the board: {NASTY}"));
        app.note(FACTORY, NASTY);
        let cookies = both.cookies(Site::Chat).await;
        let here = (Site::Chat, FACTORY);
        let first = [("x-viewer", "w9123456789abcdef01234567")];
        let take = format!("/api/{FACTORY}/control");
        let asked = (Handler::Control, "POST", take.as_str());
        let got = both.ask_at(here, asked, &cookies, &first).await;
        found.keep(who, &got);
        for route in core_routes(Site::Chat) {
            let path = route.registration.prefix.as_str();
            if !path.contains("{factory}") || path.contains("{n}") {
                continue;
            }
            let posts = route.registration.methods.admits("POST");
            let path = path.replace("{factory}", FACTORY).replace("{id}", "1");
            if !posts {
                let asked = (route.handler, "GET", path.as_str());
                let got = same(&mut both, here, asked, &[], &cookies).await;
                found.keep(who, &got);
                continue;
            }
            if route.handler == Handler::Control {
                continue;
            }
            for says in [
                r#"{"text": "Take 9 first.", "key": "k-1"}"#,
                r#"{"issue": 1260}"#,
                r#"{"kind": "pin", "pin": {"issue": 9}, "at": 0}"#,
            ] {
                both.says = says;
                let asked = (route.handler, "POST", path.as_str());
                let got = same(&mut both, here, asked, &[], &cookies).await;
                found.keep(who, &got);
            }
        }
        found.over(both).await;
    }
    found.same();
    found.met(&[
        "\"status\":423",
        "has control of this chat.",
        "\"holder\":\"Viewer",
        "\"paused\":\"the board: zebra",
    ]);
}

// --- an annex's view ------------------------------------------------------------

const TAG: &str = "v1.1.0-beta.2";
/// A label that would leave the bar, as long as a manifest may have one.
pub(crate) const LABEL: &str = "Q\"'><b>&amp;</script>";

/// A copy of Obeya's views in `dir`, as `industry annex apply` leaves it: a room
/// that opens as a page and a wall that the bar frames.
fn copies_in(dir: &Path) -> PathBuf {
    use settings::view::annex::sha256sum_of;
    let views = dir.join("views");
    let mut set = Vec::new();
    for (name, open, order) in [("room", "page", 450), ("wall", "dock", 460)] {
        let folder = views.join("obeya/plugin").join(name);
        std::fs::create_dir_all(folder.join("dist/view")).unwrap();
        let manifest = json!({"name": name, "label": LABEL, "views": [
            {"id": name, "entry": "dist/view/index.html", "open": open, "order": order}]});
        let mut index = String::new();
        for (file, body) in [
            ("dist/view/index.html", "<!doctype html>\n".to_owned()),
            ("dist/view/room.js", "export {};\n".to_owned()),
            ("tehas-plugin.json", manifest.to_string()),
        ] {
            std::fs::write(folder.join(file), &body).unwrap();
            index += &format!("{}  {file}\n", sha256sum_of(body.as_bytes()));
        }
        std::fs::write(folder.join("tehas-package.sha256"), &index).unwrap();
        set.push(json!({"name": name, "package_sha256": sha256sum_of(index.as_bytes())}));
    }
    let set = json!({"annex": "obeya", "tag": TAG, "annex_release": "1.1", "plugins": set});
    std::fs::write(views.join("obeya.set.json"), set.to_string()).unwrap();
    views
}

/// Both in front of a factory with Obeya, a copy of whose views is vouched for.
async fn with_views(who: Who, dir: &TestDir) -> Both {
    let _ = settings_with(dir, &[], None);
    let repo = dir.join("repo");
    std::fs::write(repo.join("release.pub"), b"key").unwrap();
    let file = repo.join("industry.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let release = format!("\n[annex.obeya.release]\ntag = \"{TAG}\"\nkey = \"release.pub\"\n");
    std::fs::write(&file, text + &release).unwrap();
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));
    let views = copies_in(dir);
    // Nothing here asks at the door.
    let door = std::net::SocketAddr::from(([127, 0, 0, 1], 9));
    let w = Workshop::read_with_lists(&[FACTORY], ViewListAnnexes::of(&s, &repo), door).await;
    w.0.app.annex_views_in(views.clone());
    Both::in_front_of(w, who, &views).await
}

/// The page that frames a view, the bar that leads to it or frames one itself,
/// and the view's own files.
#[tokio::test]
async fn a_framed_view_is_the_same_from_both() {
    let mut found = Found::default();
    for who in EVERYBODY {
        let dir = TestDir::new("inside-states-views");
        let mut both = with_views(who, &dir).await;
        both.aside = &[
            &VIEW_KEEPS_ITS_QUERY,
            &VIEW_NOT_THEIRS,
            &VIEW_OF_NOTHING_THEIRS,
        ];
        let cookies = both.cookies(Site::Landing).await;
        let at = |f: &str| (Site::Landing, f.to_owned());
        for path in [
            "/v/obeya/room".to_owned(),
            format!("/v/obeya/room?factory={FACTORY}"),
            format!("/v/obeya/room?factory={OFF}"),
            "/v/obeya/room?factory=no-such".to_owned(),
            "/v/obeya/room?factory=".to_owned(),
            "/v/obeya/room?factory=%22%3E%3Cb%3E".to_owned(),
            format!("/v/obeya/wall?factory={FACTORY}"),
            format!("/v/obeya/hall?factory={FACTORY}"),
            format!("/v/memo/room?factory={FACTORY}"),
        ] {
            let (site, f) = at(FACTORY);
            let asked = (Handler::ViewPage, "GET", path.as_str());
            let got = same(&mut both, (site, &f), asked, &[], &cookies).await;
            found.keep(who, &got);
        }
        for (handler, path) in [
            (Handler::Landing, "/".to_owned()),
            (Handler::FactoryPage, format!("/factory/{FACTORY}")),
            (
                Handler::MilestonesPage,
                format!("/factory/{FACTORY}/milestones"),
            ),
            (Handler::ShellTicketPage, format!("/f/{FACTORY}/t/9")),
        ] {
            let asked = (handler, "GET", path.as_str());
            let got = same(&mut both, (Site::Landing, FACTORY), asked, &[], &cookies).await;
            found.keep(who, &got);
        }
        let site = "obeya-view.example.org";
        for path in [
            "/",
            "/plugin/room/dist/view/index.html",
            "/plugin/room/dist/view/room.js",
            "/plugin/room/dist/view/none.js",
            "/plugin/room/tehas-plugin.json",
            "/_v/0000000000000000/plugin/room/dist/view/room.js",
        ] {
            for more in [&[][..], &[("sec-fetch-mode", "navigate")]] {
                let asked = (Handler::ViewPage, "GET", path);
                let got = both
                    .ask_on((site, FACTORY), asked, &[None, None], more)
                    .await;
                found.keep(Who::Operator, &got);
            }
        }
        found.over(both).await;
    }
    found.same();
    found.met(&[
        "<tehas-plugin-view class=\"plugin-page-view\"",
        "<tehas-plugin-view class=\"shell-nav-view\"",
        "/v/obeya/room?factory=",
        "Q&quot;&#39;&gt;&lt;b&gt;",
    ]);
}

/// What a press of `handler` says that is taken of who may press.
pub(crate) fn good(handler: Handler) -> &'static str {
    match handler {
        Handler::PressMilestone => r#"{"action": "pull", "epic": 40, "into": "next"}"#,
        Handler::TicketAct => r#"{"kind": "log", "text": "A note.", "key": "log-1"}"#,
        Handler::Say => r#"{"text": "Take 9 first.", "key": "k-1"}"#,
        Handler::PressWait => r#"{"issue": 1260}"#,
        Handler::MoveQueue => r#"{"kind": "pin", "pin": {"issue": 9}, "at": 0}"#,
        _ => "{}",
    }
}

/// Asks both for every route of each site, by the first method that it takes, of
/// each of `names` where it is of one factory and else once. The sign-out is left out,
/// which ends the sign-in of the rest. Each press says what is taken of who may press.
/// Gives the two answers at each route of [`FACTORY`].
pub(crate) async fn whole(
    found: &mut Found,
    both: &mut Both,
    cookies: &[[Option<String>; 2]; 3],
    names: &[&str],
) -> BTreeMap<String, [Got; 2]> {
    let who = both.who;
    let mut said = BTreeMap::new();
    for (site, cookies) in Site::ALL.into_iter().zip(cookies) {
        for route in core_routes(site) {
            let named = route.registration.prefix.as_str().contains("{factory}");
            if route.handler == Handler::AuthSignout {
                continue;
            }
            for f in &names[..if named { names.len() } else { 1 }] {
                let (method, mut path) = request_of(&route, f);
                if route.handler == Handler::Events {
                    path += "?viewer=w0123456789abcdef01234567";
                }
                let asked = (route.handler, method, path.as_str());
                both.says = good(route.handler);
                let got = same(both, (site, f), asked, &[], cookies).await;
                both.says = "{}";
                found.keep(who, &got);
                if *f == FACTORY {
                    let at = format!("{site:?} {method} {:?}", route.handler);
                    said.insert(at, got);
                }
            }
        }
    }
    said
}

/// What of a factory is for a person who may read it, also where its repository is
/// public.
const FOR_ITS_READERS: [&str; 20] = [
    "Landing GET ChatRedirect",
    "Landing POST PressMilestone",
    "Landing GET TicketJson",
    "Landing GET TicketEvents",
    "Landing POST TicketAct",
    "Chat GET ChatPage",
    "Chat GET TicketJson",
    "Chat GET TicketEvents",
    "Chat POST TicketAct",
    "Chat GET Lines",
    "Chat GET Events",
    "Chat GET Queue",
    "Chat POST MoveQueue",
    "Chat GET Waits",
    "Chat POST PressWait",
    "Chat POST Say",
    "Chat POST Control",
    "Host GET TicketJson",
    "Host GET TicketEvents",
    "Host POST TicketAct",
];

/// What anybody reads of a public one.
const FOR_ANYBODY: [&str; 10] = [
    "Landing GET FactoryPage",
    "Landing GET FactoryUsage",
    "Landing GET FactoryLive",
    "Landing GET MilestonesPage",
    "Landing GET MilestonesJson",
    "Landing GET ReleasesPage",
    "Landing GET ReleasesJson",
    "Landing GET ShellTicketPage",
    "Chat GET ChatTicketPage",
    "Host GET HostTicketPage",
];

/// Whether `at` is a press of one factory.
fn pressed(at: &str) -> bool {
    at.contains(" POST ") && FOR_ITS_READERS.contains(&at)
}

/// Whom the code host refuses the question who may read the repository hears the same
/// from both, at each try, and stays signed in at both. Of a private one it is the
/// refusal of the workshop's own page, on every page. A public one opens for them where
/// it does for anybody, and what is for its readers does not. Every press of either is
/// told that the right could not be checked.
async fn refused_by_the_code_host(who: Who) {
    let mut found = Found::default();
    let mut both = Both::of(who).await;
    let cookies = both.signed_in().await;
    know_nobodys(&both);
    both.r.persons.facts_fail(Some(Outcome::Forbidden));
    both.aside = &[&PRESS_AWAITED];
    let private = who != Who::Guest;
    let shut: BTreeSet<_> = FOR_ITS_READERS
        .into_iter()
        .chain(FOR_ANYBODY.into_iter().filter(|_| private))
        .filter(|at| !pressed(at))
        .collect();
    for turn in 0..3 {
        let names = &[FACTORY, NOBODYS][..if turn == 0 { 2 } else { 1 }];
        let said = whole(&mut found, &mut both, &cookies, names).await;
        let refused = said
            .iter()
            .filter(|(_, said)| said.iter().all(|got| got.status == 403));
        let refused: BTreeSet<_> = refused.map(|(at, _)| at.as_str()).collect();
        assert_eq!(refused, shut, "{who:?}, turn {turn}");
        // No press is refused for what it says, or for the list of the factory.
        let presses: Vec<_> = said.iter().filter(|(at, _)| pressed(at)).collect();
        assert_eq!(presses.len(), 8, "{who:?}, turn {turn}");
        for (at, said) in presses {
            for (got, status) in said.iter().zip([502, 503]) {
                let why = "What your account may do could not be checked.";
                assert!(
                    got.status == status && got.body.contains(why),
                    "{who:?}, turn {turn}: {at}: {got:?}"
                );
            }
        }
        for at in FOR_ANYBODY.into_iter().filter(|_| !private) {
            let said = said[at].each_ref().map(|got| got.status);
            assert_eq!(said, [200; 2], "{who:?}, turn {turn}: {at}");
        }
    }
    let cookies = both.cookies(Site::Landing).await;
    let asked = (Handler::Landing, "GET", "/");
    let got = same(&mut both, (Site::Landing, FACTORY), asked, &[], &cookies).await;
    assert!(got.iter().all(|got| got.status == 200), "{got:?}");
    found.over(both).await;
    found.same();
    found.met(&["GitHub does not let you read the repository"]);
}

#[tokio::test]
async fn whom_the_code_host_refuses_hears_the_same_from_both() {
    refused_by_the_code_host(Who::Operator).await;
}

/// The same of a reader who is no operator.
#[tokio::test]
async fn a_reader_whom_the_code_host_refuses_hears_the_same_from_both() {
    refused_by_the_code_host(Who::Reader).await;
}

/// The same of a public repository.
#[tokio::test]
async fn whom_the_code_host_refuses_hears_the_same_of_a_public_one_from_both() {
    refused_by_the_code_host(Who::Guest).await;
}

/// The presses that the refusal above keeps out are such as are done: each is taken of
/// the same person, by either way, once the code host answers of them. The one on the
/// milestones comes past every question of right and of form, to a workshop that has no
/// way to them here.
#[tokio::test]
async fn whom_the_code_host_answers_again_presses_by_both() {
    let mut not = Vec::new();
    for (side, name) in ["workshop", "program"].into_iter().enumerate() {
        let both = Both::of(Who::Operator).await;
        let cookies = both.signed_in().await;
        for facts in [Some(Outcome::Forbidden), None] {
            let refused = facts.is_some();
            both.r.persons.facts_fail(facts);
            for (site, cookies) in Site::ALL.into_iter().zip(&cookies) {
                for route in core_routes(site) {
                    let (method, path) = request_of(&route, FACTORY);
                    if !pressed(&format!("{site:?} {method} {:?}", route.handler)) {
                        continue;
                    }
                    let says = good(route.handler);
                    let got = both.press((side, site), &path, &cookies[side], says).await;
                    let want = match route.handler {
                        _ if refused => [502, 503][side],
                        Handler::PressMilestone => 503,
                        _ => 200,
                    };
                    let why = match refused {
                        true => "What your account may do could not be checked.",
                        false => "GitHub is not set up here",
                    };
                    let there = want == 200 || got.body.contains(why);
                    if got.status != want || !there {
                        not.push(format!("{name}: {site:?} {:?}: {got:?}", route.handler));
                    }
                }
            }
        }
        both.program.stop().await;
    }
    assert!(not.is_empty(), "{}", not.join("\n"));
}
