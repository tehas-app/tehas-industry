//! What Obeya's routes read out of tickets and releases, with no network,
//! clock or store (`workshop_sync::obeya`).

use std::collections::{BTreeMap, BTreeSet};

use factory_api::Preview;
use queue::milestone::{self as ms, Version};
use queue::release::{Slot, Stage};
use queue::ticket::{self, Hold, Ticket};
use queue::{Epic, Item, Order, Pin, State, View};
use serde_json::{Value, json};
use workshop_sync::milestones::{Shown, View as Milestones};
use workshop_sync::obeya::{
    self, Admit, AnnexKeys, Ask, Asks, Grant, Grants, Machine, ObeyaAccess, Rows,
};

// The 1.x reads of an issue these tests are written in, as the sync reads
// them through the board (I4 slice 18), handed to Obeya's readers of the
// sync's `WorkItem`.

fn w(i: &Value) -> tehas_ports::WorkItem {
    crate::support::item(i)
}

fn open_ask(i: &Value, n: u64, who: &Machine, writers: &BTreeSet<String>) -> Option<Ask> {
    obeya::item_open_ask(&w(i), n, who, writers)
}

fn ask_candidates(i: &Value, n: u64, who: &Machine) -> BTreeSet<String> {
    obeya::item_ask_candidates(&w(i), n, who)
}

fn millwright_acts(i: &Value, n: u64) -> Vec<Value> {
    obeya::item_millwright_acts(&w(i), n)
}

fn open_pulls(i: &Value) -> Vec<u64> {
    obeya::item_open_pulls(&w(i))
}

/// A ticket's row, its `labels` the fixture's label names as GitHub's
/// adapter fills them from the site. tehas's World makes them from the
/// marks, in its own words, so it cannot hold a name that is no mark.
fn ticket_row(n: u64, i: &Value, r: &Rows) -> Value {
    let mut item = w(i);
    item.ticket.digest.labels = i["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect();
    obeya::ticket_row(n, &item, r)
}

fn urgent_of(i: &Value, view: &View, n: u64, managed: bool) -> bool {
    obeya::urgent_of(&w(i), view, n, managed)
}

fn release_tracker(i: &Value) -> bool {
    obeya::release_tracker(&w(i))
}

fn in_own_milestone(i: &Value) -> bool {
    obeya::in_own_milestone(&w(i))
}

fn items_of(open: &BTreeMap<u64, Value>) -> BTreeMap<u64, tehas_ports::WorkItem> {
    open.iter()
        .map(|(n, i)| {
            let mut i = i.clone();
            i["number"] = json!(n);
            (*n, w(&i))
        })
        .collect()
}

fn not_placed(open: &BTreeMap<u64, Value>) -> BTreeSet<u64> {
    obeya::not_placed(&items_of(open))
}

fn board_of(
    order: &Order,
    view: &View,
    open: &BTreeMap<u64, Value>,
    managed: bool,
    slots: &queue::release::Slots,
) -> queue::release::Board {
    obeya::board_of(order, view, &items_of(open), managed, slots)
}

fn v(major: u64, minor: u64) -> Version {
    Version {
        major,
        minor,
        patch: 0,
    }
}

fn title(major: u64, minor: u64) -> String {
    let ver = v(major, minor);
    ms::title(ver, &ms::next_name(&[], ver))
}

fn shown(number: u64, minor: u64) -> Shown {
    Shown {
        number,
        title: title(0, minor),
        version: format!("0.{minor}"),
        open_issues: 0,
        closed_issues: 0,
        epics: Vec::new(),
    }
}

/// Current 0.10, next 0.11 and the backlog 0.12.
fn milestones() -> Milestones {
    Milestones {
        repo: "acme/acme-web".into(),
        latest: Some("0.10.0".into()),
        current: Some(shown(2, 10)),
        next: Some(shown(3, 11)),
        backlog: Some(shown(4, 12)),
        ..Milestones::default()
    }
}

fn comment(body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "url": "https://github.com/acme/acme-web/issues/1#issuecomment-1",
        "author": {"login": "acme-bot"},
        "editor": null,
        "body": body,
    })
}

/// A comment by `login`.
fn said_by(login: &str, body: &str) -> Value {
    let mut c = comment(body);
    c["author"]["login"] = json!(login);
    c
}

/// Logins known to write to the repository.
fn writers(logins: &[&str]) -> BTreeSet<String> {
    logins.iter().map(|l| l.to_string()).collect()
}

