//! A ticket's flow, verbatim, for Obeya's debug output (tehas-obeya#34):
//! what the forge, industry's own store and the factory API say happened to
//! one ticket, each as an event, oldest first. Nothing here sums up, reads
//! meaning into or asks a model about what it lists.
//!
//! Every function here is pure. The reads are the route's
//! (`GET /obeya/f/<factory>/ticket/<n>/debug`).

use serde_json::{Map, Value, json};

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

fn login(v: &Value) -> Option<&str> {
    v["login"].as_str().filter(|l| !l.is_empty())
}

/// A checkbox line: whether it is ticked, and its text.
fn checkbox(line: &str) -> Option<(bool, &str)> {
    let rest = line.trim_start().strip_prefix(['-', '*'])?.trim_start();
    let (ticked, rest) = match rest.strip_prefix("[ ]") {
        Some(r) => (false, r),
        None => (
            true,
            rest.strip_prefix("[x]")
                .or_else(|| rest.strip_prefix("[X]"))?,
        ),
    };
    let text = rest.trim();
    (!text.is_empty()).then_some((ticked, text))
}

/// Whether a comment is a question with boxes: it has a checkbox line.
pub fn has_boxes(body: &str) -> bool {
    body.lines().any(|l| checkbox(l).is_some())
}

/// The labels of the ticked boxes of a question comment, in its order.
pub fn ticked(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(checkbox)
        .filter(|(t, _)| *t)
        .map(|(_, text)| text.to_owned())
        .collect()
}

/// The label and comment events of the forge's REST timeline of an issue.
/// An event of another kind, or one without a time, is left out: the flow
/// lists what it can place.
pub fn timeline_events(timeline: &[Value], machine: &Machine) -> Vec<Event> {
    let mut out = Vec::new();
    for e in timeline {
        let at = e["created_at"].as_str().and_then(epoch);
        match (e["event"].as_str(), at) {
            (Some(action @ ("labeled" | "unlabeled")), Some(at)) => {
                let action = if action == "labeled" {
                    "added"
                } else {
                    "removed"
                };
                out.push(Event::new(
                    at,
                    login(&e["actor"]),
                    "label",
                    json!({"action": action, "label": e["label"]["name"]}),
                ));
            }
            (Some("commented"), Some(at)) => {
                let who = login(&e["user"]).or_else(|| login(&e["actor"]));
                let by_bot = e["user"]["type"].as_str() == Some("Bot")
                    || who.is_some_and(|w| is_machine(w, machine));
                out.push(Event::new(
                    at,
                    who,
                    "comment",
                    json!({
                        "id": e["id"],
                        "url": e["html_url"],
                        "body": e["body"].as_str().unwrap_or(""),
                        "by_bot": by_bot,
                    }),
                ));
            }
            _ => {}
        }
    }
    out
}

fn is_machine(login: &str, m: &Machine) -> bool {
    let bare = |l: &str| l.trim_end_matches("[bot]").to_ascii_lowercase();
    login.ends_with("[bot]")
        || [&m.millwright, &m.factory]
            .iter()
            .any(|x| !x.is_empty() && bare(x) == bare(login))
}

/// The edits of the question comments, from the forge's GraphQL answer of
/// the issue's comments: each `userContentEdits` entry after the first, which
/// is the comment as it was written, with the boxes ticked in that version.
/// A comment edited with no history given has one edit, at its
/// `lastEditedAt` by its `editor`, with the boxes ticked now.
pub fn edit_events(comments: &[Value]) -> Vec<Event> {
    let mut out = Vec::new();
    for c in comments {
        let body = c["body"].as_str().unwrap_or("");
        if !has_boxes(body) {
            continue;
        }
        let id = &c["databaseId"];
        let mut history: Vec<&Value> = c["userContentEdits"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["editedAt"].as_str().and_then(epoch).is_some())
            .collect();
        history.sort_by_key(|e| e["editedAt"].as_str().and_then(epoch));
        if history.len() > 1 {
            for e in &history[1..] {
                let at = e["editedAt"].as_str().and_then(epoch).unwrap_or_default();
                let editor = login(&e["editor"]);
                let text = e["diff"].as_str().unwrap_or("");
                out.push(Event::new(
                    at,
                    editor,
                    "edit",
                    json!({"comment_id": id, "editor": editor, "ticked": ticked(text),
                           "from": "history"}),
                ));
            }
        } else if let Some(at) = c["lastEditedAt"].as_str().and_then(epoch) {
            let editor = login(&c["editor"]);
            out.push(Event::new(
                at,
                editor,
                "edit",
                json!({"comment_id": id, "editor": editor, "ticked": ticked(body),
                       "from": "last_edit"}),
            ));
        }
    }
    out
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
            };
            Event::new(
                h.at,
                who,
                "state",
                json!({"from": h.before, "to": h.after, "says": h.what, "read_from": read_from}),
            )
        })
        .collect()
}

