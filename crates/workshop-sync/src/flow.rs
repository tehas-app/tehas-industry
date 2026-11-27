//! A ticket's flow, verbatim, for Obeya's debug output (tehas-obeya#34):
//! what the forge, industry's own store and the factory API say happened to
//! one ticket, each as an event, oldest first. Nothing here sums up, reads
//! meaning into or asks a model about what it lists.
//!
//! Every function here is pure. The reads are the route's
//! (`GET /obeya/f/<factory>/ticket/<n>/debug`).

use factory_api::mcp::{SessionLines, StatusAnswer};
use mcp::FactoryTool;
use serde_json::{Map, Value, json};
use tehas_ports::{Account, AccountKind, Happened, Mark, Marker, WorkItem};

use crate::obeya::Machine;
use crate::store::{ChatRow, HistoryRow};
use workshop_sessions::scrub::mask_secrets;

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
    /// The word the producers write under `kind`, and [`Kind::parse`] reads.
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

    /// [`None`] for a word no producer writes.
    fn parse(name: &str) -> Option<Kind> {
        [
            Kind::Label,
            Kind::Comment,
            Kind::State,
            Kind::StateNow,
            Kind::Press,
            Kind::Factory,
        ]
        .into_iter()
        .find(|k| k.as_str() == name)
    }
}

/// A `label` event's action: the mark was put on, or taken off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Added,
    Removed,
}

/// What a `state` event was read from: the words [`state_events`] writes
/// from `queue::ticket::Source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFrom {
    Factory,
    App,
    Person,
    Bot,
}

/// A `comment` event's id: GitHub's number where it is one, its text
/// otherwise, as [`timeline_events`] reads it from the comment's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentRef {
    Number(u64),
    Other(String),
}