fn issue(n: u64, labels: &[&str], comments: Vec<Value>) -> Value {
    json!({
        "number": n,
        "title": format!("Issue {n}"),
        "state": "OPEN",
        "url": format!("https://github.com/acme/acme-web/issues/{n}"),
        "createdAt": "2026-11-04T08:40:00Z",
        "body": "What it asks for.",
        "author": {"login": "jules"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": comments},
        "timelineItems": {"nodes": []},
    })
}

fn ask(n: u64) -> String {
    format!(
        "<!-- tehas:millwright issue={n} action=ask -->\n\
         _Millwright, read by the model `m`._\n\n\
         **Decision:** ask a person before going on.\n\n\
         The tests disagree.\n\n\
         **The question**\n\n\
         > Per account,\n\
         > or per address?\n\n\
         **The answers I see**\n\n\
         - Per account\n\
         - Per address\n\n\
         Reply in a comment."
    )
}

const SIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A comment with its markers as values of the port's own type, beside its
/// words.
fn with(mut c: Value, markers: Value) -> Value {
    c["markers"] = markers;
    c
}

/// The millwright's ask of ticket `n`: its words, and its marker as a value.
fn asked(n: u64) -> Value {
    with(
        comment(&ask(n)),
        json!([{"millwright": {"issue": n, "action": "ask"}}]),
    )
}

/// A millwright act of ticket `n`, its marker as a value beside a word.
fn acted(login: &str, n: u64, action: &str) -> Value {
    with(
        said_by(login, "x"),
        json!([{"millwright": {"issue": n, "action": action}}]),
    )
}

/// A park of ticket `n` under `login`, its marker as a value.
fn park_by(login: &str, n: u64) -> Value {
    with(
        said_by(login, "Stopped."),
        json!([{"park": {"issue": n, "step": "build", "kind": "stop", "sig": SIG}}]),
    )
}

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

/// Loose 431 and 432, epic 405 with 406 running and 407 to start.
fn view() -> View {
    View {
        epics: BTreeMap::from([(
            405,
            Epic {
                epic: 405,
                title: "The epic".into(),
                parts: vec![item(406, State::Running), item(407, State::CanStart)],
            },
        )]),
        loose: BTreeMap::from([
            (431, item(431, State::CanStart)),
            (432, item(432, State::NeedsApproval)),
        ]),
        releases: BTreeMap::from([(431, v(0, 10)), (405, v(0, 11))]),
        ..View::default()
    }
}

fn order() -> Order {
    Order {
        priority: vec![Pin::Epic(405)],
        epics: vec![405],
        loose: vec![431, 432],
    }
}

#[test]
fn each_state_has_its_kind() {
    let hold = Hold {
        by: "jules".into(),
        reason: "wait".into(),
        waited_on: Vec::new(),
    };
    let cases = [
        (Ticket::Queued, "queued"),
        (Ticket::Running, "running"),
        (Ticket::Planning, "planning"),
        (Ticket::Refreshing, "refreshing"),
        (Ticket::Held(hold), "held"),
        (Ticket::Waits(vec![1]), "waits"),
        (Ticket::Blocked, "blocked"),
        (Ticket::Question, "question"),
        (Ticket::Phase("tehas:p-audit-review".into()), "phase"),
        (Ticket::NeedsPerson, "needs_person"),
        (Ticket::InReview, "in_review"),
        (Ticket::Done, "done"),
        (Ticket::NotReady, "not_ready"),
    ];
    for (t, k) in cases {
        assert_eq!(obeya::kind(&t), k);
    }
}

/// The millwright's login as the workshop knows it, from REST, and the
/// factory's: one App, which GraphQL names `acme-bot` on its comments.
fn who() -> Machine {
    Machine {
        millwright: "acme-bot[bot]".into(),
        factory: "acme-bot".into(),
    }
}

/// An open ticket that waits for a person, as the millwright reads answers
/// on it.
fn parked(n: u64, comments: Vec<Value>) -> Value {
    issue(n, &[ticket::NEEDS_PERSON], comments)
}

#[test]
fn an_ask_with_no_answer_after_it_is_open() {
    let i = parked(431, vec![comment("hello"), asked(431)]);
    assert_eq!(
        open_ask(&i, 431, &who(), &writers(&["acme-bot"])),
        Some(Ask {
            question: "Per account,\nor per address?".into(),
            options: vec!["Per account".into(), "Per address".into()],
        })
    );
}

#[test]
fn a_writers_comment_after_the_ask_answers_it() {
    let i = parked(431, vec![asked(431), said_by("Jules", "Per account.")]);
    assert_eq!(open_ask(&i, 431, &who(), &writers(&["jules"])), None);
    assert_eq!(ask_candidates(&i, 431, &who()), writers(&["jules"]));
}

#[test]
fn a_comment_of_someone_who_cannot_write_answers_nothing() {
    // The millwright passes over a reader's comment (facts.rs), so the ask
    // stays open, and a writer's comment would still be taken as the answer.
    let i = parked(431, vec![asked(431), said_by("passer-by", "Per address!")]);
    assert!(open_ask(&i, 431, &who(), &writers(&["jules"])).is_some());
    assert!(
        open_ask(&i, 431, &who(), &BTreeSet::new()).is_some(),
        "a login not known to write counts as not answering"
    );
    assert_eq!(ask_candidates(&i, 431, &who()), writers(&["passer-by"]));
}

#[test]
fn the_factorys_and_the_millwrights_own_comments_answer_nothing() {
    // Machine comments about another ticket: no answer, and nothing that
    // moves this ticket's ask on.
    let i = parked(
        431,
        vec![
            asked(431),
            park_by("acme-bot", 9),
            acted("acme-bot", 9, "retry"),
            comment("A plain word of the App's."),
        ],
    );
    assert!(open_ask(&i, 431, &who(), &writers(&["acme-bot"])).is_some());
    assert!(ask_candidates(&i, 431, &who()).is_empty());
}

#[test]
fn an_ask_the_millwright_has_moved_past_waits_on_nobody() {
    // The millwright reads an answer only to its last decision since the
    // last park (facts.rs): a later decision, or a park of the factory
    // after the ask, leaves the ask with no one to answer it.
    for later in [park_by("acme-bot", 431), acted("acme-bot", 431, "retry")] {
        let i = parked(
            431,
            vec![asked(431), later.clone(), said_by("jules", "Per account.")],
        );
        assert_eq!(open_ask(&i, 431, &who(), &BTreeSet::new()), None, "{later}");
        assert!(ask_candidates(&i, 431, &who()).is_empty(), "{later}");
    }
    // A new ask after a park waits again.
    let i = parked(431, vec![asked(431), park_by("acme-bot", 431), asked(431)]);
    assert!(open_ask(&i, 431, &who(), &BTreeSet::new()).is_some());
}

/// The App's login is read as it stands when the question is asked: an ask
/// that was nobody's is the millwright's once a sync read the login, in a
/// setup made before it (tehas-app/tehas-industry#3114).
#[test]
fn an_ask_is_the_millwrights_once_the_login_is_read() {
    let login = workshop_sessions::AppLogin::default();
    let setup = workshop_sync::ticket_chat::Setup {
        factory: "acme-web".into(),
        repo: "acme/acme-web".into(),
        tickets: settings::Tickets::Managed,
        markers: ["Jules".to_owned()].into(),
        machine: Machine {
            millwright: login.clone(),
            factory: login.clone(),
        },
    };
    let i = parked(431, vec![asked(431)]);
    let asks = || open_ask(&i, 431, &setup.machine, &BTreeSet::new()).is_some();
    assert!(!asks() && !setup.takes_from("acme-bot[bot]") && !setup.takes_from(""));
    login.learn("acme-bot[bot]");
    assert!(asks() && setup.takes_from("acme-bot[bot]"));
    assert!(setup.takes_from("jules") && !setup.takes_from("mona"));
}

#[test]
fn a_marker_counts_only_from_the_account_that_writes_it() {
    // The millwright takes a decision only from its own login and a park
    // only from the factory's (facts.rs). Here the factory has an App of
    // its own.
    let who = Machine {
        millwright: "acme-industry[bot]".into(),
        factory: "acme-factory".into(),
    };
    let mine = with(
        said_by("acme-industry", &ask(431)),
        json!([{"millwright": {"issue": 431, "action": "ask"}}]),
    );
    // A person who pastes the ask's marker asks nothing.
    let pasted = parked(431, vec![said_by("jules", &ask(431))]);
    assert_eq!(open_ask(&pasted, 431, &who, &BTreeSet::new()), None);
    // The millwright's ask, under the other App's login or a person's
    // pasted park after it, still waits.
    for after in [park_by("acme-bot", 431), park_by("jules", 431)] {
        let i = parked(431, vec![mine.clone(), after]);
        assert!(open_ask(&i, 431, &who, &BTreeSet::new()).is_some());
    }
    // The factory's own park ends it.
    let i = parked(431, vec![mine.clone(), park_by("acme-factory", 431)]);
    assert_eq!(open_ask(&i, 431, &who, &BTreeSet::new()), None);
    // A comment of either App answers nothing.
    let i = parked(
        431,
        vec![
            mine.clone(),
            said_by("acme-factory", "Starting."),
            said_by("acme-industry[bot]", "Noted."),
        ],
    );
    let all = writers(&["acme-factory", "acme-industry", "acme-industry[bot]"]);
    assert!(open_ask(&i, 431, &who, &all).is_some());
    assert!(ask_candidates(&i, 431, &who).is_empty());
    // Logins not known make no comment the machine's.
    assert_eq!(
        open_ask(
            &parked(431, vec![mine]),
            431,
            &Machine::default(),
            &BTreeSet::new()
        ),
        None
    );
}

#[test]
fn an_ask_is_open_only_while_the_millwright_reads_answers_on_the_ticket() {
    // facts.rs reads an open ticket that waits for a person and that no
    // cycle, planning session or start owns. A hold leaves the ask open:
    // the answer is read once the hold lifts.
    let open = |labels: &[&str]| {
        let i = issue(431, labels, vec![asked(431)]);
        open_ask(&i, 431, &who(), &BTreeSet::new()).is_some()
    };
    assert!(open(&[ticket::NEEDS_PERSON]));
    assert!(open(&[ticket::NEEDS_PERSON, "bug"]));
    assert!(!open(&[]), "not waiting for a person");
    for busy in [
        ticket::RUNNING,
        ticket::READY,
        ticket::PLAN,
        ticket::PLANNING,
        ticket::REFINE,
    ] {
        assert!(!open(&[ticket::NEEDS_PERSON, busy]), "{busy}");
    }
    let mut closed = parked(431, vec![asked(431)]);
    closed["state"] = json!("CLOSED");
    assert_eq!(open_ask(&closed, 431, &who(), &BTreeSet::new()), None);
    assert!(ask_candidates(&closed, 431, &who()).is_empty());
}

#[test]
fn an_ask_about_another_ticket_is_not_this_ones() {
    let i = parked(431, vec![comment(&ask(9))]);
    assert_eq!(open_ask(&i, 431, &who(), &writers(&["acme-bot"])), None);
}

/// A preview as the factory lists it.
fn preview(number: u64, state: &str, url: Option<&str>) -> Preview {
    Preview {
        number,
        state: state.into(),
        url: url.map(str::to_owned),
    }
}

/// An issue GitHub links pull requests to, as `nodes` lists them.
fn linked(n: u64, prs: Vec<Value>) -> Value {
    let mut i = issue(n, &[ticket::AWAITING_MERGE], vec![]);
    i["closedByPullRequestsReferences"] = json!({ "nodes": prs });
    i
}

#[test]
fn the_open_pull_requests_are_read_from_either_read_of_the_issue() {
    // The queue's read lists open ones alone, with no state.
    let synced = linked(431, vec![json!({"number": 512}), json!({"number": 513})]);
    assert_eq!(open_pulls(&synced), [512, 513]);
    // A ticket page's read says each one's.
    let read = linked(
        431,
        vec![
            json!({"number": 500, "state": "MERGED", "mergedAt": "2026-11-01T00:00:00Z"}),
            json!({"number": 501, "state": "CLOSED"}),
            json!({"number": 512, "state": "OPEN"}),
        ],
    );
    assert_eq!(open_pulls(&read), [512]);
    assert!(open_pulls(&issue(431, &[], vec![])).is_empty());
}

#[test]
fn a_tickets_preview_is_its_pull_requests_as_the_factory_lists_it() {
    let list = [
        preview(512, "serving", Some("https://uat-512.acme.example/")),
        preview(511, "building", None),
    ];
    assert_eq!(
        obeya::preview_of(Some(&list), &[512]),
        json!({"url": "https://uat-512.acme.example/", "state": "serving"})
    );
    assert_eq!(
        obeya::preview_of(Some(&list), &[511]),
        json!({"url": null, "state": "building"}),
        "a preview not up has no address"
    );
    assert_eq!(
        obeya::preview_of(Some(&list), &[499, 511]),
        json!({"url": null, "state": "building"}),
        "the first pull request the factory lists one for"
    );
    assert_eq!(obeya::preview_of(Some(&list), &[499]), Value::Null);
    assert_eq!(obeya::preview_of(Some(&list), &[]), Value::Null);
    // The factory did not say, or said what did not read: no ticket has one.
    assert_eq!(obeya::preview_of(None, &[512]), Value::Null);
    assert_eq!(obeya::preview_of(Some(&[]), &[512]), Value::Null);
}

#[test]
fn the_millwrights_acts_are_told_in_obeyas_words() {
    let i = issue(
        431,
        &[],
        vec![
            acted("acme-bot", 431, "retry"),
            acted("acme-bot", 431, "change"),
            acted("acme-bot", 431, "person"),
            asked(431),
            comment("A person's word."),
            acted("acme-bot", 9, "retry"),
        ],
    );
    let what: Vec<String> = millwright_acts(&i, 431)
        .iter()
        .map(|a| a["what"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        what,
        [
            "The millwright asked the factory to try again.",
            "The millwright asked the factory to try again, working differently.",
            "The millwright left this to a person.",
            "The millwright asks: Per account,\nor per address?",
        ]
    );
    let mut i = issue(431, &[], vec![asked(431)]);
    i["body"] = json!("What it asks.\n\n## Decisions by millwright (2026-11-18)\n\nNone.");
    let acts = millwright_acts(&i, 431);
    assert_eq!(
        acts[0],
        json!({"what": "The millwright changed the ticket's text.", "at": null})
    );
    assert_eq!(acts.len(), 2);
    i["body"] = json!("It says Decisions by millwright in a sentence.");
    assert_eq!(millwright_acts(&i, 431).len(), 1);
}

#[test]
fn no_act_of_the_millwright_goes_untold() {
    let i = issue(
        431,
        &[],
        vec![
            with(
                comment("Outside."),
                json!([{"millwright": {"issue": 431, "action": "finish"}}]),
            ),
            with(
                comment("Yes."),
                json!([{"millwright": {"issue": 431, "action": "answer"}}]),
            ),
            // A marker that does not read is told as the millwright's word.
            with(
                comment("x"),
                json!([{"millwright": {"issue": 431, "action": "split"}}]),
            ),
            with(
                comment("A note first."),
                json!([{"millwright": {"issue": 431, "action": "retry"}}]),
            ),
            // The adapter's reader of markers takes no line to be the
            // decision's (slice 14).
            with(
                comment("Asked."),
                json!([{"millwright": {"issue": 431, "action": "ask"}}]),
            ),
        ],
    );
    let what: Vec<String> = millwright_acts(&i, 431)
        .iter()
        .map(|a| a["what"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        what,
        [
            "The millwright asked the factory to finish this as it is, since what failed is outside the change.",
            "The millwright answered the factory's question.",
            "The millwright commented on this.",
            "The millwright asked the factory to try again.",
            "The millwright asks a question.",
        ]
    );
}

#[test]
fn tehas_and_industry_labels_are_not_shown() {
    let labels: BTreeSet<String> = ["bug", "tehas:ready", "industry:held", "ui"]
        .map(str::to_owned)
        .into();
    assert_eq!(obeya::shown_labels(&labels), ["bug", "ui"]);
}

#[test]
fn a_tehas_label_industry_does_not_know_is_shown_by_its_name() {
    let labels: BTreeSet<String> = [
        "bug",
        "epic",
        "tehas:p-audit-review",
        "tehas:ready",
        "tehas:new",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(
        obeya::shown_labels(&labels),
        ["bug", "epic", "tehas:new", "tehas:p-audit-review"]
    );
}

#[test]
fn a_tickets_row_says_its_state_its_epic_and_what_is_urgent() {
    let view = view();
    let order = order();
    let who = who();
    let none = BTreeSet::new();
    let list = [preview(
        512,
        "serving",
        Some("https://uat-512.acme.example/"),
    )];
    let rows = Rows {
        view: &view,
        order: &order,
        next: &[431, 432],
        managed: true,
        machine: &who,
        writers: &none,
        previews: Some(&list),
    };
    let row = ticket_row(432, &issue(432, &["bug"], vec![]), &rows);
    assert_eq!(row["state"]["kind"], "not_ready");
    assert_eq!(row["urgent"], true, "{row}");
    assert_eq!(row["pinned"], false);
    assert_eq!(row["labels"], json!(["bug"]));
    assert_eq!(row["queue"], "NeedsApproval");
    assert_eq!(row["release"], Value::Null);
    assert_eq!(row["place"], 2, "second in the start order");
    assert_eq!(row["preview"], Value::Null, "no pull request");
    assert_eq!(row["pulls"], json!([]));

    // A label whose name is outside tehas's mark-name rule is shown by its
    // name (Decided 130's `labels`), and still decides nothing.
    let row = ticket_row(432, &issue(432, &["bug", "won't fix"], vec![]), &rows);
    assert_eq!(row["labels"], json!(["bug", "won't fix"]), "{row}");
    assert_eq!(row["urgent"], true, "the urgency is the marks' alone");

    let row = ticket_row(
        407,
        &issue(407, &[ticket::NEEDS_PERSON], vec![asked(407)]),
        &rows,
    );
    assert_eq!(
        row["state"]["kind"], "needs_person",
        "the ticket waits for a person"
    );
    // An epic's order only ranks: the part before it is no wait.
    assert_eq!(row["waits"], json!([]));
    assert_eq!(row["epic"], json!({"epic": 405, "part": 2}));
    assert_eq!(row["pinned"], true, "its epic is pinned");
    assert_eq!(row["asked"], true);
    assert_eq!(row["labels"], json!(["needs-human-attention"]));
    assert_eq!(row["place"], Value::Null, "not in the start order");

    let row = ticket_row(405, &issue(405, &["epic"], vec![]), &rows);
    assert_eq!(row["isEpic"], true);
    assert_eq!(row["parts"], json!([406, 407]));
    assert_eq!(row["release"], "0.11.0");

    let row = ticket_row(431, &linked(431, vec![json!({"number": 512})]), &rows);
    assert_eq!(row["state"]["kind"], "in_review");
    assert_eq!(
        row["pulls"],
        json!([512]),
        "a search by its number finds it"
    );
    assert_eq!(
        row["preview"],
        json!({"url": "https://uat-512.acme.example/", "state": "serving"})
    );
    let unsaid = Rows {
        previews: None,
        ..rows
    };
    let row = ticket_row(431, &linked(431, vec![json!({"number": 512})]), &unsaid);
    assert_eq!(row["preview"], Value::Null, "the factory did not say");
}

#[test]
fn a_waiting_approval_alone_is_not_urgent() {
    let view = view();
    assert!(!urgent_of(&issue(432, &[], vec![]), &view, 432, true));
    assert!(urgent_of(
        &issue(432, &["urgent"], vec![]),
        &view,
        432,
        true
    ));
}

#[test]
fn the_slots_are_current_next_and_the_backlog() {
    let r = obeya::releases_of(&milestones()).unwrap();
    assert_eq!(r.slots.current, Some(v(0, 10)));
    assert_eq!(r.slots.next, v(0, 11));
    assert_eq!(r.slots.backlog, v(0, 12));
    assert_eq!(r.shown[&Slot::Current].number, 2);
    assert_eq!(r.shown[&Slot::Backlog].number, 4);
    assert_eq!(r.milestone(v(0, 11)).map(|m| m.number), Some(3));
}

#[test]
fn an_extra_milestone_between_next_and_the_backlog_is_no_slot() {
    let m = Milestones {
        later: vec![shown(4, 12)],
        backlog: Some(shown(5, 13)),
        ..milestones()
    };
    let r = obeya::releases_of(&m).unwrap();
    assert_eq!(r.slots.backlog, v(0, 13));
    assert_eq!(r.slots.slot_of(v(0, 12)), None);
    assert_eq!(r.milestone(v(0, 12)).map(|m| m.number), Some(4));
}

#[test]
fn milestones_kept_by_hand_have_no_slots() {
    let m = Milestones {
        hand: true,
        ..milestones()
    };
    assert!(obeya::releases_of(&m).is_none());
}

#[test]
fn too_few_milestones_are_no_slots() {
    let mut m = milestones();
    m.backlog = None;
    assert!(obeya::releases_of(&m).is_none());
    assert!(obeya::releases_of(&Milestones::default()).is_none());
}

#[test]
fn before_any_release_tag_there_is_no_current_and_next_is_0_1() {
    let m = Milestones {
        repo: "acme/acme-web".into(),
        latest: None,
        next: Some(shown(1, 1)),
        backlog: Some(shown(2, 2)),
        ..Milestones::default()
    };
    let r = obeya::releases_of(&m).unwrap();
    assert_eq!(r.slots.current, None);
    assert!(!r.shown.contains_key(&Slot::Current));
    assert_eq!(r.slots.next, v(0, 1));
    assert_eq!(r.slots.backlog, v(0, 2));
}

#[test]
fn a_prerelease_is_current_as_its_own_minor() {
    let m = Milestones {
        latest: Some("0.10.0-beta.4".into()),
        ..milestones()
    };
    let r = obeya::releases_of(&m).unwrap();
    assert_eq!(r.slots.current, Some(v(0, 10)));
    assert_eq!(r.slots.next, v(0, 11));
}

#[test]
fn the_board_shows_each_release_with_its_cap_and_its_units() {
    let view = view();
    let r = obeya::releases_of(&milestones()).unwrap();
    let open: BTreeMap<u64, Value> = [431, 432, 405, 406, 407]
        .into_iter()
        .map(|n| {
            let labels: &[&str] = if n == 432 { &["bug"] } else { &[] };
            (n, issue(n, labels, vec![]))
        })
        .collect();
    let board = board_of(&order(), &view, &open, true, &r.slots);
    let chosen = BTreeMap::from([(431, 2)]);
    let b = obeya::board_json(&board, &r, &view, &order(), &chosen, &BTreeMap::new());
    let slots = b["slots"].as_array().unwrap();
    assert_eq!(slots[0]["slot"], "current");
    assert_eq!(slots[0]["number"], 2);
    // Only next is capped.
    assert_eq!(slots[0]["cap"], Value::Null);
    assert_eq!(slots[1]["cap"], 10);
    assert_eq!(slots[2]["cap"], Value::Null);
    let current = &slots[0]["units"][0];
    assert_eq!(current["pin"], json!({"issue": 431}));
    assert_eq!(current["tickets"][0]["chosen"], true);
    let next = &slots[1]["units"][0];
    assert_eq!(next["pin"], json!({"epic": 405}));
    assert_eq!(next["frozen"], true);
    assert_eq!(next["pinned"], true);
    assert_eq!(next["tickets"][0]["stage"], "underway");
    assert_eq!(next["title"], "The epic");
    let backlog = &slots[2]["units"][0];
    assert_eq!(backlog["pin"], json!({"issue": 432}));
    assert_eq!(backlog["urgent"], true);
    assert_eq!(backlog["tickets"][0]["chosen"], false);
    assert!(b.get("live").is_none(), "current is the latest release's");
    assert_eq!(b["basis"], queue::release::basis(&board));
    assert_eq!(board.backlog[0].tickets[0].stage, Stage::Open);
}

#[test]
fn a_part_or_an_epics_issue_moves_the_epic() {
    let view = view();
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(406)), Pin::Epic(405));
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(405)), Pin::Epic(405));
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(431)), Pin::Issue(431));
    assert_eq!(obeya::unit_of(&view, &Pin::Epic(405)), Pin::Epic(405));
}

