//! What the tehas adapter makes of the answers it reads: pure functions, no
//! process, clock or file. Each says what it reads and prints the lines the
//! adapter's callers read, word for word.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, SecondsFormat, Utc};
use factory_api::{Cycle, CycleKind, HistoryLines, Status};
use queue::blocked::{self, Link, Linked, Says};
use queue::ticket::label::{BLOCKED, NEEDS_PERSON, READY, RUNNING};
use serde_json::Value;

/// A value as jq's string interpolation writes it: a string bare, null as
/// `null`, anything else as compact JSON.
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => number_text(n),
        other => other.to_string(),
    }
}

fn number_text(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
        _ => n.to_string(),
    }
}

/// jq's truth: everything but null and false.
pub fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

/// jq's `a // b`.
fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    if truthy(a) { a } else { b }
}

/// A time of the factory's as tehas writes it: to the second, in UTC.
fn time_text(t: &DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// An optional field of a history line as jq writes it: `null` when none.
fn or_null(v: Option<impl ToString>) -> String {
    v.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

/// Seconds since the epoch of an ISO time as tehas and GitHub write it.
pub fn epoch(t: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(t).ok().map(|d| d.timestamp())
}

/// The sweep's first three lines from `tehas status --json`: health, free
/// and waiting. An answer that does not read as a status is no status.
///
/// Free is the tightest room that is known: a full slice or an expired limit
/// starts nothing however many slots are free. No room (paused, or no poll
/// yet) is none. The slice's room counts the slot the refresh lane keeps
/// (`room.refreshes`), which a cycle cannot take.
pub fn status_lines(status: &str) -> Result<Vec<String>, String> {
    let status = Status::parse(status).map_err(|_| "no status from the factory")?;
    let health = if status.stale {
        "health stale".to_owned()
    } else {
        format!("health {} {}", status.state, status.reasons.join("; "))
    };
    let free = status.room.map_or(0, |room| {
        let slice = room
            .slice
            .map(|s| i64::from(s) - i64::from(room.refreshes.unwrap_or(0)));
        [room.cycles.map(i64::from), slice, room.limit.map(i64::from)]
            .into_iter()
            .flatten()
            .min()
            .map_or(0, |m| m.max(0))
    });
    let waiting = status.demand.as_ref().map_or(0, |d| d.waiting);
    Ok(
        [health, format!("free {free}"), format!("waiting {waiting}")]
            .into_iter()
            .map(|l| l.strip_suffix(' ').map(str::to_owned).unwrap_or(l))
            .collect(),
    )
}

/// The issues the dispatcher's last poll held with `skip` or `wait`, from
/// the tail of its log: the poll's lines are those within three minutes of
/// its newest one. Each issue once, in text order.
pub fn held(log: &str) -> Vec<String> {
    let lines: Vec<&str> = log.lines().collect();
    let Some(end) = lines
        .last()
        .and_then(|l| l.split_whitespace().next())
        .and_then(epoch)
    else {
        return Vec::new();
    };
    let mut held = BTreeSet::new();
    for line in lines.iter().rev() {
        let mut words = line.split_whitespace();
        let Some(s) = words.next().and_then(epoch) else {
            break;
        };
        if end - s > 180 {
            break;
        }
        let n = words.nth(1).unwrap_or("");
        let n = n.strip_prefix('#').unwrap_or(n);
        held.insert(n.strip_suffix(':').unwrap_or(n).to_owned());
    }
    held.into_iter().collect()
}

/// How many of the ready issues the dispatcher could start: not running,
/// not stopped, and not held by its last poll. `issues` is `gh issue list
/// --json number,labels`.
pub fn queued(issues: &Value, held: &[String]) -> Result<usize, String> {
    let list = issues.as_array().ok_or("the ready issues are not a list")?;
    Ok(list
        .iter()
        .filter(|i| !labels(i).iter().any(|l| l == RUNNING || l == NEEDS_PERSON))
        .filter(|i| !held.contains(&text(&i["number"])))
        .count())
}

fn labels(item: &Value) -> Vec<String> {
    let names = match &item["labels"] {
        Value::Array(l) => l,
        Value::Object(_) => match &item["labels"]["nodes"] {
            Value::Array(l) => l,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    names.iter().map(|l| text(&l["name"])).collect()
}

/// The search for stopped issues, for [`stops`].
pub const STOPS_QUERY: &str = "
      query($q: String!) { search(query: $q, type: ISSUE, first: 50) { nodes { ... on Issue {
        number updatedAt
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
        timelineItems(itemTypes: [LABELED_EVENT], last: 20) { nodes { ... on LabeledEvent {
          createdAt label { name } } } } } } } }";

/// `stopped <issue> <time>` for each stopped issue no open pull request
/// closes: the time is when the stop label last went on, or when the issue
/// was last updated where that is not in the answer.
pub fn stops(answer: &Value) -> Result<Vec<String>, String> {
    let nodes = answer["data"]["search"]["nodes"]
        .as_array()
        .ok_or("the answer has no search")?;
    Ok(nodes
        .iter()
        .filter(|i| {
            or(
                &i["closedByPullRequestsReferences"]["totalCount"],
                &Value::from(0),
            ) == 0
        })
        .map(|i| {
            let labelled = i["timelineItems"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["label"]["name"] == NEEDS_PERSON)
                .map(|e| &e["createdAt"])
                .next_back()
                .unwrap_or(&Value::Null);
            format!(
                "stopped {} {}",
                text(&i["number"]),
                text(or(labelled, &i["updatedAt"]))
            )
        })
        .collect())
}

/// The issues whose newest work run was a start the factory refused before
/// any step, from the cycles of `tehas history --json`.
pub fn refused(cycles: &[Cycle]) -> HashSet<String> {
    let mut newest: HashMap<u64, &Cycle> = HashMap::new();
    for c in cycles.iter().filter(|c| c.kind == CycleKind::Work) {
        newest.insert(c.issue, c);
    }
    newest
        .into_iter()
        .filter(|(_, c)| {
            c.outcome.as_deref() == Some("refused") && c.step.as_deref().is_none_or(str::is_empty)
        })
        .map(|(i, _)| i.to_string())
        .collect()
}

/// The stops with ` refused` after those [`refused`] names.
pub fn mark_refused(stops: &[String], refused: &HashSet<String>) -> Vec<String> {
    stops
        .iter()
        .map(|l| match l.split(' ').nth(1) {
            Some(n) if refused.contains(n) => format!("{l} refused"),
            _ => l.clone(),
        })
        .collect()
}

/// The cycles and planning turns of `tehas history --json`, those that
/// read; none when the answer is no history. A line of a kind industry does
/// not know is left out: its end is not a run's end.
pub fn cycles(history: &str) -> Vec<Cycle> {
    factory_api::History::parse(history).map_or_else(
        |_| Vec::new(),
        |h| {
            h.cycles
                .into_iter()
                .filter(|c| matches!(c.kind, CycleKind::Work | CycleKind::Plan))
                .collect()
        },
    )
}

/// Each line of `tehas history --json` as tehas printed it, one compact
/// object a line. An answer that does not read as a history is an error.
pub fn cycle_lines(history: &str) -> Result<Vec<String>, String> {
    let h = HistoryLines::parse(history).map_err(|e| e.to_string())?;
    Ok(h.cycles.iter().map(Value::to_string).collect())
}

/// The `fs` lines of `factory disk` (`factory_api::disk`) as the sweep's
/// lines, at the floor given in bytes. A file system both paths share is one
/// line. `fs-other` (`/tmp`, a scratch disk) is smaller by design and not
/// held to the floor.
pub fn disk_lines(disk: &str, floor: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    disk.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let field = |i: usize| w.get(i).copied().unwrap_or("");
            let one = (field(4), field(2), field(3));
            (field(0) == "fs" && seen.insert(one))
                .then(|| format!("disk {} {} {} {floor}", one.0, one.1, one.2))
        })
        .collect()
}

/// park-evidence's "last runs": the newest three runs of the issue.
pub fn last_runs(cycles: &[Cycle]) -> Vec<String> {
    cycles[cycles.len().saturating_sub(3)..]
        .iter()
        .map(|c| {
            format!(
                "{} {} step={} cap={} kind={} provider={}",
                or_null(c.ended.as_ref().map(time_text)),
                or_null(c.outcome.as_ref()),
                or_null(c.step.as_ref()),
                c.cap.as_deref().unwrap_or("-"),
                c.failure_kind.as_deref().unwrap_or("-"),
                or_null(c.provider)
            )
        })
        .collect()
}

/// When the issue's newest run ended, if the history says.
pub fn last_end(cycles: &[Cycle]) -> Option<String> {
    cycles.last()?.ended.as_ref().map(time_text)
}

/// The label changes a person made since `end`, from the issue's events (a
/// list of pages), then `none` or the line that says a person took
/// tehas:ready off. Only the last change of tehas:ready counts: off and on
/// again is a re-approval, not a hold.
pub fn label_changes(pages: &Value, end: &str) -> Vec<String> {
    let events = pages
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| p.as_array().into_iter().flatten());
    let mut lines = Vec::new();
    let mut last = String::new();
    for e in events {
        let event = text(&e["event"]);
        if event != "labeled" && event != "unlabeled" {
            continue;
        }
        let actor = e["actor"]["login"].as_str().unwrap_or("");
        if actor.ends_with("[bot]") || text(&e["created_at"]).as_str() <= end {
            continue;
        }
        let line = format!(
            "{} {event} {} by {}",
            text(&e["created_at"]),
            text(&e["label"]["name"]),
            text(&e["actor"]["login"])
        );
        if line.split_whitespace().nth(2) == Some(READY) {
            last.clone_from(&event);
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push("none".into());
    }
    if last == "unlabeled" {
        lines.push(format!(
            "{READY} was taken off by a person: leave the issue out of the queue"
        ));
    }
    lines
}

/// The newest park comment, its first 900 characters, or `none`.
pub fn park_comment(issue: &Value) -> String {
    issue["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .rfind(|c| {
            let b = c["body"].as_str().unwrap_or("");
            github_client::ports::names_handoff(b) || b.contains("cycle stopped")
        })
        .map_or_else(
            || "none".to_owned(),
            |c| match &c["body"] {
                Value::String(b) => b.chars().take(900).collect(),
                _ => "none".to_owned(),
            },
        )
}

/// The blockers the newest marker in an issue's comments names, by the one
/// reading of a marker (`queue::blocked`), as text. A marker that does not
/// read names none: [`part_line`] says so rather than guess at its list.
fn marker(issue: &Value) -> Vec<String> {
    match last_marker(issue) {
        Says::On(on) => on.iter().map(u64::to_string).collect(),
        Says::None | Says::Unreadable => Vec::new(),
    }
}

// What the queue core reads of a node of today's GraphQL answer, typed
// through the adapter's words: its comments' blocked markers, by any
// account, and its "blocked by" links. It goes when the sweep reads
// WorkItem on Operator handles (I4, slice 16).

/// The newest blocked marker among the node's comments.
fn last_marker(issue: &Value) -> Says {
    let texts: Vec<_> = issue["comments"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| github_client::legacy::blocked(c["body"].as_str().unwrap_or("")))
        .collect();
    blocked::last_marker(texts.iter().map(Vec::as_slice))
}

/// The node's links, read with `blockedBy { totalCount nodes { number state
/// repository { nameWithOwner } } }`. A missing list, or one cut short of
/// its count, is not whole.
fn links_of(issue: &Value) -> Linked {
    let list = &issue["blockedBy"];
    let read = list["nodes"].as_array();
    let whole = match (list["totalCount"].as_u64(), read) {
        (Some(total), Some(read)) => total <= read.len() as u64,
        _ => false,
    };
    let links = read
        .into_iter()
        .flatten()
        .map(|b| Link {
            number: b["number"].as_u64(),
            open: github_client::legacy::is_open(&b["state"]),
            repo: b["repository"]["nameWithOwner"].as_str().map(str::to_owned),
        })
        .collect();
    Linked { links, whole }
}

/// An issue or pull request an epic names: its number, and its repository
/// when that is not the epic's own (lower case, as GitHub compares names).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    pub repo: Option<String>,
    pub number: u64,
}