/// The ticket's state now, when industry keeps no history of it.
pub fn state_now(at: i64, state: &str) -> Event {
    Event::new(at, None, "state_now", json!({"state": state}))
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
                "press",
                json!({"press_kind": null, "choice": null, "words": p.text,
                       "wrote": wrote, "refused": null}),
            )
        })
        .collect()
}

/// What the factory API reports of issue `n`: each run `factory_sessions`
/// lists, and each cycle or planning turn `factory_status` has running.
/// `plan_line` is the factory's own line, whole; the other fields are taken
/// from it where it has them, else null. `read_at` places a line that names
/// no time of its own.
pub fn factory_events(sessions: &Value, status: &Value, n: u64, read_at: i64) -> Vec<Event> {
    let of_n = |s: &&Value| s["issue"].as_u64() == Some(n);
    let mut out = Vec::new();
    let text = |s: &Value, keys: &[&str]| -> Value {
        keys.iter()
            .find_map(|k| s[*k].as_str().filter(|t| !t.is_empty()))
            .map_or(Value::Null, |t| json!(t))
    };
    let mut push = |s: &Value, from: &str, fallback: i64| {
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
            "factory",
            json!({
                "from": from,
                "plan_line": s,
                "turn": s.get("turn").cloned().unwrap_or(Value::Null),
                "started": started,
                "ended": ended,
                "input": text(s, &["input", "answer"]),
            }),
        ));
    };
    for s in sessions["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(of_n)
    {
        push(s, "factory_sessions", read_at);
    }
    let status_at = status["time"].as_str().and_then(epoch).unwrap_or(read_at);
    for field in ["cycles", "planning"] {
        for s in status[field].as_array().into_iter().flatten().filter(of_n) {
            push(s, "factory_status", status_at);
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

    fn machine() -> Machine {
        Machine {
            millwright: "acme-bot[bot]".into(),
            factory: "acme-bot".into(),
        }
    }

    const QUESTION: &str = "Which one?\n\n- [ ] Per account\n- [x] Per address\n* [X] Both";

    #[test]
    fn ticked_reads_the_ticked_boxes_in_order() {
        assert_eq!(ticked(QUESTION), vec!["Per address", "Both"]);
        assert!(ticked("- [ ] One\n- [ ] Two").is_empty());
        assert!(ticked("no boxes [x] here").is_empty());
        assert!(ticked("- [x]   ").is_empty());
        assert!(has_boxes(QUESTION));
        assert!(!has_boxes("plain words\n- a list"));
    }

    #[test]
    fn the_timeline_gives_labels_and_comments_with_their_accounts() {
        let timeline = vec![
            json!({"event": "labeled", "created_at": "2026-11-20T10:00:00Z",
                   "actor": {"login": "janit"}, "label": {"name": READY}}),
            json!({"event": "commented", "created_at": "2026-11-20T10:05:00Z", "id": 7,
                   "html_url": "u7", "body": QUESTION,
                   "user": {"login": "acme-bot", "type": "User"}}),
            json!({"event": "unlabeled", "created_at": "2026-11-20T10:06:00Z",
                   "actor": {"login": "janit"}, "label": {"name": READY}}),
            json!({"event": "commented", "created_at": "2026-11-20T10:07:00Z", "id": 8,
                   "html_url": "u8", "body": "fine", "user": {"login": "janit", "type": "User"}}),
            json!({"event": "assigned", "created_at": "2026-11-20T10:08:00Z"}),
            json!({"event": "labeled", "actor": {"login": "janit"}, "label": {"name": "x"}}),
        ];
        let got: Vec<Value> = timeline_events(&timeline, &machine())
            .iter()
            .map(Event::to_json)
            .collect();
        assert_eq!(
            got,
            vec![
                json!({"at": "2026-11-20T10:00:00Z", "who": "janit", "kind": "label",
                       "action": "added", "label": READY}),
                json!({"at": "2026-11-20T10:05:00Z", "who": "acme-bot", "kind": "comment",
                       "id": 7, "url": "u7", "body": QUESTION, "by_bot": true}),
                json!({"at": "2026-11-20T10:06:00Z", "who": "janit", "kind": "label",
                       "action": "removed", "label": READY}),
                json!({"at": "2026-11-20T10:07:00Z", "who": "janit", "kind": "comment",
                       "id": 8, "url": "u8", "body": "fine", "by_bot": false}),
            ]
        );
    }

    #[test]
    fn edits_come_from_the_history_or_else_the_last_edit() {
        let comments = vec![
            json!({"databaseId": 7, "body": QUESTION, "lastEditedAt": "2026-11-20T11:00:00Z",
            "editor": {"login": "janit"},
            "userContentEdits": {"nodes": [
                {"editedAt": "2026-11-20T11:00:00Z", "editor": {"login": "janit"},
                 "diff": QUESTION},
                {"editedAt": "2026-11-20T10:05:00Z", "editor": {"login": "acme-bot"},
                 "diff": "Which one?\n\n- [ ] Per account\n- [ ] Per address"},
            ]}}),
            json!({"databaseId": 9, "body": "- [x] Yes\n- [ ] No",
                   "lastEditedAt": "2026-11-20T12:00:00Z", "editor": {"login": "ann"},
                   "userContentEdits": {"nodes": []}}),
            json!({"databaseId": 10, "body": "- [ ] Never edited", "lastEditedAt": null}),
            json!({"databaseId": 11, "body": "no boxes", "lastEditedAt": "2026-11-20T12:00:00Z"}),
        ];
        let got: Vec<Value> = edit_events(&comments).iter().map(Event::to_json).collect();
        assert_eq!(
            got,
            vec![
                json!({"at": "2026-11-20T11:00:00Z", "who": "janit", "kind": "edit",
                       "comment_id": 7, "editor": "janit",
                       "ticked": ["Per address", "Both"], "from": "history"}),
                json!({"at": "2026-11-20T12:00:00Z", "who": "ann", "kind": "edit",
                       "comment_id": 9, "editor": "ann",
                       "ticked": ["Yes"], "from": "last_edit"}),
            ]
        );
    }

    #[test]
    fn states_and_presses_say_who_and_what() {
        let states = state_events(&[HistoryRow {
            at: 100,
            before: "Waiting".into(),
            after: "Ready".into(),
            source: queue::ticket::Source::Person("janit".into()),
            what: format!("janit added {READY}"),
        }]);
        assert_eq!(
            states[0].to_json(),
            json!({"at": "1970-01-01T00:01:40Z", "who": "janit", "kind": "state",
                   "from": "Waiting", "to": "Ready", "says": format!("janit added {READY}"),
                   "read_from": "person"})
        );
        let presses = press_events(&[ChatRow {
            id: 1,
            login: "janit".into(),
            at: 200,
            kind: ChatKind::Press,
            text: "janit answered: Per address".into(),
            logged: Some("https://example.org/c/1".into()),
            shaped: false,
        }]);
        assert_eq!(
            presses[0].to_json(),
            json!({"at": "1970-01-01T00:03:20Z", "who": "janit", "kind": "press",
                   "press_kind": null, "choice": null, "words": "janit answered: Per address",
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
        let got = factory_events(&sessions, &status, 5, 0);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0].to_json(),
            json!({"at": "2026-11-20T10:00:00Z", "who": null, "kind": "factory",
                   "from": "factory_sessions", "plan_line": sessions["sessions"][0],
                   "turn": 2, "started": "2026-11-20T10:00:00Z", "ended": null,
                   "input": "Per address"})
        );
        assert_eq!(got[1].at, epoch("2026-11-20T12:00:00Z").unwrap());
        assert_eq!(got[1].fields["from"], "factory_status");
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
    fn the_answer_masks_every_text() {
        let ghp = format!("ghp_{}", "a".repeat(36));
        let e = Event::new(
            0,
            Some("janit"),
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