#[test]
fn a_filing_is_checked_before_anything_is_filed() {
    let ok = json!({"draft": "d-1", "kind": "idea", "title": "T", "body": "B",
                    "epic": 405, "subs": [{"title": "S", "body": "SB"}]});
    let f = obeya::filing(&ok).unwrap();
    assert_eq!(f.epic, Some(405));
    assert_eq!(f.subs, vec![("S".to_owned(), "SB".to_owned())]);
    assert!(!f.problem);

    let refused = |mut v: Value, key: &str, val: Value| {
        v[key] = val;
        obeya::filing(&v).unwrap_err()
    };
    assert_eq!(
        refused(ok.clone(), "kind", json!("problem")),
        "A problem is filed as one ticket, with no sub-tickets."
    );
    assert_eq!(
        refused(ok.clone(), "draft", json!("a b")),
        "The draft is not a draft id."
    );
    assert_eq!(
        refused(ok.clone(), "draft", json!("x".repeat(49))),
        "The draft is not a draft id."
    );
    assert_eq!(
        refused(ok.clone(), "kind", json!("wish")),
        "A ticket is an idea or a problem."
    );
    assert_eq!(
        refused(ok.clone(), "epic", json!("405")),
        "The epic is not a ticket number."
    );
    let many: Vec<Value> = (0..11).map(|_| json!({"title": "S", "body": ""})).collect();
    assert_eq!(
        refused(ok.clone(), "subs", json!(many)),
        "At most 10 sub-tickets are filed at once."
    );
    assert_eq!(
        refused(ok, "subs", json!([{"title": "S"}])),
        "Each sub-ticket needs a title and a text."
    );
    let problem = json!({"draft": "d", "kind": "problem", "title": "T", "body": "B"});
    assert!(obeya::filing(&problem).unwrap().problem);
}