impl Part {
    /// A number of the epic's own repository.
    pub fn own(number: u64) -> Self {
        Self { repo: None, number }
    }

    /// The part as a person writes it: `#n`, or `owner/name#n` elsewhere.
    pub fn name(&self) -> String {
        match &self.repo {
            None => format!("#{}", self.number),
            Some(r) => format!("{r}#{}", self.number),
        }
    }
}

/// A part of `repo` when that names another repository than `own`, else
/// of the epic's own. `repo` is already checked as `owner/name`.
fn part_of(repo: &str, number: u64, own: &str) -> Part {
    let repo = repo.to_ascii_lowercase();
    if repo == own.to_ascii_lowercase() {
        Part::own(number)
    } else {
        Part {
            repo: Some(repo),
            number,
        }
    }
}

/// A character GitHub allows in an owner's or a repository's name.
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// `owner/name` when `s` is exactly that.
fn repo_name(s: &str) -> Option<&str> {
    let (o, n) = s.split_once('/')?;
    let ok = |p: &str| !p.is_empty() && p.chars().all(name_char);
    (ok(o) && ok(n) && n != "." && n != "..").then_some(s)
}

/// The digits that open `s`, as a number, when what follows them ends the
/// word: `#2457c5` is a colour and `#12_x` a name, not references.
fn number_at(s: &str) -> Option<u64> {
    let len = s.bytes().take_while(u8::is_ascii_digit).count();
    let after = s[len..].chars().next();
    if len == 0 || len > 9 || after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    s[..len].parse().ok().filter(|n| *n > 0)
}

