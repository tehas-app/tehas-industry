//! What the tehas adapter makes of the answers it reads: pure functions, no
//! process, clock or file. Each says what it reads and prints the lines the
//! adapter's callers read, word for word.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, SecondsFormat, Utc};
use factory_api::{Cycle, CycleKind, HistoryLines, Status};
use queue::blocked::{self, Link, Linked, Says};
use queue::ticket::label::READY;
use tehas_ports::{
    AccountKind, Act, At, BlockerState, ChangeState, Comment, Happened, Item, Mark, Ref, State,
    TicketDigest, TicketEvent, TicketKey, TicketState, WorkItem,
};

use crate::facts::{APPROVE, NEEDS_PERSON};

/// The mark of a cycle that owns the issue.
const RUNNING: Mark = Mark::State(State::Running);
/// The mark of an issue that waits on the issues its marker names.
const BLOCK: Mark = Mark::Act(Act::Block);

/// A time of the factory's as tehas writes it: to the second, in UTC.
fn time_text(t: &DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// A time a port gives, written as tehas writes its own.
fn at_text(at: At) -> String {
    DateTime::from_timestamp(at.secs(), 0).map_or_else(|| at.secs().to_string(), |t| time_text(&t))
}

/// A ticket's key as the lines name it: its number, or its key.
pub fn key_text(key: &TicketKey) -> String {
    match key {
        TicketKey::Number(n) => n.get().to_string(),
        TicketKey::Key(k) => k.as_str().to_owned(),
    }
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
/// not stopped, and not held by its last poll. `ready` is the open issues
/// that carry the approval, read whole.
pub fn queued(ready: &[TicketDigest], held: &[String]) -> usize {
    ready
        .iter()
        .filter(|t| !t.marks.iter().any(|m| *m == RUNNING || *m == NEEDS_PERSON))
        .filter(|t| !held.contains(&key_text(&t.key)))
        .count()
}

/// `stopped <issue> <time>` for each stopped issue no open change closes:
/// the time is when the stop mark last went on, or when the issue last
/// changed where its history read holds no such event. `stopped` is the
/// open issues that carry the stop mark, each with its marks' history and
/// its open closing changes.
pub fn stops(stopped: &[WorkItem]) -> Vec<String> {
    stopped
        .iter()
        .filter(|w| w.changes.items.is_empty())
        .map(|w| {
            let t = &w.ticket;
            let marked = t
                .history
                .items
                .iter()
                .filter(|e| e.what == Happened::Marked(NEEDS_PERSON))
                .filter_map(|e| e.at)
                .next_back();
            format!(
                "stopped {} {}",
                key_text(&t.digest.key),
                at_text(marked.unwrap_or(t.digest.updated))
            )
        })
        .collect()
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
    mark_words(stops, refused, &HashSet::new())
}

/// The stops with ` refused` after the `refused` names and ` not read`
/// after the `unread` ones: a stop whose newest run was not read says so,
/// for a stop plain would read as one whose run was not a refusal.
pub fn mark_words(
    stops: &[String],
    refused: &HashSet<String>,
    unread: &HashSet<String>,
) -> Vec<String> {
    stops
        .iter()
        .map(|l| match l.split(' ').nth(1) {
            Some(n) if refused.contains(n) => format!("{l} refused"),
            Some(n) if unread.contains(n) => format!("{l} not read"),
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
    Ok(h.cycles.iter().map(ToString::to_string).collect())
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

/// The label changes a person made after `end`, from the issue's history
/// of marks put on and taken off, oldest first, then `none` or the line
/// that says a person took tehas:ready off. A person is an account of that
/// kind: a bot's, the factory's and a deleted account's changes do not
/// count. A change with no time is counted, since it cannot be placed
/// before the end. `name` is the label a mark is on the site; a mark with
/// none is left out. Only the last change of tehas:ready counts: off and on
/// again is a re-approval, not a hold.
pub fn label_changes(
    events: &[TicketEvent],
    end: Option<At>,
    name: impl Fn(&Mark) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut last = None;
    for e in events {
        let (word, mark) = match &e.what {
            Happened::Marked(m) => ("labeled", m),
            Happened::Unmarked(m) => ("unlabeled", m),
            _ => continue,
        };
        let Some(by) = e.by.as_ref().filter(|a| a.kind == AccountKind::Person) else {
            continue;
        };
        if e.at.zip(end).is_some_and(|(at, end)| at <= end) {
            continue;
        }
        let label = name(mark);
        if label.is_empty() {
            continue;
        }
        if *mark == APPROVE {
            last = Some(word);
        }
        lines.push(format!(
            "{} {word} {label} by {}",
            e.at.map_or_else(|| "-".to_owned(), at_text),
            by.login.as_str()
        ));
    }
    if lines.is_empty() {
        lines.push("none".into());
    }
    if last == Some("unlabeled") {
        lines.push(format!(
            "{READY} was taken off by a person: leave the issue out of the queue"
        ));
    }
    lines
}

/// The newest park comment, its first 900 characters, or `none`. `comments`
/// are the issue's, oldest first; a park is the comment that says
/// `pi-rukas:handoff` or `cycle stopped`, read without tehas's markers.
pub fn park_comment(comments: &[Comment]) -> String {
    comments
        .iter()
        .rfind(|c| github_client::ports::names_handoff(&c.body) || c.body.contains("cycle stopped"))
        .map_or_else(|| "none".to_owned(), |c| c.body.chars().take(900).collect())
}

/// What the newest blocked marker in `comments` says, by the one reading of
/// a marker (`queue::blocked`), whoever wrote it.
fn last_marker(comments: &[Comment]) -> Says {
    blocked::last_marker(comments.iter().map(|c| c.markers.as_slice()))
}

/// The blockers the newest marker in `comments` names. A marker that does
/// not read names none: [`part_line`] says so rather than guess at its list.
fn marker(comments: &[Comment]) -> Vec<u64> {
    match last_marker(comments) {
        Says::On(on) => on,
        Says::None | Says::Unreadable => Vec::new(),
    }
}

/// A ticket's "blocked by" links as the queue's reading takes them, and
/// whether an open one is of another repository, which it cannot name. The
/// port gives the list whole, or no item at all. `repo` is the factory's
/// `owner/name`, which every link of this project is of.
fn links_of(item: &WorkItem, repo: &str) -> (Linked, bool) {
    let mut links = Vec::new();
    let mut elsewhere = false;
    for b in &item.ticket.blockers {
        let open = b.state == BlockerState::Open;
        let number = match &b.on {
            Ref::Here(Item::Ticket(TicketKey::Number(n))) => Some(n.get()),
            Ref::Here(Item::Change(no)) => Some(no.get()),
            Ref::Here(Item::Ticket(TicketKey::Key(_))) => None,
            Ref::Elsewhere { .. } => {
                elsewhere |= open;
                continue;
            }
        };
        links.push(Link {
            number,
            open: Some(open),
            repo: Some(repo.to_owned()),
        });
    }
    (Linked { links, whole: true }, elsewhere)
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

/// A part an epic lists.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Listed {
    /// A number, of the epic's repository or of the one its reference
    /// names, which the chain reads.
    Number(Part),
    /// A sub-issue the site names only for display (another repository's,
    /// or one with a key), and whether it is open, as the epic's read gave
    /// it. Its name is never parsed, so it is not read on.
    Named { name: String, open: bool },
}

impl Listed {
    /// The part as a person writes it.
    pub fn name(&self) -> String {
        match self {
            Listed::Number(p) => p.name(),
            Listed::Named { name, .. } => name.clone(),
        }
    }
}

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
    pub parts: Vec<Listed>,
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
/// items. `own` is the epic's `owner/name`.
pub fn epic(item: &WorkItem, own: &str) -> Epic {
    let t = &item.ticket;
    let sub: Vec<Listed> = t
        .parts
        .iter()
        .map(|p| match &p.key {
            Ref::Here(TicketKey::Number(n)) => Listed::Number(Part::own(n.get())),
            Ref::Here(TicketKey::Key(k)) => Listed::Named {
                name: k.as_str().to_owned(),
                open: p.open,
            },
            Ref::Elsewhere { project, item } => Listed::Named {
                name: format!("{}#{}", project.as_str(), item.as_str()),
                open: p.open,
            },
        })
        .collect();
    let mark: Vec<Listed> = marker(&item.ticket_comments().items)
        .into_iter()
        .map(|n| Listed::Number(Part::own(n)))
        .collect();
    let (list, bare_items) = listed(&t.text, own);
    let (parts, source) = if !sub.is_empty() {
        (sub, Source::SubIssues)
    } else if !mark.is_empty() {
        (mark, Source::Marker)
    } else {
        (list.into_iter().map(Listed::Number).collect(), Source::List)
    };
    let mut seen = HashSet::new();
    let parts = parts
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect();
    Epic {
        title: t.digest.title.clone(),
        parts,
        source,
        bare_items,
    }
}

/// What the chain found for one part.
#[derive(Debug)]
pub enum Found {
    /// No issue or pull request has its number.
    Nothing,
    /// Its repository is not one this token can see.
    NoRepository,
    /// A pull request, cited where a part is listed.
    Change { state: ChangeState, title: String },
    /// An issue of another repository.
    Elsewhere(Box<TicketDigest>),
    /// A sub-issue named only for display: whether it is open.
    Named { open: bool },
    /// An issue of the factory's repository, with its comments, its links
    /// and its open closing changes.
    Here(Box<WorkItem>),
}

/// Every open blocked part's blockers, each once, in number order.
pub fn blockers<'a>(found: impl IntoIterator<Item = &'a Found>) -> Vec<u64> {
    let mut on = BTreeSet::new();
    for f in found {
        let Found::Here(item) = f else { continue };
        let t = &item.ticket.digest;
        if t.state == TicketState::Open && t.marks.contains(&BLOCK) {
            on.extend(marker(&item.ticket_comments().items));
        }
    }
    on.into_iter().collect()
}

/// A title as a part's line shows it: its first 60 characters.
fn short_title(title: &str) -> String {
    title.chars().take(60).collect()
}

/// A change's state in the chain's words.
fn change_state(s: &ChangeState) -> &'static str {
    match s {
        ChangeState::Open => "open",
        ChangeState::Merged { .. } => "merged",
        ChangeState::Closed { .. } => "closed",
    }
}

/// One part's line: where it is, what it waits for, and its title. `repo`
/// is the factory's `owner/name`, and `closed` the marker's blockers that
/// are closed or merged; one not read holds. Its "blocked by" links hold it
/// as they hold it in the queue (`queue::blocked::links`): an open link of
/// `repo` is named beside the marker's blockers, and one the chain cannot
/// name holds it all the same. A pull request, an issue of another
/// repository and a number that does not read each say so: none of them is
/// a part this factory can start, and none ends the chain's read.
pub fn part_line(name: &str, found: &Found, repo: &str, closed: &BTreeSet<u64>) -> String {
    let item = match found {
        Found::Nothing => {
            return format!("{name} not found: no issue or pull request has this number");
        }
        Found::NoRepository => {
            return format!("{name} not found: GitHub shows no such repository to this token");
        }
        Found::Change { state, title } => {
            return format!(
                "{name} cited: a pull request ({}), not a part  {}",
                change_state(state),
                short_title(title)
            );
        }
        Found::Elsewhere(t) => {
            let place = if t.state == TicketState::Open {
                "elsewhere: open in another repository, not this factory's to start"
            } else {
                "done"
            };
            return format!("{name} {place}  {}", short_title(&t.title));
        }
        Found::Named { open: false } => return format!("{name} done"),
        Found::Named { open: true } => {
            return format!(
                "{name} elsewhere: open in another repository, not this factory's to start"
            );
        }
        Found::Here(item) => item,
    };
    let t = &item.ticket.digest;
    let has = |m: &Mark| t.marks.contains(m);
    let comments = &item.ticket_comments().items;
    let blocked = has(&BLOCK);
    let unreadable = blocked && last_marker(comments) == Says::Unreadable;
    let blockers = if blocked {
        marker(comments)
    } else {
        Vec::new()
    };
    let (links, elsewhere) = links_of(item, repo);
    let (linked, unnamed) = blocked::links(&links, repo).split();
    let link_unnamed = unnamed || elsewhere;
    let mut open: Vec<u64> = blockers
        .into_iter()
        .filter(|b| !closed.contains(b))
        .collect();
    for b in linked {
        if !open.contains(&b) {
            open.push(b);
        }
    }
    open.sort_unstable();
    let place = if t.state != TicketState::Open {
        "done".to_owned()
    } else if let Some(pr) = item.changes.items.first() {
        format!("review #{}", pr.no.get())
    } else if has(&RUNNING) {
        "running".into()
    } else if has(&NEEDS_PERSON) {
        "parked".into()
    } else if !has(&APPROVE) {
        "not queued".into()
    } else if unreadable {
        "held: its blocked marker does not read".into()
    } else if !open.is_empty() {
        let named: Vec<String> = open.iter().map(|b| format!("#{b} (open)")).collect();
        format!("waits {}", named.join(", "))
    } else if link_unnamed {
        "held: a blocked-by link names an issue elsewhere or does not read".into()
    } else {
        "can start".into()
    };
    format!("{name} {place}  {}", short_title(&t.title))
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