#[test]
fn sub_tickets_into_an_epic_join_its_parts_and_a_new_idea_gets_a_parent() {
    let filing = |epic: Value, subs: usize| {
        let subs: Vec<Value> = (0..subs)
            .map(|_| json!({"title": "S", "body": "B"}))
            .collect();
        obeya::filing(
            &json!({"draft": "d", "kind": "idea", "title": "T", "body": "B",
            "epic": epic, "subs": subs}),
        )
        .unwrap()
    };
    let into = filing(json!(405), 2);
    assert!(obeya::joins_epic(&into));
    assert_eq!(
        obeya::sub_links(into.epic, true, &[43, 44]),
        [(405, 43), (405, 44)]
    );
    // One ticket into an epic is one sub-issue of it.
    let one = filing(json!(405), 0);
    assert!(!obeya::joins_epic(&one));
    assert_eq!(obeya::sub_links(one.epic, false, &[42]), [(405, 42)]);
    // A new idea with sub-tickets is a parent with its sub-issues.
    let new = filing(Value::Null, 2);
    assert!(!obeya::joins_epic(&new));
    assert_eq!(
        obeya::sub_links(new.epic, false, &[42, 43, 44]),
        [(42, 43), (42, 44)]
    );
    assert!(obeya::sub_links(None, false, &[42]).is_empty());
    assert!(obeya::sub_links(None, false, &[]).is_empty());
}