/// The text of `line` outside its code spans: GitHub links no reference in
/// code, and a stylesheet or a command quoted there is where a `#` and
/// digits are expected.
fn outside_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('`') {
        out.push_str(&rest[..at]);
        let ticks = rest[at..].bytes().take_while(|b| *b == b'`').count();
        let fence = &rest[at..at + ticks];
        let after = &rest[at + ticks..];
        match after.find(fence) {
            Some(end) => {
                out.push(' ');
                rest = &after[end + ticks..];
            }
            None => {
                out.push_str(fence);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The references in one line of an epic's body, as GitHub links them: a
/// bare `#n` of the epic's own repository, `owner/name#n`, and an issue's
/// or a pull request's address on github.com. `own` is the epic's
/// `owner/name`. A `#` after a letter, `/`, `&` or `=` begins no reference:
/// a fragment, an entity or a value.
pub fn references(line: &str, own: &str) -> Vec<Part> {
    let text = outside_code(line);
    let mut found: Vec<(usize, Part)> = Vec::new();
    for (at, _) in text.match_indices('#') {
        let Some(n) = number_at(&text[at + 1..]) else {
            continue;
        };
        let before = &text[..at];
        // The character that ends the word may be wider than a byte, as a
        // quote mark in `“#12”` is.
        let word_at = before
            .char_indices()
            .rfind(|(_, c)| !(name_char(*c) || *c == '/'))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let word = &before[word_at..];
        if word.is_empty() {
            let prev = before.chars().next_back();
            if prev.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '&' | '=' | '/'))) {
                found.push((at, Part::own(n)));
            }
        } else if let Some(repo) = repo_name(word) {
            found.push((at, part_of(repo, n, own)));
        }
    }
    for (at, _) in text.match_indices("github.com/") {
        if text[..at].ends_with(|c: char| name_char(c) && c != '.') {
            continue;
        }
        let mut seg = text[at + "github.com/".len()..].splitn(4, '/');
        let (Some(o), Some(r), Some(kind), Some(rest)) =
            (seg.next(), seg.next(), seg.next(), seg.next())
        else {
            continue;
        };
        let repo = format!("{o}/{r}");
        if !matches!(kind, "issues" | "pull") || repo_name(&repo).is_none() {
            continue;
        }
        if let Some(n) = number_at(rest) {
            found.push((at, part_of(&repo, n, own)));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, p)| p).collect()
}

