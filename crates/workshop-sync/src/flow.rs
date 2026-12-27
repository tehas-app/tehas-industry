//! A ticket's flow, verbatim, for Obeya's debug output (tehas-obeya#34):
//! what the forge, industry's own store and the factory API say happened to
//! one ticket, each as an event, oldest first. Nothing here sums up, reads
//! meaning into or asks a model about what it lists.
//!
//! Every function here is pure. The reads are the route's
//! (`GET /annex/obeya/f/<factory>/ticket/<n>/debug`).

use factory_api::mcp::{SessionLines, StatusAnswer};
use mcp::FactoryTool;
use serde_json::{Map, Value, json};
use tehas_ports::{Account, AccountKind, Happened, Mark, Marker, WorkItem};

use crate::obeya::Machine;
use crate::store::{ChatRow, HistoryRow};

/// The most of one text an event holds, in bytes.
pub const BODY_MAX: usize = 64 * 1024;
/// The most the whole answer holds, in bytes.
pub const ANSWER_MAX: usize = 2 * 1024 * 1024;
/// What stands after a text cut at [`BODY_MAX`].
pub const CUT: &str = "\n[cut at 64 KiB]";

/// One event of the flow: when, in seconds since the epoch, who, and the
/// rest of its fields, `kind` among them.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: i64,
    pub who: Option<String>,
    pub fields: Map<String, Value>,
}

/// The kind of one event of the flow: the word the producers write under
/// `kind` in [`Event::fields`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A mark put on or taken off.
    Label,
    /// A comment, whole.
    Comment,
    /// A state industry derived and kept.
    State,
    /// The state now, when industry keeps no history of it.
    StateNow,
    /// A press industry kept.
    Press,
    /// A run of the factory's sessions, or a running cycle.
    Factory,
}

impl Kind {
    /// The word the producers write under `kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Label => "label",
            Kind::Comment => "comment",
            Kind::State => "state",
            Kind::StateNow => "state_now",
            Kind::Press => "press",
            Kind::Factory => "factory",
        }
    }
}

impl Event {
    fn new(at: i64, who: Option<&str>, kind: &str, rest: Value) -> Event {
        let mut fields = Map::new();
        fields.insert("kind".into(), json!(kind));
        if let Value::Object(m) = rest {
            fields.extend(m);
        }
        Event {
            at,
            who: who.filter(|w| !w.is_empty()).map(str::to_owned),
            fields,
        }
    }