#[test]
fn an_epics_address_is_its_new_parts_neighbour() {
    assert_eq!(
        obeya::sibling_url("https://tracker.example/a/b/issues/43", 405),
        "https://tracker.example/a/b/issues/405"
    );
}

#[test]
fn obeyas_drafts_are_kept_apart_from_each_other() {
    assert_eq!(obeya::draft_id("d1", None), "obeya-p-d1");
    assert_eq!(obeya::draft_id("d1", Some(3)), "obeya-s3-d1");
    assert!(obeya::draft_id(&"x".repeat(48), Some(10)).len() <= 64);
    // A draft whose id looks like another's part files apart from it.
    assert_ne!(obeya::draft_id("a-1", None), obeya::draft_id("a", Some(1)));
    assert_ne!(
        obeya::draft_id("1-a", Some(1)),
        obeya::draft_id("a", Some(11))
    );
    assert_ne!(obeya::draft_id("s1-a", None), obeya::draft_id("a", Some(1)));
}

#[test]
fn a_release_tracker_is_named_by_a_version_and_lists_its_parts() {
    let tracker = json!({"title": "Release v0.10.0: exports",
                         "body": "## Parts\n\n1. [ ] #431 Export\n\n## Done when\n"});
    assert!(release_tracker(&tracker));
    let no_parts = json!({"title": "Release v0.10.0", "body": "What ships."});
    assert!(!release_tracker(&no_parts));
    let no_version = json!({"title": "The vision of v1", "body": "## Parts\n- #1"});
    assert!(!release_tracker(&no_version));
    let open = BTreeMap::from([(9, tracker), (10, no_parts)]);
    assert_eq!(not_placed(&open), BTreeSet::from([9]));
}

#[test]
fn an_issue_in_the_projects_own_milestone_is_not_placed() {
    let mut own = issue(7, &[], vec![]);
    own["milestone"] = json!({"number": 3, "title": "Q4 goals", "state": "OPEN"});
    let mut ours = issue(8, &[], vec![]);
    ours["milestone"] = json!({"number": 4, "title": title(0, 10), "state": "OPEN"});
    let mut closed = issue(9, &[], vec![]);
    closed["milestone"] = json!({"number": 5, "title": "Old goals", "state": "CLOSED"});
    let none = issue(10, &[], vec![]);
    assert!(in_own_milestone(&own));
    assert!(!in_own_milestone(&ours));
    assert!(!in_own_milestone(&closed));
    assert!(!in_own_milestone(&none));
    let open = BTreeMap::from([(7, own), (8, ours), (9, closed), (10, none)]);
    assert_eq!(not_placed(&open), BTreeSet::from([7]));
}

const POINT: &str = "Totals round to whole cents.";

#[test]
fn a_point_is_one_line_and_not_empty_or_too_long() {
    assert_eq!(
        obeya::point_of("  Totals round\n to   whole cents. ").unwrap(),
        POINT
    );
    assert_eq!(
        obeya::point_of(" \n\t").unwrap_err(),
        "There is nothing to add."
    );
    let long = "a".repeat(obeya::POINT_MAX + 1);
    assert_eq!(
        obeya::point_of(&long).unwrap_err(),
        "That is too long to add. Keep it to 500 characters."
    );
    let most = "é".repeat(obeya::POINT_MAX);
    assert_eq!(
        obeya::point_of(&most).unwrap(),
        most,
        "characters, not bytes"
    );
}