/// A body's list items outside fenced code: lines that start with `- `,
/// `* ` or `1. `, after any blanks.
fn list_items(body: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut fence: Option<&str> = None;
    for line in body.split('\n') {
        let rest = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| rest.starts_with(m));
        match (fence, mark) {
            (None, Some(m)) => {
                fence = Some(m);
                continue;
            }
            (Some(f), Some(m)) if f == m => {
                fence = None;
                continue;
            }
            (Some(_), _) => continue,
            (None, None) => {}
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let item = rest.starts_with("- ")
            || rest.starts_with("* ")
            || (digits > 0 && rest[digits..].starts_with(". "));
        if item {
            items.push(line);
        }
    }
    items
}

/// The references of a body's list items, and how many items name none.
fn listed(body: &str, own: &str) -> (Vec<Part>, usize) {
    let mut found = Vec::new();
    let mut bare = 0;
    for item in list_items(body) {
        let refs = references(item, own);
        if refs.is_empty() {
            bare += 1;
        }
        found.extend(refs);
    }
    (found, bare)
}

/// The epic read for [`epic`].
pub const EPIC_QUERY: &str = "query($o: String!, $r: String!, $n: Int!) { repository(owner: $o, name: $r) { issue(number: $n) {
      title body subIssues(first: 50) { nodes { number repository { nameWithOwner } } } comments(last: 100) { nodes { body } } } } }";