    /// The event as the answer gives it: `at` in RFC 3339 to the second.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("at".into(), json!(stamp(self.at)));
        m.insert("who".into(), json!(self.who));
        for (k, v) in &self.fields {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

/// `at` as RFC 3339 in UTC, to the second.
pub fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// Seconds since the epoch of an RFC 3339 time.
pub fn epoch(t: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .map(|d| d.timestamp())
}

/// The label and comment events of a ticket as the board read it: each
/// mark put on or taken off, by the label's name as the site names it
/// (`name`), and each comment whole, its markers after its text as the site
/// writes them (`text`), since the board gives a comment's text and its
/// markers apart. An event without a time is left out: the flow lists what
/// it can place. A comment's id is GitHub's number where it is one.
pub fn timeline_events(
    item: &WorkItem,
    machine: &Machine,
    name: &dyn Fn(&Mark) -> String,
    text: &dyn Fn(&Marker) -> String,
) -> Vec<Event> {
    let mut out = Vec::new();
    for e in &item.ticket.history.items {
        let (action, mark) = match &e.what {
            Happened::Marked(m) => ("added", m),
            Happened::Unmarked(m) => ("removed", m),
            _ => continue,
        };
        let Some(at) = e.at else { continue };
        out.push(Event::new(
            at.secs(),
            who(e.by.as_ref()),
            Kind::Label.as_str(),
            json!({"action": action, "label": name(mark)}),
        ));
    }
    for c in &item.ticket_comments().items {
        let by = who(c.author.as_ref());
        let by_bot = c
            .author
            .as_ref()
            .is_some_and(|a| matches!(a.kind, AccountKind::Bot | AccountKind::Ours))
            || by.is_some_and(|w| is_machine(w, machine));
        let mut body = c.body.clone();
        for m in &c.markers {
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(&text(m));
        }
        let id =
            c.id.as_str()
                .parse::<u64>()
                .map_or_else(|_| json!(c.id.as_str()), |n| json!(n));
        out.push(Event::new(
            c.created.secs(),
            by,
            Kind::Comment.as_str(),
            json!({
                "id": id,
                "url": c.link.as_str(),
                "body": body,
                "by_bot": by_bot,
            }),
        ));
    }
    out
}

fn who(a: Option<&Account>) -> Option<&str> {
    a.map(|a| a.login.as_str()).filter(|l| !l.is_empty())
}

fn is_machine(login: &str, m: &Machine) -> bool {
    let bare = |l: &str| l.trim_end_matches("[bot]").to_ascii_lowercase();
    login.ends_with("[bot]")
        || [&m.millwright, &m.factory]
            .iter()
            .any(|x| !x.is_empty() && bare(x) == bare(login))
}

/// Every state industry derived and kept for the ticket, with what it read
/// it from.
pub fn state_events(history: &[HistoryRow]) -> Vec<Event> {
    history
        .iter()
        .map(|h| {
            let (read_from, who) = match &h.source {
                queue::ticket::Source::Factory => ("factory", None),
                queue::ticket::Source::App => ("app", None),
                queue::ticket::Source::Person(l) => ("person", Some(l.as_str())),
                queue::ticket::Source::Bot(l) => ("bot", Some(l.as_str())),
            };
            Event::new(
                h.at,
                who,
                Kind::State.as_str(),
                json!({"from": h.before, "to": h.after, "says": h.what, "read_from": read_from}),
            )
        })
        .collect()
}

/// The ticket's state now, when industry keeps no history of it.
pub fn state_now(at: i64, state: &str) -> Event {
    Event::new(at, None, Kind::StateNow.as_str(), json!({"state": state}))
}

/// The presses industry kept: each one that reached the forge, with the
/// words the chats show and the comment it wrote. Industry keeps neither a
/// press's kind and choice apart from its words nor a refused press, so
/// `press_kind` and `choice` are null and `refused` is always null. The
/// press's kind is `press_kind`, since `kind` names the event's.
pub fn press_events(presses: &[ChatRow]) -> Vec<Event> {
    presses
        .iter()
        .map(|p| {
            let wrote = p
                .logged
                .as_ref()
                .map(|url| json!({"what": "comment", "url": url}));
            Event::new(
                p.at,
                Some(&p.login),
                Kind::Press.as_str(),
                json!({"press_kind": null, "choice": null, "words": p.text,
                       "wrote": wrote, "refused": null}),
            )
        })
        .collect()
}

/// What the factory API reports of issue `n`: each run of its sessions, and
/// each cycle or planning turn its status has running, from whichever of the
/// two reads worked. `plan_line` is the factory's own line, whole; the other
/// fields are taken from it where it has them, else null. `from` names the
/// tool the line came from. `read_at` places a line that names no time of
/// its own.
pub fn factory_events(
    sessions: Option<&SessionLines>,
    status: Option<&StatusAnswer>,
    n: u64,
    read_at: i64,
) -> Vec<Event> {
    let mut out = Vec::new();
    let text = |s: &Value, keys: &[&str]| -> Value {
        keys.iter()
            .find_map(|k| s[*k].as_str().filter(|t| !t.is_empty()))
            .map_or(Value::Null, |t| json!(t))
    };
    let mut push = |s: &Value, from: FactoryTool, fallback: i64| {
        let started = text(s, &["started", "startedAt", "since"]);
        let ended = text(s, &["ended", "endedAt"]);
        let at = started
            .as_str()
            .or(ended.as_str())
            .and_then(epoch)
            .unwrap_or(fallback);
        out.push(Event::new(
            at,
            s["by"].as_str(),
            Kind::Factory.as_str(),
            json!({
                "from": from.name(),
                "plan_line": s,
                "turn": s.get("turn").cloned().unwrap_or(Value::Null),
                "started": started,
                "ended": ended,
                "input": text(s, &["input", "answer"]),
            }),
        ));
    };
    let runs = sessions.into_iter().flat_map(|s| &s.sessions);
    for s in runs.filter(|s| s["issue"].as_u64() == Some(n)) {
        push(s, FactoryTool::Sessions, read_at);
    }
    if let Some(status) = status {
        let status_at = status.time().and_then(epoch).unwrap_or(read_at);
        for s in status.issue_lines(n) {
            push(s, FactoryTool::Status, status_at);
        }
    }
    out
}

/// Every event, oldest first. Events of one second keep the order they were
/// given in, so a caller lists the forge's first, then industry's, then the
/// factory's.
pub fn merge(groups: Vec<Vec<Event>>) -> Vec<Event> {
    let mut all: Vec<Event> = groups.into_iter().flatten().collect();
    all.sort_by_key(|e| e.at);
    all
}

/// `v` with every text masked and cut at [`BODY_MAX`]; true when one was
/// cut.
fn clean(v: &mut Value) -> bool {
    match v {
        Value::String(s) => {
            let masked = redact::mask(s);
            let (text, cut) = cut_at(&masked, BODY_MAX);
            *s = text;
            cut
        }
        Value::Array(a) => a.iter_mut().fold(false, |c, x| clean(x) | c),
        Value::Object(m) => m.values_mut().fold(false, |c, x| clean(x) | c),
        _ => false,
    }
}

/// `text` cut to at most `max` bytes on a character's edge, with [`CUT`]
/// after it; true when it was cut.
fn cut_at(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max.saturating_sub(CUT.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}{CUT}", &text[..end]), true)
}

/// The answer of the debug route: `{"api": 1, "issue", "events",
/// "capped"}`, each text masked and cut at [`BODY_MAX`], and the oldest
/// events left out while the whole is over `max` bytes. `capped` says
/// whether anything was cut or left out.
pub fn answer(n: u64, events: &[Event], max: usize) -> Value {
    let mut capped = false;
    let mut shown: Vec<Value> = events
        .iter()
        .map(|e| {
            let mut v = e.to_json();
            capped |= clean(&mut v);
            v
        })
        .collect();
    let size = |v: &Value| serde_json::to_vec(v).map_or(0, |b| b.len());
    let frame = size(&json!({"api": 1, "issue": n, "events": [], "capped": true}));
    let sizes: Vec<usize> = shown.iter().map(|v| size(v) + 1).collect();
    let mut total = frame + sizes.iter().sum::<usize>();
    let mut drop = 0;
    while total > max && drop < shown.len() {
        total -= sizes[drop];
        drop += 1;
    }
    if drop > 0 {
        capped = true;
        shown.drain(..drop);
    }
    json!({"api": 1, "issue": n, "events": shown, "capped": capped})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ChatKind;
    use queue::ticket::READY;
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::{
        Actor, At, BoardAsk, Caller, Comment, CommentId, Depth, Login, Realm, Revision, Scope,
        Site, TicketEvent, WebLink,
    };

    /// The person the flow's story is told about: one name, said once,
    /// not fifteen spellings of whoever signs in.
    const PERSON: &str = "signed-in-person";

    fn machine() -> Machine {
        Machine {
            millwright: "acme-bot[bot]".into(),
            factory: "acme-bot".into(),
        }
    }

    const QUESTION: &str = "Which one, per account or per address?";

    /// A ticket as the board reads it, with these events and comments.
    fn item(events: Vec<TicketEvent>, comments: Vec<Comment>) -> WorkItem {
        let world = World::new().ticket(7, |t| t.title("t"));
        let site = FakeSite::new(&world);
        let mut item = site
            .board(&Actor::Ours(Scope::Full), Caller::new("flow.test"))
            .unwrap()
            .work_item(&world.key(7), &BoardAsk::new(Depth::All))
            .unwrap();
        item.ticket.history.items = events;
        item.blueprints.clear();
        item.notes.items = comments;
        item
    }

    fn at(t: &str) -> At {
        At::new(epoch(t).unwrap())
    }

    fn account(login: &str, kind: AccountKind) -> Account {
        Account::new(Realm::CodeHost, Login::new(login), kind)
    }

    fn event(what: Happened, by: &str, when: Option<&str>) -> TicketEvent {
        let mut e = TicketEvent::new(what);
        e.by = Some(account(by, AccountKind::Person));
        e.at = when.map(at);
        e
    }

    fn comment(id: &str, by: Account, when: &str, body: &str, markers: Vec<Marker>) -> Comment {
        let mut c = Comment::new(
            CommentId::new(id),
            at(when),
            Revision::new("r"),
            WebLink::new(format!("https://example.org/c/{id}")).unwrap(),
        );
        c.author = Some(by);
        c.body = body.to_owned();
        c.markers = markers;
        c
    }

    #[test]
    fn the_timeline_gives_labels_and_comments_with_their_accounts() {
        let ready = Mark::Act(tehas_ports::Act::Approve);
        let item = item(
            vec![
                event(
                    Happened::Marked(ready.clone()),
                    PERSON,
                    Some("2026-11-20T10:00:00Z"),
                ),
                event(
                    Happened::Unmarked(ready.clone()),
                    PERSON,
                    Some("2026-11-20T10:06:00Z"),
                ),
                event(Happened::Reopened, PERSON, Some("2026-11-20T10:08:00Z")),
                // An event with no time is left out.
                event(Happened::Marked(ready.clone()), PERSON, None),
            ],
            vec![
                comment(
                    "7",
                    account("acme-bot", AccountKind::Person),
                    "2026-11-20T10:05:00Z",
                    QUESTION,
                    Vec::new(),
                ),
                comment(
                    "8",
                    account(PERSON, AccountKind::Person),
                    "2026-11-20T10:07:00Z",
                    "fine",
                    vec![Marker::HoldCleared],
                ),
                comment(
                    "9",
                    account("other-app[bot]", AccountKind::Bot),
                    "2026-11-20T10:09:00Z",
                    "",
                    Vec::new(),
                ),
            ],
        );
        let name = |m: &Mark| format!("name of {m:?}");
        let text = |m: &Marker| format!("<!-- {m:?} -->");
        let got: Vec<Value> = timeline_events(&item, &machine(), &name, &text)
            .iter()
            .map(Event::to_json)
            .collect();
        let label = name(&ready);
        assert_eq!(
            got,
            vec![
                json!({"at": "2026-11-20T10:00:00Z", "who": PERSON, "kind": "label",
                       "action": "added", "label": label}),
                json!({"at": "2026-11-20T10:06:00Z", "who": PERSON, "kind": "label",
                       "action": "removed", "label": label}),
                json!({"at": "2026-11-20T10:05:00Z", "who": "acme-bot", "kind": "comment",
                       "id": 7, "url": "https://example.org/c/7", "body": QUESTION,
                       "by_bot": true}),
                json!({"at": "2026-11-20T10:07:00Z", "who": PERSON, "kind": "comment",
                       "id": 8, "url": "https://example.org/c/8",
                       "body": format!("fine\n\n{}", text(&Marker::HoldCleared)), "by_bot": false}),
                json!({"at": "2026-11-20T10:09:00Z", "who": "other-app[bot]", "kind": "comment",
                       "id": 9, "url": "https://example.org/c/9", "body": "", "by_bot": true}),
            ]
        );
    }

    #[test]
    fn states_and_presses_say_who_and_what() {
        let states = state_events(&[HistoryRow {
            at: 100,
            before: "Waiting".into(),
            after: "Ready".into(),
            source: queue::ticket::Source::Person(PERSON.into()),
            what: format!("{PERSON} added {READY}"),
        }]);
        assert_eq!(
            states[0].to_json(),
            json!({"at": "1970-01-01T00:01:40Z", "who": PERSON, "kind": "state",
                   "from": "Waiting", "to": "Ready", "says": format!("{PERSON} added {READY}"),
                   "read_from": "person"})
        );
        let presses = press_events(&[ChatRow {
            id: 1,
            login: "signed-in-person".into(),
            at: 200,
            kind: ChatKind::Press,
            text: format!("{PERSON} answered: Per address"),
            logged: Some("https://example.org/c/1".into()),
            shaped: false,
            account: None,
        }]);
        assert_eq!(
            presses[0].to_json(),
            json!({"at": "1970-01-01T00:03:20Z", "who": PERSON, "kind": "press",
                   "press_kind": null, "choice": null, "words": format!("{PERSON} answered: Per address"),
                   "wrote": {"what": "comment", "url": "https://example.org/c/1"},
                   "refused": null})
        );
    }

    #[test]
    fn the_factory_lines_are_its_own_whole() {
        let sessions = json!({"sessions": [
            {"id": "plan-5-2", "issue": 5, "kind": "plan", "turn": 2,
             "startedAt": "2026-11-20T10:00:00Z", "input": "Per address"},
            {"id": "work-6-1", "issue": 6, "kind": "work"},
        ]});
        let status = json!({"time": "2026-11-20T12:00:00Z",
            "cycles": [{"issue": 5, "running": true, "step": "implement"}]});
        let lines: SessionLines = serde_json::from_value(sessions.clone()).unwrap();
        let read: StatusAnswer = serde_json::from_value(status).unwrap();
        let got = factory_events(Some(&lines), Some(&read), 5, 0);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0].to_json(),
            json!({"at": "2026-11-20T10:00:00Z", "who": null, "kind": "factory",
                   "from": FactoryTool::Sessions.name(), "plan_line": sessions["sessions"][0],
                   "turn": 2, "started": "2026-11-20T10:00:00Z", "ended": null,
                   "input": "Per address"})
        );
        assert_eq!(got[1].at, epoch("2026-11-20T12:00:00Z").unwrap());
        assert_eq!(got[1].fields["from"], FactoryTool::Status.name());
        assert_eq!(factory_events(None, None, 5, 0), Vec::new());
        assert_eq!(got[1].fields["turn"], Value::Null);
    }