#[test]
fn the_heading_is_added_once_after_the_text() {
    let body = "Shaped with the ticket wizard.\n\nExport the list.\n\n";
    let once = obeya::append_agreed(body, POINT);
    assert_eq!(
        once,
        "Shaped with the ticket wizard.\n\nExport the list.\n\n## Agreed in the chat\n\n\
         - Totals round to whole cents.\n"
    );
    let twice = obeya::append_agreed(&once, "CSV first, PDF later.");
    assert_eq!(
        twice,
        format!("{once}- CSV first, PDF later.\n"),
        "the second point is a bullet under the same heading"
    );
    assert_eq!(twice.matches(obeya::AGREED).count(), 1);
}

#[test]
fn an_empty_text_gets_the_heading_and_the_bullet_alone() {
    assert_eq!(
        obeya::append_agreed("", POINT),
        "## Agreed in the chat\n\n- Totals round to whole cents.\n"
    );
    assert_eq!(
        obeya::append_agreed(" \n\n", POINT),
        "## Agreed in the chat\n\n- Totals round to whole cents.\n"
    );
}

#[test]
fn a_bullet_goes_under_the_heading_where_it_is_and_the_rest_stays() {
    let body = "Intro.\n\n## Agreed in the chat\n\n- First.\n\n## Notes\n\nKeep  this   as is.  \n";
    assert_eq!(
        obeya::append_agreed(body, POINT),
        "Intro.\n\n## Agreed in the chat\n\n- First.\n- Totals round to whole cents.\n\n\
         ## Notes\n\nKeep  this   as is.  \n"
    );
    // A heading with nothing under it yet, before another section.
    let bare = "## Agreed in the chat\n## Notes\nN.";
    assert_eq!(
        obeya::append_agreed(bare, POINT),
        "## Agreed in the chat\n- Totals round to whole cents.\n## Notes\nN."
    );
}

#[test]
fn trailing_white_space_at_the_end_is_handled() {
    assert_eq!(
        obeya::append_agreed("Text.   \n\n\n", POINT),
        "Text.\n\n## Agreed in the chat\n\n- Totals round to whole cents.\n"
    );
    assert_eq!(
        obeya::append_agreed("## Agreed in the chat\n\n- First.\n\n \n", POINT),
        "## Agreed in the chat\n\n- First.\n- Totals round to whole cents.\n"
    );
    // Lines end as the body's do.
    assert_eq!(
        obeya::append_agreed(
            "Text.\r\n\r\n## Agreed in the chat\r\n\r\n- First.\r\n",
            POINT
        ),
        "Text.\r\n\r\n## Agreed in the chat\r\n\r\n- First.\r\n- Totals round to whole cents.\r\n"
    );
}

#[test]
fn a_heading_inside_a_code_block_is_not_mistaken() {
    let body = "Steps:\n\n```md\n## Agreed in the chat\n- Not this.\n```\n\nThe end.";
    assert_eq!(
        obeya::append_agreed(body, POINT),
        format!("{body}\n\n## Agreed in the chat\n\n- Totals round to whole cents.\n")
    );
    // A longer fence is not closed by a shorter one.
    let tilde = "~~~~\n~~~\n## Agreed in the chat\n~~~~\n";
    assert!(
        obeya::append_agreed(tilde, POINT)
            .starts_with(&format!("{}\n\n## Agreed", tilde.trim_end()))
    );
    // Indented four spaces, it is code too.
    let indented = "Text.\n\n    ## Agreed in the chat\n";
    assert_eq!(
        obeya::append_agreed(indented, POINT)
            .matches("## Agreed in the chat")
            .count(),
        2
    );
    // A code block inside the section belongs to it.
    let inside = "## Agreed in the chat\n\n- First.\n\n```\n# not a heading\n```\n\n## Next\n";
    assert_eq!(
        obeya::append_agreed(inside, POINT),
        "## Agreed in the chat\n\n- First.\n\n```\n# not a heading\n```\n\
         - Totals round to whole cents.\n\n## Next\n"
    );
}

#[test]
fn a_code_block_left_open_does_not_take_in_the_point() {
    // Open to the end, the block would hold the heading and the bullet.
    let open = "Steps:\n\n```sh\nmake\n";
    assert_eq!(
        obeya::append_agreed(open, POINT),
        "Steps:\n\n```sh\nmake\n```\n\n## Agreed in the chat\n\n- Totals round to whole cents.\n"
    );
    // Opened in the section itself, it is closed before the bullet.
    let inside = "## Agreed in the chat\n\n- First.\n\n~~~~\nlog\n";
    assert_eq!(
        obeya::append_agreed(inside, POINT),
        "## Agreed in the chat\n\n- First.\n\n~~~~\nlog\n~~~~\n- Totals round to whole cents.\n"
    );
    // Open in a later section, it is left alone.
    let later = "## Agreed in the chat\n\n- First.\n\n## Log\n\n```\nx\n";
    assert_eq!(
        obeya::append_agreed(later, POINT),
        "## Agreed in the chat\n\n- First.\n- Totals round to whole cents.\n\n## Log\n\n```\nx\n"
    );
}

/// 431 loose and open, 432 loose and being planned; epic 405 with 406
/// being built and 407 after it; epic 500 at rest.
fn frozen_view() -> View {
    let part = |issue, state| Item {
        issue,
        title: String::new(),
        state,
    };
    View {
        epics: BTreeMap::from([
            (
                405,
                Epic {
                    epic: 405,
                    title: String::new(),
                    parts: vec![part(406, State::Running), part(407, State::CanStart)],
                },
            ),
            (
                500,
                Epic {
                    epic: 500,
                    title: String::new(),
                    parts: vec![part(501, State::CanStart)],
                },
            ),
        ]),
        loose: BTreeMap::from([
            (431, part(431, State::CanStart)),
            (432, part(432, State::Planning)),
        ]),
        ..View::default()
    }
}

#[test]
fn a_ticket_or_an_epic_being_planned_or_built_keeps_its_text() {
    let view = frozen_view();
    assert_eq!(obeya::text_frozen(&view, 431), None);
    assert_eq!(obeya::text_frozen(&view, 500), None);
    assert_eq!(obeya::text_frozen(&view, 501), None);
    assert_eq!(
        obeya::text_frozen(&view, 432).unwrap(),
        "#432 is being blueprinted or built. Its text can change once that ends."
    );
    assert_eq!(
        obeya::text_frozen(&view, 406).unwrap(),
        "#406 is being blueprinted or built. Its text can change once that ends."
    );
    for n in [405, 407] {
        assert_eq!(
            obeya::text_frozen(&view, n).unwrap(),
            "#406, a part of epic #405, is being blueprinted or built. \
             The epic's tickets keep their text until that ends.",
            "{n}"
        );
    }
    let mut refreshing = frozen_view();
    refreshing.refreshing.insert(431, 600);
    assert!(obeya::text_frozen(&refreshing, 431).is_some());
}