/// Where an epic's parts were read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    SubIssues,
    Marker,
    /// The references of the body's list items: the epic has neither
    /// sub-issues nor a marker.
    List,
}

/// What the chain reads of an epic.
#[derive(Debug, PartialEq, Eq)]
pub struct Epic {
    pub title: String,
    pub parts: Vec<Part>,
    pub source: Source,
    /// The body's list items that name no issue.
    pub bare_items: usize,
}

impl Epic {
    /// The line after the epic's own, which says where its parts came from,
    /// so an epic with no linked parts does not read as one that has them,
    /// nor as one with none at all.
    pub fn source_line(&self) -> String {
        match (self.source, self.parts.is_empty()) {
            (Source::SubIssues, _) => "parts: its sub-issues".into(),
            (Source::Marker, _) => "parts: its own blocked marker; it has no sub-issues".into(),
            (Source::List, false) => {
                "parts: the issues its body's list names; it has no sub-issues".into()
            }
            (Source::List, true) if self.bare_items > 0 => format!(
                "no parts found: no sub-issues, no blocked marker, and none of the body's {} list items names an issue",
                self.bare_items
            ),
            (Source::List, true) => {
                "no parts found: no sub-issues, no blocked marker, and no list in the body".into()
            }
        }
    }
}

/// The epic's title and its parts in order: its sub-issues, else the issues
/// its own blocked marker names, else the references of its body's list
/// items. `own` is the epic's `owner/name`. None when the answer has no
/// issue.
pub fn epic(answer: &Value, own: &str) -> Option<Epic> {
    let e = &answer["data"]["repository"]["issue"];
    let sub: Vec<Part> = e["subIssues"]["nodes"]
        .as_array()?
        .iter()
        .filter_map(|n| {
            let number = n["number"].as_u64()?;
            Some(match n["repository"]["nameWithOwner"].as_str() {
                Some(r) => part_of(repo_name(r)?, number, own),
                None => Part::own(number),
            })
        })
        .collect();
    let mark: Vec<Part> = marker(e)
        .iter()
        .filter_map(|n| n.parse().ok().map(Part::own))
        .collect();
    let (list, bare_items) = listed(e["body"].as_str().unwrap_or(""), own);
    let (parts, source) = if !sub.is_empty() {
        (sub, Source::SubIssues)
    } else if !mark.is_empty() {
        (mark, Source::Marker)
    } else {
        (list, Source::List)
    };
    let mut seen = HashSet::new();
    let parts = parts
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect();
    Some(Epic {
        title: text(&e["title"]),
        parts,
        source,
        bare_items,
    })
}

/// The alias a part's repository is read under: its name in hex, so two
/// names never share one and every alias is a GraphQL name.
fn repo_alias(repo: &str) -> String {
    let hex: String = repo.bytes().map(|b| format!("{b:02x}")).collect();
    format!("x{hex}")
}

const ISSUE_FIELDS: &str = "number state title labels(first: 20) { nodes { name } }
        comments(last: 50) { nodes { body } }
        blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { number } }";