    #[test]
    fn merge_orders_by_time_and_keeps_the_given_order_within_a_second() {
        let e = |at, kind: &str| Event::new(at, None, kind, json!({}));
        let got = merge(vec![
            vec![e(5, "label"), e(9, "comment")],
            vec![e(5, "state"), e(1, "state")],
            vec![e(9, "factory")],
        ]);
        let order: Vec<(i64, &str)> = got
            .iter()
            .map(|e| (e.at, e.fields["kind"].as_str().unwrap()))
            .collect();
        assert_eq!(
            order,
            vec![
                (1, "state"),
                (5, "label"),
                (5, "state"),
                (9, "comment"),
                (9, "factory")
            ]
        );
    }

    #[test]
    fn a_comment_id_that_is_no_number_keeps_its_text() {
        let item = item(
            Vec::new(),
            vec![comment(
                "c-3",
                account(PERSON, AccountKind::Person),
                "2026-11-20T10:06:00Z",
                "fine",
                Vec::new(),
            )],
        );
        let events = timeline_events(&item, &machine(), &|_| String::new(), &|_| String::new());
        assert_eq!(events[0].to_json()["id"], json!("c-3"));
    }

    #[test]
    fn a_comment_that_lacks_its_id_and_its_text_goes_out_as_it_is() {
        let fields = json!({"kind": "comment", "url": "u", "by_bot": true});
        let event = Event {
            at: 0,
            who: None,
            fields: fields.as_object().unwrap().clone(),
        };
        assert_eq!(
            event.to_json(),
            json!({"at": "1970-01-01T00:00:00Z", "who": null,
                   "kind": "comment", "url": "u", "by_bot": true})
        );
    }