/// One event's own fields, typed (IND-G4a, tehas-obeya#329): only what the
/// producers write for the event's [`Kind`], as plain Rust types. The
/// loose [`Event::fields`] stays the wire: [`Event::to_json`] still answers
/// the bytes, `debug.json` pinning them. What the producers write as null
/// forever has no field here: `plan_line` and `turn` of a `factory` event
/// are never read, only passed on whole, and `press_kind`, `choice` and
/// `refused` of a `press` are null (see [`press_events`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    Label {
        action: Action,
        label: String,
    },
    Comment {
        id: CommentRef,
        url: String,
        body: String,
        by_bot: bool,
    },
    State {
        from: String,
        to: String,
        says: String,
        read_from: ReadFrom,
    },
    StateNow {
        state: String,
    },
    /// `wrote` is the link of the comment the press wrote, when it wrote one.
    Press {
        words: String,
        wrote: Option<String>,
    },
    Factory {
        from: String,
        started: Option<String>,
        ended: Option<String>,
        input: Option<String>,
    },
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

    /// The event's kind: [`None`] when `fields` has no `kind`, or one no
    /// producer writes.
    pub fn kind(&self) -> Option<Kind> {
        self.fields
            .get("kind")
            .and_then(Value::as_str)
            .and_then(Kind::parse)
    }

    /// The event's own fields in the typed form: what the producer of its
    /// [`kind`] writes, as plain Rust types. [`None`] when `kind` is not
    /// the flow's, or a field of its kind is missing or of another shape
    /// than the producer writes. Beside it the loose `fields` and
    /// [`Event::to_json`] are unchanged: the debug answer's bytes are what
    /// they were.
    pub fn payload(&self) -> Option<Payload> {
        let text = |k: &str| {
            self.fields
                .get(k)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let opt = |k: &str| match self.fields.get(k) {
            Some(Value::String(s)) => Some(Some(s.clone())),
            None | Some(Value::Null) => Some(None),
            Some(_) => None,
        };
        match self.kind()? {
            Kind::Label => Some(Payload::Label {
                action: match text("action")?.as_str() {
                    "added" => Action::Added,
                    "removed" => Action::Removed,
                    _ => return None,
                },
                label: text("label")?,
            }),
            Kind::Comment => Some(Payload::Comment {
                id: match self.fields.get("id")? {
                    Value::Number(n) => CommentRef::Number(n.as_u64()?),
                    Value::String(s) => CommentRef::Other(s.clone()),
                    _ => return None,
                },
                url: text("url")?,
                body: text("body")?,
                by_bot: self.fields.get("by_bot").and_then(Value::as_bool)?,
            }),
            Kind::State => Some(Payload::State {
                from: text("from")?,
                to: text("to")?,
                says: text("says")?,
                read_from: match text("read_from")?.as_str() {
                    "factory" => ReadFrom::Factory,
                    "app" => ReadFrom::App,
                    "person" => ReadFrom::Person,
                    "bot" => ReadFrom::Bot,
                    _ => return None,
                },
            }),
            Kind::StateNow => Some(Payload::StateNow {
                state: text("state")?,
            }),
            Kind::Press => Some(Payload::Press {
                words: text("words")?,
                wrote: match self.fields.get("wrote") {
                    None | Some(Value::Null) => None,
                    Some(Value::Object(m)) => {
                        m.get("what")
                            .and_then(Value::as_str)
                            .filter(|w| *w == "comment")?;
                        Some(m.get("url").and_then(Value::as_str).map(str::to_owned)?)
                    }
                    Some(_) => return None,
                },
            }),
            Kind::Factory => Some(Payload::Factory {
                from: text("from")?,
                started: opt("started")?,
                ended: opt("ended")?,
                input: opt("input")?,
            }),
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
            let masked = mask_secrets(s);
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
    use queue::ticket::label::READY;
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
    fn the_typed_form_answers_what_the_producers_write() {
        let ready = Mark::Act(tehas_ports::Act::Approve);
        let item = item(
            vec![event(
                Happened::Marked(ready.clone()),
                PERSON,
                Some("2026-11-20T10:00:00Z"),
            )],
            vec![
                comment(
                    "7",
                    account("acme-bot", AccountKind::Bot),
                    "2026-11-20T10:05:00Z",
                    QUESTION,
                    Vec::new(),
                ),
                comment(
                    "c-3",
                    account(PERSON, AccountKind::Person),
                    "2026-11-20T10:06:00Z",
                    "fine",
                    Vec::new(),
                ),
            ],
        );
        let name = |m: &Mark| format!("name of {m:?}");
        let text = |m: &Marker| format!("<!-- {m:?} -->");
        let events = timeline_events(&item, &machine(), &name, &text);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].kind(), Some(Kind::Label));
        assert_eq!(
            events[0].payload(),
            Some(Payload::Label {
                action: Action::Added,
                label: name(&ready),
            })
        );
        // The loose bytes carry the same: to_json passes the fields through.
        assert_eq!(events[0].to_json()["action"], json!("added"));
        assert_eq!(
            events[0].to_json()["label"],
            json!(name(&ready)),
            "{}",
            events[0].to_json()
        );
        assert_eq!(events[1].kind(), Some(Kind::Comment));
        assert_eq!(
            events[1].payload(),
            Some(Payload::Comment {
                id: CommentRef::Number(7),
                url: "https://example.org/c/7".into(),
                body: QUESTION.into(),
                by_bot: true,
            })
        );
        assert_eq!(events[1].to_json()["id"], json!(7));
        // A comment's id that is no number keeps its text in both forms.
        assert_eq!(
            events[2].payload(),
            Some(Payload::Comment {
                id: CommentRef::Other("c-3".into()),
                url: "https://example.org/c/c-3".into(),
                body: "fine".into(),
                by_bot: false,
            })
        );
        assert_eq!(events[2].to_json()["id"], json!("c-3"));

        let states = state_events(&[HistoryRow {
            at: 100,
            before: "Waiting".into(),
            after: "Ready".into(),
            source: queue::ticket::Source::Person(PERSON.into()),
            what: format!("{PERSON} added {READY}"),
        }]);
        assert_eq!(states[0].kind(), Some(Kind::State));
        assert_eq!(
            states[0].payload(),
            Some(Payload::State {
                from: "Waiting".into(),
                to: "Ready".into(),
                says: format!("{PERSON} added {READY}"),
                read_from: ReadFrom::Person,
            })
        );
        assert_eq!(states[0].to_json()["read_from"], json!("person"));

        let now_is = state_now(300, "Queued");
        assert_eq!(now_is.kind(), Some(Kind::StateNow));
        assert_eq!(
            now_is.payload(),
            Some(Payload::StateNow {
                state: "Queued".into()
            })
        );

        let presses = press_events(&[
            ChatRow {
                id: 1,
                login: PERSON.into(),
                at: 200,
                kind: ChatKind::Press,
                text: format!("{PERSON} answered: Per address"),
                logged: Some("https://example.org/c/1".into()),
                shaped: false,
            },
            ChatRow {
                id: 2,
                login: PERSON.into(),
                at: 201,
                kind: ChatKind::Press,
                text: "again".into(),
                logged: None,
                shaped: false,
            },
        ]);
        assert_eq!(presses[0].kind(), Some(Kind::Press));
        assert_eq!(
            presses[0].payload(),
            Some(Payload::Press {
                words: format!("{PERSON} answered: Per address"),
                wrote: Some("https://example.org/c/1".into()),
            })
        );
        assert_eq!(
            presses[0].to_json()["wrote"]["url"],
            json!("https://example.org/c/1")
        );
        assert_eq!(
            presses[1].payload(),
            Some(Payload::Press {
                words: "again".into(),
                wrote: None,
            })
        );
        assert!(presses[1].to_json()["wrote"].is_null());

        let line = json!({"id": "plan-5-2", "issue": 5, "kind": "plan", "turn": 2,
                         "startedAt": "2026-11-20T10:00:00Z", "input": "Per address"});
        let lines: SessionLines =
            serde_json::from_value(json!({"sessions": [line.clone()]})).unwrap();
        let got = factory_events(Some(&lines), None, 5, 0);
        assert_eq!(got[0].kind(), Some(Kind::Factory));
        assert_eq!(
            got[0].payload(),
            Some(Payload::Factory {
                from: FactoryTool::Sessions.name().into(),
                started: Some("2026-11-20T10:00:00Z".into()),
                ended: None,
                input: Some("Per address".into()),
            })
        );
        // plan_line and turn stay on the loose side, whole.
        assert_eq!(got[0].to_json()["plan_line"], line);
        assert_eq!(got[0].to_json()["turn"], json!(2));
    }

    /// Every event of the debug sample comes from the producers, so every
    /// one of them answers the typed form (the bytes themselves stay pinned
    /// by `samples/obeya/debug.json` and the tests above).
    #[test]
    fn every_sample_event_answers_the_typed_form() {
        let sample: Value = serde_json::from_str(include_str!(
            "../../workshop/tests/samples/obeya/debug.json"
        ))
        .unwrap();
        let events = sample["body"]["events"].as_array().unwrap();
        assert!(!events.is_empty());
        for e in events {
            let kind = e["kind"].as_str().unwrap();
            assert!(Kind::parse(kind).is_some(), "{kind} is no flow kind");
            let mut fields = e.as_object().unwrap().clone();
            let at = epoch(fields.remove("at").unwrap().as_str().unwrap()).unwrap();
            let who = fields
                .remove("who")
                .and_then(|w| w.as_str().map(str::to_owned));
            let event = Event { at, who, fields };
            // The typed values are the sample's own bytes, not just Some:
            // a wrong key read that still answers a string would fail here.
            match event
                .payload()
                .unwrap_or_else(|| panic!("{e} answers nothing"))
            {
                Payload::Label { label, .. } => assert_eq!(label, e["label"].as_str().unwrap()),
                Payload::Comment {
                    url, body, by_bot, ..
                } => {
                    assert_eq!(url, e["url"].as_str().unwrap());
                    assert_eq!(body, e["body"].as_str().unwrap());
                    assert_eq!(by_bot, e["by_bot"].as_bool().unwrap());
                }
                Payload::State { from, to, says, .. } => {
                    assert_eq!(from, e["from"].as_str().unwrap());
                    assert_eq!(to, e["to"].as_str().unwrap());
                    assert_eq!(says, e["says"].as_str().unwrap());
                }
                Payload::StateNow { state } => assert_eq!(state, e["state"].as_str().unwrap()),
                Payload::Press { words, .. } => assert_eq!(words, e["words"].as_str().unwrap()),
                Payload::Factory { from, .. } => assert_eq!(from, e["from"].as_str().unwrap()),
            }
        }
    }

    #[test]
    fn an_event_the_producers_never_write_is_refused_typed_and_answered_as_before() {
        let mk = |fields: Value| Event {
            at: 0,
            who: None,
            fields: fields.as_object().unwrap().clone(),
        };
        let no_kind = mk(json!({"body": "x"}));
        assert_eq!(no_kind.kind(), None);
        assert_eq!(no_kind.payload(), None);
        let other = mk(json!({"kind": "push", "body": "x"}));
        assert_eq!(other.kind(), None);
        assert_eq!(other.payload(), None);
        // A comment without an id or a body: the kind reads, the shape does not.
        let broken = mk(json!({"kind": "comment", "url": "u", "by_bot": true}));
        assert_eq!(broken.kind(), Some(Kind::Comment));
        assert_eq!(broken.payload(), None);
        // The loose side is untouched: to_json answers the bytes it always did.
        assert_eq!(
            broken.to_json(),
            json!({"at": "1970-01-01T00:00:00Z", "who": null,
                   "kind": "comment", "url": "u", "by_bot": true})
        );
        for odd in [
            json!({"kind": "comment", "id": 1, "url": "u", "body": "", "by_bot": "yes"}),
            json!({"kind": "label", "action": "kept", "label": "x"}),
            json!({"kind": "state", "from": "a", "to": "b", "says": "c", "read_from": "moon"}),
            json!({"kind": "press", "words": "w", "wrote": {"what": "label", "url": "u"}}),
            json!({"kind": "factory", "from": "x", "started": 1}),
            // A url or a wrote of the wrong JSON type is refused, null included.
            json!({"kind": "comment", "id": 1, "url": null, "body": "", "by_bot": true}),
            json!({"kind": "press", "words": "w", "wrote": 7}),
        ] {
            assert_eq!(mk(odd.clone()).payload(), None, "{odd}");
        }
        // An explicit null wrote is the same answer as a missing one: no comment.
        assert_eq!(
            mk(json!({"kind": "press", "words": "w", "wrote": null})).payload(),
            Some(Payload::Press {
                words: "w".to_owned(),
                wrote: None
            })
        );
    }

    #[test]
    fn the_answer_masks_every_text() {
        let ghp = format!("ghp_{}", "a".repeat(36));
        let e = Event::new(
            0,
            Some(PERSON),
            "comment",
            json!({"body": format!("GITHUB_TOKEN={ghp}\nfine"),
                   "plan_line": {"input": format!("Authorization: Bearer {ghp}")}}),
        );
        let v = answer(1, &[e], ANSWER_MAX);
        let text = v.to_string();
        assert!(!text.contains(&ghp), "{text}");
        assert!(text.contains("[hidden]"));
        assert_eq!(v["capped"], false);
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