/// The read of the parts' states, labels and blockers, and the variables
/// it takes beside `$o` and `$r`. A number is asked as an issue or a pull
/// request, in the repository its reference names: an epic's body cites
/// pull requests and other repositories' issues as well as its parts.
pub fn parts_query(parts: &[Part]) -> (String, Value) {
    let ask = |n: u64| {
        format!(
            " p{n}: issueOrPullRequest(number: {n}) {{ __typename ... on Issue {{ {ISSUE_FIELDS} }} ... on PullRequest {{ number state title }} }}"
        )
    };
    let mut own = String::new();
    let mut others: Vec<(String, String)> = Vec::new();
    for p in parts {
        match &p.repo {
            None => own.push_str(&ask(p.number)),
            Some(r) => match others.iter_mut().find(|(name, _)| name == r) {
                Some((_, q)) => q.push_str(&ask(p.number)),
                None => others.push((r.clone(), ask(p.number))),
            },
        }
    }
    let mut vars = serde_json::Map::new();
    let mut head = String::from("query($o: String!, $r: String!");
    let mut body = format!(" repository(owner: $o, name: $r) {{{own} }}");
    for (repo, q) in &others {
        let alias = repo_alias(repo);
        let (o, n) = repo.split_once('/').unwrap_or((repo, ""));
        head.push_str(&format!(", $o{alias}: String!, $r{alias}: String!"));
        body.push_str(&format!(
            " {alias}: repository(owner: $o{alias}, name: $r{alias}) {{{q} }}"
        ));
        vars.insert(format!("o{alias}"), Value::from(o));
        vars.insert(format!("r{alias}"), Value::from(n));
    }
    (format!("{head}) {{{body} }}"), Value::Object(vars))
}

/// Whether the parts read's errors are all about parts that cannot be read
/// (a number with no issue or pull request, a repository this token cannot
/// see): those are named on their own lines. Any other error, or one
/// without a path to a part, fails the read.
pub fn parts_errors(answer: &Value) -> Result<(), String> {
    for e in answer["errors"].as_array().into_iter().flatten() {
        let kind = e["type"].as_str().unwrap_or("");
        let path: Vec<&str> = e["path"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let part = |p: &str| {
            p.strip_prefix('p')
                .is_some_and(|n| n.parse::<u64>().is_ok())
        };
        let elsewhere = path.first().is_some_and(|a| a.starts_with('x'));
        let at_part = match path.as_slice() {
            ["repository", p] => part(p),
            [_, p] if elsewhere => part(p),
            [_] => elsewhere,
            _ => false,
        };
        let allowed = kind == "NOT_FOUND" || (kind == "FORBIDDEN" && elsewhere);
        if !(at_part && allowed) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("GraphQL: {why}"));
        }
    }
    Ok(())
}

/// Every open blocked part's blockers, each once, in number order.
pub fn blockers(info: &Value) -> Vec<u64> {
    let mut found = BTreeSet::new();
    for part in info["data"]["repository"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        if part["state"] != "OPEN" || !labels(part).iter().any(|l| l == BLOCKED) {
            continue;
        }
        found.extend(marker(part).iter().filter_map(|b| b.parse::<u64>().ok()));
    }
    found.into_iter().collect()
}

/// The read of the blockers' states.
pub fn blockers_query(blockers: &[u64]) -> String {
    let mut q = String::from("query($o: String!, $r: String!) { repository(owner: $o, name: $r) {");
    for b in blockers {
        q.push_str(&format!(
            " b{b}: issueOrPullRequest(number: {b}) {{ ... on Issue {{ number state }} ... on PullRequest {{ number state }} }}"
        ));
    }
    q.push_str(" } }");
    q
}

/// Each blocker's state, by its number as text.
pub fn states(answer: &Value) -> Result<HashMap<String, String>, String> {
    let repo = answer["data"]["repository"]
        .as_object()
        .ok_or("the answer has no repository")?;
    Ok(repo
        .values()
        .filter(|v| !v.is_null())
        .map(|v| (text(&v["number"]), text(&v["state"])))
        .collect())
}

/// A title as a part's line shows it: its first 60 characters.
fn short_title(i: &Value) -> String {
    match &i["title"] {
        Value::String(t) => t.chars().take(60).collect(),
        other => text(other),
    }
}