    #[test]
    fn a_state_now_says_the_state_and_a_press_that_wrote_nothing_says_null() {
        assert_eq!(
            state_now(300, "Queued").to_json(),
            json!({"at": "1970-01-01T00:05:00Z", "who": null, "kind": "state_now",
                   "state": "Queued"})
        );
        let presses = press_events(&[ChatRow {
            id: 2,
            login: PERSON.into(),
            at: 201,
            kind: ChatKind::Press,
            text: "again".into(),
            logged: None,
            shaped: false,
            account: None,
        }]);
        assert_eq!(presses[0].to_json()["wrote"], Value::Null);
        assert_eq!(presses[0].to_json()["words"], json!("again"));
    }

    #[test]
    fn a_long_body_is_cut_and_a_long_answer_keeps_the_newest() {
        let big = "é".repeat(BODY_MAX);
        let e = |at| Event::new(at, None, "comment", json!({"body": big}));
        let one = answer(1, &[e(0)], ANSWER_MAX);
        let body = one["events"][0]["body"].as_str().unwrap();
        assert!(body.len() <= BODY_MAX && body.ends_with(CUT));
        assert_eq!(one["capped"], true);
        let small = |at| Event::new(at, None, "label", json!({"label": "x".repeat(100)}));
        let all: Vec<Event> = (0..100).map(small).collect();
        let whole = answer(1, &all, ANSWER_MAX);
        assert_eq!(whole["capped"], false);
        assert_eq!(whole["events"].as_array().unwrap().len(), 100);
        let max = serde_json::to_vec(&whole).unwrap().len() / 2;
        let half = answer(1, &all, max);
        let kept = half["events"].as_array().unwrap();
        assert!(serde_json::to_vec(&half).unwrap().len() <= max);
        assert_eq!(half["capped"], true);
        assert!(kept.len() < 100 && !kept.is_empty());
        assert_eq!(kept.last().unwrap()["at"], json!(stamp(99)));
    }
}