// --- Obeya's access ------------------------------------------------------------

#[test]
fn obeyas_access_never_shows_its_key() {
    let o = ObeyaAccess::new("http://obeya.tehas".into(), "k-secret".into())
        .with_factories(["acme-web".to_owned()]);
    assert!(!format!("{o:?}").contains("k-secret"));
    assert_eq!(o.key(), "k-secret");
    assert!(o.serves("acme-web"));
    assert!(!o.serves("acme-api"));
    assert_eq!(o.served().collect::<Vec<_>>(), ["acme-web"]);
    let none = ObeyaAccess::new("http://obeya.tehas".into(), String::new());
    assert!(!none.serves("acme-web"), "none given, none served");
}

#[test]
fn the_door_compares_an_annex_key_whole() {
    // #2311: the door's key table holds what ObeyaAccess's own check held
    // before it went. The key whole and nothing near it: a prefix, a
    // trailing space and another case are a wrong key, and an empty key
    // in the table admits nothing, an empty header included.
    let keys = AnnexKeys::new().with_key("obeya".into(), "k-secret".into());
    assert!(keys.admits(Some("obeya"), Some("k-secret")));
    for bad in [
        None,
        Some(""),
        Some("k-secre"),
        Some("k-secret "),
        Some("K-SECRET"),
    ] {
        assert!(!keys.admits(Some("obeya"), bad), "{bad:?}");
    }
    assert!(!format!("{keys:?}").contains("k-secret"));
    let none = AnnexKeys::new().with_key("obeya".into(), String::new());
    assert!(
        !none.admits(Some("obeya"), Some("")),
        "an empty key admits nothing"
    );
}

#[test]
fn obeya_is_asked_at_its_door_under_its_own_name() {
    let o = ObeyaAccess::new("https://obeya.example.org".into(), "k".into());
    assert_eq!(o.door(), None, "none given, nothing is asked");
    assert_eq!(o.authority(), "obeya.example.org");
    let door: std::net::SocketAddr = "192.0.2.252:8493".parse().unwrap();
    let o = ObeyaAccess::new("http://obeya.tehas:8080".into(), "k".into()).with_door(door);
    assert_eq!(o.door(), Some(door));
    assert_eq!(o.authority(), "obeya.tehas:8080");
}

#[test]
fn a_plugins_phase_has_its_name_as_a_field_of_the_state() {
    let now = Ticket::Phase("tehas:p-audit-review".into());
    let v = serde_json::to_value(obeya::state(&now)).unwrap();
    assert_eq!(v["kind"], "phase");
    assert_eq!(v["phase"], "tehas:p-audit-review");
    assert_eq!(v["says"], "In tehas:p-audit-review");
    let running = serde_json::to_value(obeya::state(&Ticket::Running)).unwrap();
    assert!(running.get("phase").is_none(), "{running}");
}

/// Every chat item carries `text`, a complete plain-text rendering of it
/// (docs/contract.md, "Chat items"), whatever its kind: a reader that does
/// not know a kind or a field shows `text`.
#[test]
fn every_chat_item_carries_its_text() {
    use workshop_sync::{ChatKind, ChatRow};
    let row = |id: i64, login: &str, kind: ChatKind, text: &str| ChatRow {
        id,
        login: login.into(),
        at: id,
        kind,
        text: text.into(),
        logged: None,
        shaped: false,
    };
    let own = [
        row(1, "jules", ChatKind::Say, "a note"),
        row(2, "jules", ChatKind::Press, "jules assigned this"),
        row(3, "jules", ChatKind::Assistant, "an answer"),
        row(
            4,
            "jules",
            ChatKind::File,
            r#"{"name": "shot.png", "kind": "image", "size": 9}"#,
        ),
        row(
            5,
            "jules",
            ChatKind::Propose,
            &serde_json::to_string(&queue::ticket::Action::Start).unwrap(),
        ),
    ];
    let others = [row(6, "mallory", ChatKind::Press, "mallory held this")];
    let items = workshop_sync::ticket_chat::thread(&own, &others, &[], "jules");
    // The presses alone: the other rows are of the chat a ticket had before
    // 2.3, and are shown to nobody.
    let kinds: Vec<&str> = items.iter().filter_map(|i| i["kind"].as_str()).collect();
    assert_eq!(kinds, ["press", "line"], "{items:?}");
    for item in &items {
        assert!(
            item["text"].as_str().is_some_and(|t| !t.is_empty()),
            "{item}"
        );
    }
}

/// A person's own press is in their chat (`Store::chat`, matched without
/// case) and in everyone's presses: kept before 2.0 under GitHub's spelling,
/// it is still theirs, so it shows once, not again as someone else's line.
#[test]
fn a_mixed_case_person_s_own_press_shows_once() {
    use workshop_sync::{ChatKind, ChatRow};
    let row = |id: i64, login: &str, kind: ChatKind, text: &str| ChatRow {
        id,
        login: login.into(),
        at: id,
        kind,
        text: text.into(),
        logged: None,
        shaped: false,
    };
    let own = [row(2, "JuleS", ChatKind::Press, "JuleS assigned this")];
    let presses = [
        row(2, "JuleS", ChatKind::Press, "JuleS assigned this"),
        row(6, "mallory", ChatKind::Press, "mallory held this"),
    ];
    let items = workshop_sync::ticket_chat::thread(&own, &presses, &[], "jules");
    let texts: Vec<&str> = items.iter().filter_map(|i| i["text"].as_str()).collect();
    assert_eq!(
        texts,
        ["JuleS assigned this", "mallory held this"],
        "{items:?}"
    );
}

#[test]
fn each_grant_is_the_annex_module_s_word_at_its_place() {
    // #2271: the words are settings::view::annex::GRANTS's, read by
    // place; the list's order is the enum's.
    let words: Vec<&str> = Grant::ALL.into_iter().map(Grant::word).collect();
    assert_eq!(words, settings::view::annex::GRANTS);
    assert_eq!(Grant::Person.word(), "person");
    assert_eq!(Grant::QueueWrite.word(), "queue.write");
    assert_eq!(Grant::FactoryRead.word(), "factory.read");
    for g in Grant::ALL {
        assert_eq!(Grant::of(g.word()), Some(g));
    }
    assert_eq!(Grant::of("factories.read"), None);
    assert_eq!(Grant::of(""), None);
}

/// Every route of `api/surface-2.1.txt` under Obeya's door, as (method,
/// the path under `/annex/obeya/`), each `<placeholder>` filled in.
fn surface_annex_routes() -> Vec<(String, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/surface-2.1.txt");
    let text = std::fs::read_to_string(path).unwrap();
    text.lines()
        .filter_map(|l| l.strip_prefix("route "))
        .filter_map(|r| r.split_once(' '))
        .filter_map(|(m, p)| {
            p.strip_prefix("/annex/obeya/")
                .map(|rest| (m.to_owned(), rest.to_owned()))
        })
        .map(|(m, rest)| {
            let filled: Vec<String> = rest
                .split('/')
                .map(|s| {
                    if s.starts_with('<') {
                        "x".to_owned()
                    } else {
                        s.to_owned()
                    }
                })
                .collect();
            (m, filled.join("/"))
        })
        .collect()
}