/// One part's line: where it is, what it waits for, and its title. `repo`
/// is the factory's `owner/name`. Its "blocked by" links hold it as they
/// hold it in the queue (`queue::blocked::links`): an open link of `repo`
/// is named beside the marker's blockers, and one the chain cannot name
/// holds it all the same. A pull request, an issue of another repository
/// and a number that does not read each say so: none of them is a part
/// this factory can start, and none ends the chain's read.
pub fn part_line(
    info: &Value,
    part: &Part,
    repo: &str,
    states: &HashMap<String, String>,
) -> String {
    let name = part.name();
    let at = match &part.repo {
        None => &info["data"]["repository"],
        Some(r) => &info["data"][repo_alias(r)],
    };
    let i = &at[format!("p{}", part.number)];
    if i.is_null() {
        let why = if part.repo.is_some() && at.is_null() {
            "GitHub shows no such repository to this token"
        } else {
            "no issue or pull request has this number"
        };
        return format!("{name} not found: {why}");
    }
    if i["__typename"] == "PullRequest" {
        let state = text(&i["state"]).to_ascii_lowercase();
        return format!(
            "{name} cited: a pull request ({state}), not a part  {}",
            short_title(i)
        );
    }
    if part.repo.is_some() {
        let place = if i["state"] == "CLOSED" {
            "done"
        } else {
            "elsewhere: open in another repository, not this factory's to start"
        };
        return format!("{name} {place}  {}", short_title(i));
    }
    let l = labels(i);
    let has = |name: &str| l.iter().any(|x| x == name);
    let blocked = has(BLOCKED);
    let unreadable = blocked && last_marker(i) == Says::Unreadable;
    let blockers = if blocked { marker(i) } else { Vec::new() };
    let (linked, link_unnamed) = blocked::links(&links_of(i), repo).split();
    // A link's state is read with it; a marker's blocker from `states`.
    let mut open: Vec<(u64, String)> = blockers
        .iter()
        .filter_map(|b| {
            let s = states.get(b).map_or("OPEN", String::as_str);
            let open = !s.contains("CLOSED") && !s.contains("MERGED");
            open.then(|| (b.parse().ok(), s.to_ascii_lowercase()))
        })
        .filter_map(|(b, s)| Some((b?, s)))
        .collect();
    for b in linked {
        if !open.iter().any(|(n, _)| *n == b) {
            open.push((b, "open".into()));
        }
    }
    open.sort_unstable();
    let closing = i["closedByPullRequestsReferences"]["nodes"]
        .as_array()
        .and_then(|n| n.first());
    let closed = i["state"] == "CLOSED";
    let place = if closed {
        "done".to_owned()
    } else if let Some(pr) = closing {
        format!("review #{}", text(&pr["number"]))
    } else if has(RUNNING) {
        "running".into()
    } else if has(NEEDS_PERSON) {
        "parked".into()
    } else if !has(READY) {
        "not queued".into()
    } else if unreadable {
        "held: its blocked marker does not read".into()
    } else if !open.is_empty() {
        let named: Vec<String> = open.iter().map(|(b, s)| format!("#{b} ({s})")).collect();
        format!("waits {}", named.join(", "))
    } else if link_unnamed {
        "held: a blocked-by link names an issue elsewhere or does not read".into()
    } else {
        "can start".into()
    };
    format!("{name} {place}  {}", short_title(i))
}

/// The chain's last line: the parts that run or can start. The list ends
/// with a blank, as the adapter has always printed it.
pub fn head_line(lines: &[String]) -> String {
    let head: String = lines
        .iter()
        .filter(|l| {
            let mut w = l.splitn(2, ' ');
            let first = w.next().unwrap_or("");
            let rest = w.next().unwrap_or("");
            first.len() > 1
                && first.starts_with('#')
                && first[1..].bytes().all(|b| b.is_ascii_digit())
                && (rest.starts_with("running") || rest.starts_with("can start"))
        })
        .map(|l| format!("{} ", l.split(' ').next().unwrap_or("")))
        .collect();
    if head.is_empty() {
        "head: none: every open part waits, is parked or is not queued".into()
    } else {
        format!("head: {head}")
    }
}

/// What follow keeps of the factory's log lines: the lines a person would
/// act on, each once, and again only when it changes; errors always, since
/// one that repeats on consecutive polls is the signal.
#[derive(Default)]
pub struct Follow {
    seen: HashSet<String>,
}

impl Follow {
    /// The line to print, if any.
    pub fn take(&mut self, line: &str) -> Option<String> {
        if line.is_empty() || line.contains("lane keeps") || line.starts_with("==>") {
            return None;
        }
        let wanted = [
            "start #",
            "done #",
            "park",
            "conflict",
            "refresh of",
            "ERROR",
            "WARN",
            "failed",
        ];
        if !wanted.iter().any(|w| line.contains(w)) {
            return None;
        }
        if !line.contains("ERROR") && !line.contains("failed") {
            let rest = line.split_once(' ').map_or(line, |(_, r)| r);
            if !self.seen.insert(rest.to_owned()) {
                return None;
            }
        }
        Some(line.to_owned())
    }
}