#[test]
fn every_route_under_the_annex_door_asks_its_grants() {
    // #2271: the table, pinned whole against the surface's routes, so a
    // route cannot be added under the door without its grant.
    let f = |grant, as_itself| Some(Asks::Factory { grant, as_itself });
    let want: BTreeMap<(&str, &str), Option<Asks>> = BTreeMap::from([
        (("GET", "serves"), Some(Asks::Key)),
        (("POST", "take"), Some(Asks::Person)),
        (("GET", "who"), Some(Asks::Person)),
        (("POST", "signout"), Some(Asks::Person)),
        (("GET", "f/x/tickets"), f(Grant::TicketsRead, true)),
        (("GET", "f/x/activity"), f(Grant::TicketsRead, true)),
        (("GET", "f/x/ticket/x"), f(Grant::TicketsRead, false)),
        (
            ("GET", "f/x/ticket/x/entry/x"),
            f(Grant::TicketsRead, false),
        ),
        (("GET", "f/x/ticket/x/debug"), f(Grant::TicketsRead, false)),
        (
            ("GET", "f/x/ticket/x/session"),
            f(Grant::TicketsRead, false),
        ),
        (("POST", "f/x/ticket/x/act"), f(Grant::TicketsWrite, false)),
        (
            ("POST", "f/x/ticket/x/comment"),
            f(Grant::TicketsWrite, false),
        ),
        (
            ("POST", "f/x/ticket/x/withdraw"),
            f(Grant::TicketsWrite, false),
        ),
        (
            ("POST", "f/x/ticket/x/change"),
            f(Grant::TicketsWrite, false),
        ),
        (("POST", "f/x/ticket/x/text"), f(Grant::TicketsWrite, false)),
        (("POST", "f/x/file"), f(Grant::TicketsWrite, false)),
        (("GET", "f/x/queue"), f(Grant::QueueRead, true)),
        (("POST", "f/x/queue"), f(Grant::QueueWrite, false)),
        (("GET", "f/x/releases"), f(Grant::ReleasesRead, true)),
        (
            ("POST", "f/x/releases/plan"),
            f(Grant::ReleasesWrite, false),
        ),
        (
            ("POST", "f/x/releases/prepare"),
            f(Grant::ReleasesWrite, false),
        ),
        (
            ("POST", "f/x/releases/move"),
            f(Grant::ReleasesWrite, false),
        ),
        (
            ("POST", "f/x/releases/apply"),
            f(Grant::ReleasesWrite, false),
        ),
        (
            ("POST", "f/x/releases/release"),
            f(Grant::ReleasesWrite, false),
        ),
        (("GET", "f/x/events"), f(Grant::Events, false)),
        (("GET", "f/x/skills"), f(Grant::Person, false)),
        (("GET", "f/x/report"), f(Grant::Person, false)),
        (("POST", "f/x/report"), f(Grant::Person, false)),
    ]);
    let routes = surface_annex_routes();
    let listed: BTreeSet<(&str, &str)> = routes
        .iter()
        .map(|(m, p)| (m.as_str(), p.as_str()))
        .collect();
    let table: BTreeSet<(&str, &str)> = want.keys().copied().collect();
    assert_eq!(listed, table, "the surface's annex routes are the table's");
    for ((method, rest), asks) in &want {
        assert_eq!(obeya::asks(method, rest), *asks, "{method} {rest}");
    }
    // What is no route asks nothing, and is answered as before.
    for (method, rest) in [
        ("GET", "f/x/nothing"),
        ("DELETE", "f/x/queue"),
        ("POST", "f/x/tickets"),
        ("GET", "f/x/ticket/x/act"),
        ("GET", "f/x"),
        ("GET", ""),
        ("GET", "serves/x"),
    ] {
        assert_eq!(obeya::asks(method, rest), None, "{method} {rest}");
    }
}

#[test]
fn the_grants_admit_a_route_as_the_door_asks() {
    // #2271, the matrix: a factory's route wants its grant, and `person`
    // for a person's session; with no session `factory.read` stands for
    // `person` on the reads that allow it, and an annex that may act for
    // a person is asked for a session as before.
    let read = Asks::Factory {
        grant: Grant::TicketsRead,
        as_itself: true,
    };
    let own = Asks::Factory {
        grant: Grant::TicketsRead,
        as_itself: false,
    };
    let g = |gs: &[Grant]| Grants::of(gs.iter().copied());
    let none = g(&[]);
    let person = g(&[Grant::Person]);
    let tickets = g(&[Grant::TicketsRead]);
    let both = g(&[Grant::Person, Grant::TicketsRead]);
    let annex = g(&[Grant::FactoryRead, Grant::TicketsRead]);
    let all = g(&Grant::ALL);
    // The key's route asks no grant.
    assert_eq!(none.admit(Asks::Key, false), Admit::AsBefore);
    assert_eq!(none.admit(Asks::Key, true), Admit::AsBefore);
    // `person` alone opens take, who and signout.
    assert_eq!(none.admit(Asks::Person, false), Admit::Refused);
    assert_eq!(tickets.admit(Asks::Person, true), Admit::Refused);
    assert_eq!(person.admit(Asks::Person, false), Admit::AsBefore);
    // A factory's route with a session: its grant and `person`.
    assert_eq!(person.admit(read, true), Admit::Refused);
    assert_eq!(tickets.admit(read, true), Admit::Refused);
    assert_eq!(annex.admit(read, true), Admit::Refused);
    assert_eq!(both.admit(read, true), Admit::AsBefore);
    assert_eq!(all.admit(read, true), Admit::AsBefore);
    // Without one: `factory.read` serves the annex as itself where the
    // route allows; else a person's session is asked of one that may act
    // for a person, and the rest are refused.
    assert_eq!(annex.admit(read, false), Admit::AsItself);
    assert_eq!(all.admit(read, false), Admit::AsItself);
    assert_eq!(annex.admit(own, false), Admit::Refused);
    assert_eq!(all.admit(own, false), Admit::AsBefore);
    assert_eq!(both.admit(read, false), Admit::AsBefore);
    assert_eq!(tickets.admit(read, false), Admit::Refused);
    assert_eq!(
        g(&[Grant::FactoryRead]).admit(read, false),
        Admit::Refused,
        "factory.read asks the route's grant too"
    );
    // The table holds them per annex; a name with none holds none.
    let keys = AnnexKeys::new()
        .with_key("obeya".into(), "k".into())
        .with_grants("obeya".into(), both);
    assert_eq!(keys.admit("obeya", read, true), Admit::AsBefore);
    assert_eq!(keys.admit("yokoten", read, true), Admit::Refused);
    assert_eq!(keys.admit("yokoten", Asks::Key, false), Admit::AsBefore);
    assert_eq!(
        Grants::of_words(&["person", "factories.read", "tickets.read"]),
        g(&[Grant::Person, Grant::TicketsRead]),
        "a word that is no grant gives none"
    );
}