/// The time a printed line carries, which follow keeps as its mark.
pub fn line_time(line: &str) -> Option<&str> {
    let b = line.as_bytes();
    let dated =
        b.len() >= 5 && &b[..2] == b"20" && b[2..4].iter().all(u8::is_ascii_digit) && b[4] == b'-';
    dated.then(|| line.split(' ').next().unwrap_or(line))
}

/// The mark as a time to replay from: the first 32 bytes, only what a time
/// is written with, so nothing else reaches the factory's shell.
pub fn mark_time(raw: &[u8]) -> String {
    raw.iter()
        .take(32)
        .map(|&b| b as char)
        .filter(|c| c.is_ascii_digit() || matches!(c, 'T' | 'Z' | ':' | '-'))
        .collect()
}

/// The agent images the host still has, `<ISO time> <tag>`, from `docker
/// images --format "{{.Tag}} {{.CreatedAt}}"`.
pub fn image_eras(images: &str) -> Vec<String> {
    images
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let tag = *w.first()?;
            let b = tag.as_bytes();
            let ok = b.len() == 11
                && b[..6].iter().all(u8::is_ascii_digit)
                && b[6] == b'-'
                && b[7..].iter().all(u8::is_ascii_digit);
            ok.then(|| {
                format!(
                    "{}T{}Z {tag}",
                    w.get(1).copied().unwrap_or(""),
                    w.get(2).copied().unwrap_or("")
                )
            })
        })
        .collect()
}

/// Run outcomes grouped by the agent image in use when each run started:
/// the runs, those with a pull request, the median minutes and the caps.
/// `eras` are `<ISO time> <tag>` lines in order. An interrupted run, or one
/// the factory refused for a setting, is left out of the counts.
pub fn eras_report(work: &[Cycle], eras: &[String]) -> Result<Vec<String>, String> {
    let bounds: Vec<(i64, &str)> = eras
        .iter()
        .filter_map(|l| {
            let (t, name) = l.split_once(' ')?;
            Some((epoch(t)?, name))
        })
        .collect();
    let mut groups: Vec<(String, Vec<(&Cycle, i64)>)> = Vec::new();
    for c in work {
        let time = |t: Option<DateTime<Utc>>, k: &str| {
            t.map(|t| t.timestamp()).ok_or_else(|| {
                format!(
                    "a run's {k} time does not read (#{} in the history)",
                    c.issue
                )
            })
        };
        let (started, ended) = (time(c.started, "started")?, time(c.ended, "ended")?);
        let era = bounds
            .iter()
            .rfind(|(t, _)| *t <= started)
            .map_or("before the first known image", |(_, n)| n)
            .to_owned();
        let mins = (ended - started).div_euclid(60);
        match groups.iter_mut().find(|(e, _)| *e == era) {
            Some((_, g)) => g.push((c, mins)),
            None => groups.push((era, vec![(c, mins)])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (era, runs) in groups {
        let r: Vec<&(&Cycle, i64)> = runs
            .iter()
            .filter(|(c, _)| c.status != Some(78) && c.outcome.as_deref() != Some("interrupted"))
            .collect();
        let prs = r.iter().filter(|(c, _)| c.pr.is_some()).count();
        let mut mins: Vec<i64> = r.iter().map(|(_, m)| *m).collect();
        mins.sort_unstable();
        let median = mins
            .get(mins.len() / 2)
            .map_or_else(|| "-".to_owned(), i64::to_string);
        let mut caps: Vec<&str> = r
            .iter()
            .map(|(c, _)| c.cap.as_deref().unwrap_or("-"))
            .collect();
        caps.sort_unstable();
        let mut counted: Vec<(&str, usize)> = Vec::new();
        for cap in caps {
            match counted.last_mut() {
                Some((v, n)) if *v == cap => *n += 1,
                _ => counted.push((cap, 1)),
            }
        }
        let caps: Vec<String> = counted.iter().map(|(v, n)| format!("{v}={n}")).collect();
        out.push(format!(
            "== {era}: {} runs, {prs} PRs, median {median} min",
            r.len()
        ));
        out.push(format!("   caps: {}", caps.join(" ")));
    }
    Ok(out)
}
