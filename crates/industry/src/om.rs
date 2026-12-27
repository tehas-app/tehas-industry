//! Field reports from tehas-om: `industry om intake` reads a factory's
//! tehas-om outbox and files each draft on the factory's repository as the
//! industry's App. Spec `docs/specs/2026-11-21-om-intake.md`.
//!
//! Industry only reads the outbox. What it filed is kept in its own state:
//! every change of that state, the record of a done file included, is saved
//! before the pass goes on and a failed save is said, so a draft is filed
//! once and a stop files no duplicate; a write begun and not seen to end is
//! looked for in GitHub, an issue by its marker and its fingerprint's text
//! and a raise by its comment, before anything is tried again, and one that
//! is not there is tried again only once it can no longer land. Nothing it files carries
//! a `tehas:`
//! label: a field report waits for a person's approval as every ticket does.
//!
//! It reaches GitHub through the adapter's ports alone (I4 slice 21), as
//! the App's agent: `Tickets::find_marked` and a search of the
//! fingerprint's text look for a pending write, and `TicketWrites`
//! makes the labels, files the issue with its marker, and raises it with a
//! note and a label. The marker is the adapter's to write, as industry 1.0
//! wrote it, so an issue 1.0 filed is found by the same marker.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use port_site::pass::{Marked, marked};
use port_site::{
    callers, entry, pass,
    sites::{PASS, Sites},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tehas_ports::{
    AccountKind, Actor, At, Blueprint, BlueprintNo, Body, Depth, Filter, Got, Identity, Mark,
    MarkName, MarkSpec, Marker, MarkerKey, NewTicket, Outcome, Priority, Scope, Site, SitePage,
    Standing, TicketKey, Unread, WebLink, Within,
};
use ticket_text::Home;

/// The labels a field report carries, besides its priority's.
pub use queue::ticket::INDUSTRY_OM as LABEL;
/// The longest body industry files, after the neutral pass.
pub const BODY_CHARS: usize = 16_000;
const FILE_MAX: u64 = 1024 * 1024;
const HEAD: &str = "Filed by tehas-om from the live product. Not approved work: a person approves it as any ticket.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Elevate,
}

/// The part of a tehas-om draft industry reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub kind: Kind,
    pub fingerprint: String,
    pub priority: String,
    pub title: String,
    pub body: String,
}

/// One outbox file's text as a draft, or why it is skipped.
pub fn parse(text: &str) -> Result<Draft, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v.get("om").and_then(Value::as_u64) != Some(1) {
        return Err("not an om 1 draft".into());
    }
    let d = v.get("draft").ok_or("no draft")?;
    let s = |k: &str| d.get(k).and_then(Value::as_str).ok_or(format!("no {k}"));
    let kind = match s("action")? {
        "file" => Kind::File,
        "elevate" => Kind::Elevate,
        other => return Err(format!("action {other:?} is not file or elevate")),
    };
    let fingerprint = s("fingerprint")?.to_owned();
    if fingerprint.len() != 16
        || !fingerprint
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("fingerprint is not 16 lower-case hex".into());
    }
    let priority = s("priority")?.to_owned();
    if !["p1", "p2", "p3"].contains(&priority.as_str()) {
        return Err(format!("priority {priority:?} is not p1, p2 or p3"));
    }
    let title = s("title")?.trim().to_owned();
    if title.is_empty() {
        return Err("empty title".into());
    }
    Ok(Draft {
        kind,
        fingerprint,
        priority,
        title,
        body: s("body")?.to_owned(),
    })
}

/// The marker of the issue filed for `fingerprint`, which the adapter
/// writes beside the text as industry 1.0 wrote it (`<!-- tehas-om
/// fingerprint=… -->`): `queue::ticket::OM`, found by its fingerprint.
pub fn marker(fingerprint: &str) -> Result<Marker, String> {
    let name = MarkName::new(queue::ticket::OM).map_err(|_| "om's marker has no name")?;
    let field = queue::ticket::OM_FINGERPRINT;
    let key = MarkerKey::new(format!("{field}={fingerprint}"))
        .map_err(|_| format!("{fingerprint:?} is no marker's key"))?;
    Ok(Marker::Project {
        name,
        key: Some(key),
        fields: vec![(field.to_owned(), fingerprint.to_owned())],
    })
}

/// Where `repo`'s texts are filed, from the address of its page. Err: the
/// address names no host or no path, so no link could be told from a foreign
/// one.
pub fn home<'a>(repo: &'a str, page: &'a WebLink) -> Result<Home<'a>, String> {
    let whole = page.as_str();
    let address = whole.split(['?', '#']).next().unwrap_or_default();
    address
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .map(|(host, path)| (host, path.trim_matches('/')))
        .filter(|(host, path)| !host.is_empty() && !path.is_empty())
        .map(|(host, path)| Home { repo, host, path })
        .ok_or_else(|| format!("{whole:?} is no page of a project"))
}

/// The title and body as filed at `home`: through the neutral pass, the
/// title cut to [`ticket_text::TITLE_CHARS`], the head line first. The
/// marker is not in it: it goes beside the text ([`marker`]), so the body
/// ends in no white space and starts with no blank line: the adapter
/// refuses a text beside a marker that its reader would trim. A body over
/// [`BODY_CHARS`] after the pass is refused. Whether a marker still stands
/// in what this gives, the site says ([`Tracker::marked`]).
/// A title or body that holds what looks like a secret is refused too,
/// naming its shape and never its value: a draft quotes the live product's
/// logs, and a masked one would file a report with a hole in it, so the
/// draft stays in the outbox for a person. It is checked as written and
/// again after the pass: the pass drops hidden characters, which can join
/// a value split in two, and its quoting of a mention can cut an address
/// that holds a password.
pub fn text(d: &Draft, home: &Home) -> Result<(String, String), String> {
    let title = ticket_text::neutral(&d.title, home);
    let body = ticket_text::neutral(&d.body, home);
    for (part, raw, passed) in [("title", &d.title, &title), ("body", &d.body, &body)] {
        if let Some(shape) = redact::holds_secret(raw).or_else(|| redact::holds_secret(passed)) {
            return Err(format!(
                "the {part} holds what looks like a secret ({shape:?})"
            ));
        }
    }
    let title: String = title.chars().take(ticket_text::TITLE_CHARS).collect();
    if body.chars().count() > BODY_CHARS {
        return Err(format!("the body is over {BODY_CHARS} characters"));
    }
    let body = match body.trim_end() {
        "" => HEAD.to_owned(),
        body => format!("{HEAD}\n\n{body}"),
    };
    Ok((title.trim().to_owned(), body))
}

/// What industry keeps per factory: `<state>/om/<factory>.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The issue of each fingerprint filed.
    #[serde(default)]
    pub issues: BTreeMap<String, u64>,
    /// The digest of each outbox file filed, by file name.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Fingerprints with a write begun and not seen to end.
    #[serde(default)]
    pub pending: BTreeMap<String, String>,
}

pub fn state_path(state: &Path, factory: &str) -> PathBuf {
    state.join("om").join(format!("{factory}.json"))
}

pub fn load(path: &Path) -> Result<State, String> {
    Ok(provision::read_json(path)?.unwrap_or_default())
}

/// Written whole, so a crash leaves the old state or the new.
pub fn save(path: &Path, s: &State) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// One outbox file: its name, its digest and its text.
pub struct Entry {
    pub name: String,
    pub digest: String,
    pub text: String,
}

/// The outbox's `*.json` regular files of at most 1 MiB, by name. What is
/// skipped is named in `skipped`.
pub fn read_outbox(dir: &Path, skipped: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !meta.is_file() {
            skipped.push(format!("{name}: not a regular file"));
            continue;
        }
        if meta.len() > FILE_MAX {
            skipped.push(format!("{name}: over 1 MiB"));
            continue;
        }
        match std::fs::read_to_string(e.path()) {
            Ok(text) => out.push(Entry {
                digest: format!("{:x}", Sha256::digest(text.as_bytes())),
                name,
                text,
            }),
            Err(err) => skipped.push(format!("{name}: {err}")),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What one draft asks of the tracker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Recorded already: nothing.
    Done,
    /// Open an issue.
    Open,
    /// Comment on issue `n` and add the priority label.
    Raise(u64),
}

/// Pure: what a draft needs, given what was filed. A `file` draft for a
/// fingerprint that has an issue is already filed; an `elevate` for one
/// with none opens it.
pub fn step(entry_digest: &str, entry_name: &str, d: &Draft, s: &State) -> Step {
    if s.files.get(entry_name).is_some_and(|x| x == entry_digest) {
        return Step::Done;
    }
    match (d.kind, s.issues.get(&d.fingerprint)) {
        (Kind::File, Some(_)) => Step::Done,
        (Kind::Elevate, Some(n)) => Step::Raise(*n),
        (_, None) => Step::Open,
    }
}

/// Why a call to the tracker gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    why: String,
    /// What the site answered; None when it was not asked.
    outcome: Option<Outcome>,
}

impl Failed {
    /// Whether the site answered that it did not take the write, so nothing
    /// of it can land any more.
    fn refused(&self) -> bool {
        matches!(
            self.outcome,
            Some(
                Outcome::Refused(_)
                    | Outcome::Forbidden
                    | Outcome::NotFound
                    | Outcome::Conflict(_)
                    | Outcome::SignedOut
                    | Outcome::Spent { .. }
            )
        )
    }

    /// Whether the look did not see all there is: more than its bound, or a
    /// text too large to read whole.
    fn cut(&self) -> bool {
        matches!(
            self.outcome,
            Some(Outcome::Unread(Unread::Cut | Unread::TooLarge))
        )
    }
}

impl From<String> for Failed {
    fn from(why: String) -> Failed {
        Failed { why, outcome: None }
    }
}

/// The tracker the drafts are filed on: GitHub as the App in production
/// ([`OnPorts`]), a record in tests.
#[allow(async_fn_in_trait)]
pub trait Tracker {
    /// The address of the project's page. Err: it could not be read, or the
    /// site gives none. Nothing is asked of GitHub for it.
    async fn project_page(&self) -> Result<WebLink, String>;
    /// Whether `text`, as it would be filed, holds a marker. Nothing is
    /// asked of GitHub for it.
    async fn marked(&self, text: &str) -> Marked;
    /// The issue labelled [`LABEL`] that holds `fingerprint`'s marker, if
    /// any, open or closed. `since` is when the write it settles began, in
    /// seconds, when the state says.
    async fn find(&self, fingerprint: &str, since: Option<i64>) -> Result<Option<u64>, Failed>;
    /// Files an issue of `title` and `body`, `fingerprint`'s marker beside
    /// it, with `labels`.
    async fn open(
        &self,
        title: &str,
        body: &str,
        labels: &[String],
        fingerprint: &str,
    ) -> Result<u64, Failed>;
    /// Whether `issue` carries `labels` and a comment of ours made since the
    /// write it settles began (`since`, as in `find`) that is `comment` with
    /// `fingerprint`'s marker beside it: what [`Tracker::raise`] leaves.
    async fn raised(
        &self,
        issue: u64,
        comment: &str,
        labels: &[String],
        fingerprint: &str,
        since: Option<i64>,
    ) -> Result<bool, Failed>;
    /// Comments `comment` on `issue`, `fingerprint`'s marker beside it, and
    /// puts `labels` on it.
    async fn raise(
        &self,
        issue: u64,
        comment: &str,
        labels: &[String],
        fingerprint: &str,
    ) -> Result<(), Failed>;
}

/// What one pass over a factory's outbox did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub opened: Vec<(String, u64)>,
    pub raised: Vec<(String, u64)>,
    pub problems: Vec<String>,
}

/// Which part of a draft as filed still holds a marker, if one does. Err:
/// `tracker` cannot tell.
async fn holds<T: Tracker>(
    tracker: &T,
    title: &str,
    body: &str,
) -> Result<Option<&'static str>, String> {
    for (part, text) in [("title", title), ("body", body)] {
        match tracker.marked(text).await {
            Marked::No => {}
            Marked::Yes => return Ok(Some(part)),
            Marked::Untold => {
                return Err(format!(
                    "the site could not be asked whether the {part} holds a marker; not filed"
                ));
            }
        }
    }
    Ok(None)
}

/// Why nothing is written again yet for a draft whose write began at
/// `since` and was not found by a look that began at `asked`, or None when
/// it can no longer land. "Not there" counts only once the settle time the
/// adapter names has gone by since the end of the write's call, which is at
/// most [`PASS`] after it began. Both in seconds since the epoch.
fn may_still_land(since: Option<i64>, asked: i64) -> Option<String> {
    let wait = PASS.as_secs() + entry::settle_seconds();
    let until = since?.saturating_add(i64::try_from(wait).unwrap_or(i64::MAX));
    (asked <= until).then(|| {
        format!(
            "a write begun earlier was not seen to end and may still land; waiting until {}, nothing filed again before that",
            stamp(until)
        )
    })
}

/// `at`, in seconds since the epoch, as the state and the messages write it.
fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).map_or_else(|| at.to_string(), |t| t.to_rfc3339())
}

/// One pass: every new draft in `entries` to `tracker`, `state` updated as
/// each write ends. `clock` gives the seconds since the epoch: it stamps a
/// pending write as it begins, and says whether an earlier one may still
/// land. A draft is asked about
/// before anything of it is looked for or written, so one that is skipped
/// for good costs GitHub nothing, on this pass or a later one. The project's
/// page is asked for once, before the first draft's text is made. While it
/// does not read the pass ends with nothing filed and nothing recorded: what
/// `text` refuses is never read again, and these drafts are not at fault.
pub async fn intake<T: Tracker>(
    entries: &[Entry],
    repo: &str,
    state: &mut State,
    tracker: &T,
    clock: &dyn Fn() -> i64,
    save_state: &mut dyn FnMut(&State) -> Result<(), String>,
) -> Report {
    let mut r = Report::default();
    let mut page: Option<WebLink> = None;
    for e in entries {
        let d = match parse(&e.text) {
            Ok(d) => d,
            Err(why) => {
                r.problems.push(format!("{}: skipped: {why}", e.name));
                continue;
            }
        };
        if step(&e.digest, &e.name, &d, state) == Step::Done {
            if !state.files.contains_key(&e.name) {
                // The record of the done file is written into the state
                // before the save that must carry it: a save that fails
                // here loses the record and the next pass redoes the
                // write believing none was kept, so the failure is said
                // and the pass stops, as at every other save site.
                state.files.insert(e.name.clone(), e.digest.clone());
                if let Err(why) = save_state(state) {
                    r.problems.push(why);
                    return r;
                }
            }
            continue;
        }
        if page.is_none() {
            page = match tracker.project_page().await {
                Ok(read) => Some(read),
                Err(why) => {
                    r.problems.push(format!("{why}; nothing filed"));
                    return r;
                }
            };
        }
        let home = match page.as_ref().map(|page| home(repo, page)) {
            Some(Ok(home)) => home,
            Some(Err(why)) => {
                r.problems.push(format!("{why}; nothing filed"));
                return r;
            }
            None => return r,
        };
        let checked = match text(&d, &home) {
            Ok((title, body)) => match holds(tracker, &title, &body).await {
                Ok(None) => Ok((title, body)),
                Ok(Some(part)) => Err(format!(
                    "the {part} still holds a marker: the adapter writes markers alone"
                )),
                // Not recorded: the draft may be a plain one, so the next
                // pass asks again.
                Err(why) => {
                    r.problems.push(format!("{}: {why}", e.name));
                    continue;
                }
            },
            Err(why) => Err(why),
        };
        let (title, body) = match checked {
            Ok(t) => t,
            Err(why) => {
                // Said once: this version of the file is never filed and
                // nothing of it is re-written; the digest is recorded so no
                // later pass says it again. Dropping a failed save here
                // would cost a lost record and a pass reporting itself
                // clean while the next pass says it again. So the save
                // below speaks its failure and the pass stops.
                r.problems.push(format!("{}: skipped: {why}", e.name));
                state.files.insert(e.name.clone(), e.digest.clone());
                if let Err(why) = save_state(state) {
                    r.problems.push(why);
                    return r;
                }
                continue;
            }
        };
        // A write begun and not seen to end may have reached GitHub.
        let begun = state
            .pending
            .get(&d.fingerprint)
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.timestamp());
        let asked = clock();
        // For a time ahead of the clock the wait begins now. One further
        // ahead than the clocks may differ says nothing of when the write
        // began, so the look has no start to narrow by.
        let ahead = begun.is_some_and(|at| at > asked);
        let since = begun.filter(|at| *at <= asked.saturating_add(SKEW));
        let waits = may_still_land(begun.map(|at| at.min(asked)), asked);
        if state.pending.contains_key(&d.fingerprint) && !state.issues.contains_key(&d.fingerprint)
        {
            match tracker.find(&d.fingerprint, since).await {
                Ok(Some(n)) => {
                    state.issues.insert(d.fingerprint.clone(), n);
                    if d.kind == Kind::File {
                        state.files.insert(e.name.clone(), e.digest.clone());
                    }
                    state.pending.remove(&d.fingerprint);
                    if let Err(why) = save_state(state) {
                        r.problems.push(why);
                        return r;
                    }
                }
                looked => {
                    if ahead && looked.as_ref().err().is_none_or(Failed::cut) {
                        state.pending.insert(d.fingerprint.clone(), stamp(asked));
                        if let Err(why) = save_state(state) {
                            r.problems.push(why);
                            return r;
                        }
                    }
                    if let Some(why) = looked.err().map(|f| f.why).or(waits.clone()) {
                        r.problems.push(format!("{}: {why}", e.name));
                        continue;
                    }
                }
            }
        }
        let s = step(&e.digest, &e.name, &d, state);
        if s == Step::Done {
            continue;
        }
        let labels = vec![LABEL.to_owned(), queue::ticket::om(&d.priority)];
        if let Step::Raise(n) = s
            && state.pending.contains_key(&d.fingerprint)
        {
            match tracker
                .raised(n, &body, &labels[1..], &d.fingerprint, since)
                .await
            {
                Ok(true) => {
                    state.files.insert(e.name.clone(), e.digest.clone());
                    state.pending.remove(&d.fingerprint);
                    if let Err(why) = save_state(state) {
                        r.problems.push(why);
                        return r;
                    }
                    continue;
                }
                looked => {
                    let cut = looked.as_ref().is_err_and(Failed::cut);
                    if ahead && (cut || looked.is_ok()) {
                        state.pending.insert(d.fingerprint.clone(), stamp(asked));
                        if let Err(why) = save_state(state) {
                            r.problems.push(why);
                            return r;
                        }
                    }
                    if cut && waits.is_none() {
                        // Newer comments never get fewer: one that is there
                        // twice is better than one that never comes.
                        r.problems.push(format!(
                            "{}: the look for its comment could not see all comments of #{n}; it is sent again and may stand there twice",
                            e.name
                        ));
                    } else if let Some(why) = looked.err().map(|f| f.why).or(waits) {
                        r.problems.push(format!("{}: {why}", e.name));
                        continue;
                    }
                }
            }
        }
        state.pending.insert(d.fingerprint.clone(), stamp(clock()));
        if let Err(why) = save_state(state) {
            r.problems.push(why);
            return r;
        }
        let done = match s {
            Step::Open => tracker
                .open(&title, &body, &labels, &d.fingerprint)
                .await
                .map(|n| {
                    state.issues.insert(d.fingerprint.clone(), n);
                    r.opened.push((d.fingerprint.clone(), n));
                }),
            Step::Raise(n) => tracker
                .raise(n, &body, &labels[1..], &d.fingerprint)
                .await
                .map(|()| {
                    r.raised.push((d.fingerprint.clone(), n));
                }),
            Step::Done => Ok(()),
        };
        match done {
            Ok(()) => {
                state.files.insert(e.name.clone(), e.digest.clone());
                state.pending.remove(&d.fingerprint);
            }
            // Pending stays when the write may have landed: the next pass
            // looks for it first.
            Err(failed) => {
                if failed.refused() {
                    state.pending.remove(&d.fingerprint);
                }
                r.problems.push(format!("{}: {}", e.name, failed.why));
            }
        }
        if let Err(why) = save_state(state) {
            r.problems.push(why);
            return r;
        }
    }
    r
}

/// How long one question of a text's markers may take, in seconds.
const ASK: i64 = 60;

/// How many hits of the fingerprint's text a search looks at: one issue
/// is filed for a fingerprint, so a few are plenty.
const SEARCH_FIRST: NonZeroU32 = NonZeroU32::new(10).expect("ten is not zero");

/// How far before a write's start an issue it made may say it was made:
/// GitHub's clock and this host's need not agree.
const SKEW: i64 = 3600;

/// How many of the newest updated om issues the look past `find_marked`'s
/// bound reads, and of an issue's newest comments the look for a raise.
const RECENT_FIRST: NonZeroU32 = NonZeroU32::new(100).expect("a hundred is not zero");

/// A body read whole, with no comment: the text a search hit is held to.
const WHOLE_TEXT: Depth = Depth::Last {
    notes: NonZeroU32::MIN,
};

/// A ticket's own fields, with no comment.
const NO_NOTES: Depth = Depth::Cut { notes: 0 };

/// Whether `bp`'s body is ours to trust, by the rule `find_marked` keeps
/// (the lead's ruling on I4 slice 21): written by the factory's own account
/// and unedited, or last edited by it or by an account whose standing on
/// the project is Triage or higher. Unedited is a body with neither an
/// editor nor a time of its last edit: an edit whose editor nobody names
/// makes it not ours. So does anyone else's edit, or one GitHub names no
/// standing of; any other failure to read a standing is the answer.
fn vouched(bp: &Blueprint, who: &mut dyn Identity) -> Got<bool> {
    let ours = |a: &tehas_ports::Account| a.kind == AccountKind::Ours;
    if !bp.author.as_ref().is_some_and(ours) {
        return Ok(false);
    }
    match &bp.editor {
        None => Ok(bp.edited.is_none()),
        Some(e) if ours(e) => Ok(true),
        Some(e) => match &e.id {
            None => Ok(false),
            Some(id) => match who.standing(id) {
                Ok(standing) => Ok(standing >= Standing::Triage),
                Err(Outcome::NotFound) => Ok(false),
                Err(o) => Err(o),
            },
        },
    }
}

/// The issues carrying `om` made at or after `since` whose body `keep`
/// takes, read from the newest updated: an issue made since then was
/// updated since then, so the read stops at the first updated before it.
/// A page whose every issue was updated since, with more beyond it, is
/// `Unread(Cut)`: one made since may be past it.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn made_since(
    t: &mut dyn tehas_ports::Tickets,
    b: &mut dyn tehas_ports::Blueprints,
    om: &Mark,
    since: i64,
    mut keep: impl FnMut(&Blueprint) -> Got<bool>,
) -> Got<Vec<u64>> {
    let mut filter = Filter::default();
    filter.carrying = vec![om.clone()];
    let recent = t.recent(&filter, RECENT_FIRST)?;
    if recent.more && recent.items.iter().all(|d| d.updated.secs() >= since) {
        return Err(Outcome::Unread(Unread::Cut));
    }
    let mut found = Vec::new();
    for d in recent.items.iter().filter(|d| d.created.secs() >= since) {
        let Some(no) = number_of(&d.key).and_then(BlueprintNo::new) else {
            continue;
        };
        if keep(&b.blueprint(no, NO_NOTES)?)? {
            found.push(no.get());
        }
    }
    Ok(found)
}

/// Who om acts as: the App's agent, as the millwright's batch run does.
fn by() -> Actor {
    Actor::Ours(Scope::Agent)
}

/// A label of om's as a project's own mark.
fn mark_of(label: &str) -> Result<Mark, String> {
    MarkName::new(label)
        .map(Mark::Project)
        .map_err(|_| format!("{label:?} is not a label's name"))
}

/// The spec that makes a label of om's exist: its name alone, so a colour
/// or text a person gave it is kept.
fn spec_of(mark: &Mark) -> Got<MarkSpec> {
    match mark {
        Mark::Project(name) => Ok(MarkSpec {
            name: name.clone(),
            colour: None,
            about: None,
        }),
        _ => Err(Outcome::Refused(tehas_ports::Refusal::Invalid)),
    }
}

fn key_of(issue: u64) -> Result<TicketKey, String> {
    NonZeroU64::new(issue)
        .map(TicketKey::Number)
        .ok_or_else(|| "issue 0 is no issue".to_owned())
}

fn number_of(key: &TicketKey) -> Option<u64> {
    match key {
        TicketKey::Number(n) => Some(n.get()),
        _ => None,
    }
}

/// `o` in om's words after `what`.
fn said(what: &str, o: Outcome) -> Failed {
    Failed {
        why: format!("{what}: {}", o.line()),
        outcome: Some(o),
    }
}

/// GitHub as the industry's App, on one repository: the adapter's site of
/// it, the App's agent acting (I4 slice 21).
pub struct OnPorts {
    /// Given the App's account id before a look for what om filed.
    sites: Sites,
    site: Arc<dyn Site>,
}

impl OnPorts {
    /// The tracker of `repo`. Err, in plain words: no row names it.
    pub fn new(sites: &Sites, repo: &str) -> Result<OnPorts, String> {
        Ok(OnPorts {
            site: sites.site(repo)?,
            sites: sites.clone(),
        })
    }

    /// Reads the App's bot account and gives its id to the sites, since only
    /// what it wrote is ours and the site tells it by that id.
    async fn know_ours(&self, what: &'static str) -> Result<(), Failed> {
        let (id, _) = pass::bot_id_as(&self.site, callers::OM, by())
            .await
            .map_err(|o| said(what, o))?;
        self.sites.bot(id);
        Ok(())
    }

    /// One pass of the site as om, its outcome in om's words after `what`.
    async fn pass<T: Send + 'static>(
        &self,
        what: &'static str,
        run: impl FnOnce(&pass::Handles) -> Got<T> + Send + 'static,
    ) -> Result<T, Failed> {
        pass::blocking(&self.site, callers::OM, run)
            .await
            .map_err(|o| said(what, o))
    }
}

impl Tracker for OnPorts {
    async fn project_page(&self) -> Result<WebLink, String> {
        self.pass("the address of the project's page", |h| {
            h.read_page(&SitePage::Project)
        })
        .await
        .map_err(|f| f.why)?
        .ok_or_else(|| "the site gives no address of the project's page".to_owned())
    }

    /// Asked in a view of its own, whose [`ASK`] bounds the question and
    /// its repeats together.
    async fn marked(&self, text: &str) -> Marked {
        let site = Arc::clone(&self.site);
        let text = text.to_owned();
        tokio::task::spawn_blocking(move || marked(&site.until(At::new(net::now() + ASK)), &text))
            .await
            .unwrap_or(Marked::Untold)
    }

    /// The issue om filed for the fingerprint, open or closed. The App's
    /// bot account is read first ([`OnPorts::know_ours`]). Then the issues carrying [`LABEL`] whose text or a comment
    /// of ours holds the fingerprint's marker (`find_marked`): written by
    /// the bot and unedited, or last edited by it or by an account of
    /// Triage standing or higher ([`vouched`] here). If that read
    /// is past its bound, the issues carrying [`LABEL`] made since the
    /// write began (an hour before `since`, for the clocks) are read for
    /// the marker in their text, which is where a filing holds it, so one
    /// big issue cannot stop every look. When neither finds one, a search
    /// of the fingerprint's text stands beside them: a hit carrying
    /// [`LABEL`], ours by the same rule, whose text
    /// holds `tehas-om fingerprint=<fp>` as visible text (the draft's own
    /// marker, escaped by the neutral pass, as 1.0's bodies hold it). The
    /// lowest number is the one filed first. Any failure is an error, and
    /// nothing is filed.
    async fn find(&self, fingerprint: &str, since: Option<i64>) -> Result<Option<u64>, Failed> {
        let om = mark_of(LABEL)?;
        let marker = marker(fingerprint)?;
        let key = marker
            .key()
            .ok_or_else(|| "om's marker has no key".to_owned())?;
        let kind = marker.kind();
        let words = fingerprint.to_owned();
        let seen = format!(
            "{} {}={fingerprint}",
            "tehas-om",
            queue::ticket::OM_FINGERPRINT
        );
        let what = "the search for its marker";
        self.know_ours(what).await?;
        self.pass(what, move |h| {
            let mut who = h.identity(&by())?;
            let mut t = h.tickets(&by())?;
            let mut b = h.blueprints(&by())?;
            let mut found = match t.find_marked(&om, &kind, &key, None) {
                Ok(marked) => marked.items().iter().filter_map(number_of).collect(),
                Err(o) if o == Outcome::Unread(Unread::Cut) => match since {
                    Some(since) => made_since(&mut *t, &mut *b, &om, since - SKEW, |bp| {
                        Ok(bp.markers.contains(&marker) && vouched(bp, &mut *who)?)
                    })?,
                    None => return Err(o),
                },
                Err(o) => return Err(o),
            };
            if found.is_empty() {
                let hits = t.search(&words, Within::Everything, None, SEARCH_FIRST)?;
                for d in hits.items.iter().filter(|d| d.marks.contains(&om)) {
                    let Some(no) = number_of(&d.key).and_then(BlueprintNo::new) else {
                        continue;
                    };
                    let bp = b.blueprint(no, WHOLE_TEXT)?;
                    if bp.body.contains(&seen) && vouched(&bp, &mut *who)? {
                        found.push(no.get());
                    }
                }
            }
            Ok(found.into_iter().min())
        })
        .await
    }

    /// Makes each label exist, then files the issue with them, its marker
    /// beside the text. A label is asked for, not promised: the issue made
    /// is the answer.
    async fn open(
        &self,
        title: &str,
        body: &str,
        labels: &[String],
        fingerprint: &str,
    ) -> Result<u64, Failed> {
        let marks = labels
            .iter()
            .map(|l| mark_of(l))
            .collect::<Result<Vec<_>, _>>()?;
        let new = NewTicket {
            title: title.to_owned(),
            text: Body::Text(body.to_owned()),
            markers: vec![marker(fingerprint)?],
            marks,
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        };
        let posted = self
            .pass("open the issue", move |h| {
                let mut w = h.ticket_writes(&by())?;
                for m in &new.marks {
                    w.ensure_mark(&spec_of(m)?)?;
                }
                w.file(&new)
            })
            .await?;
        number_of(&posted.id)
            .ok_or_else(|| "the adapter's answer has no issue number".to_owned().into())
    }

    /// Read from the issue's newest comments. The labels are asked for too,
    /// since a raise puts them on before it comments: a comment of the same
    /// words on an issue without them is an earlier raise's. When every
    /// comment read was made since and there are more, the one looked for
    /// may be past them: `Unread(Cut)`.
    async fn raised(
        &self,
        issue: u64,
        comment: &str,
        labels: &[String],
        fingerprint: &str,
        since: Option<i64>,
    ) -> Result<bool, Failed> {
        let key = key_of(issue)?;
        let no = BlueprintNo::new(issue).ok_or_else(|| "issue 0 is no issue".to_owned())?;
        let marks = labels
            .iter()
            .map(|l| mark_of(l))
            .collect::<Result<Vec<_>, _>>()?;
        let marker = marker(fingerprint)?;
        // Two reads of one text may differ in line ends.
        let plain = |s: &str| s.replace('\r', "");
        let comment = plain(comment);
        let from = since.map_or(i64::MIN, |at| at.saturating_sub(SKEW));
        let what = "the look for its comment";
        self.know_ours(what).await?;
        self.pass(what, move |h| {
            let on = h.tickets(&by())?.ticket(&key, NO_NOTES, None)?.digest.marks;
            if !marks.iter().all(|m| on.contains(m)) {
                return Ok(false);
            }
            let newest = Depth::Last {
                notes: RECENT_FIRST,
            };
            let notes = h.blueprints(&by())?.blueprint(no, newest)?.comments;
            let ours = |c: &tehas_ports::Comment| {
                c.author
                    .as_ref()
                    .is_some_and(|a| a.kind == AccountKind::Ours)
            };
            let since = |c: &tehas_ports::Comment| c.created.secs() >= from;
            let is_it = |c: &tehas_ports::Comment| {
                since(c) && ours(c) && c.markers.contains(&marker) && plain(&c.body) == comment
            };
            if notes.items.iter().any(is_it) {
                return Ok(true);
            }
            if notes.more && notes.items.iter().all(since) {
                return Err(Outcome::Unread(Unread::Cut));
            }
            Ok(false)
        })
        .await
    }

    /// Makes each label exist, puts the labels on, then comments on the
    /// issue, the marker beside the comment: the one write a second try
    /// would repeat goes last.
    async fn raise(
        &self,
        issue: u64,
        comment: &str,
        labels: &[String],
        fingerprint: &str,
    ) -> Result<(), Failed> {
        let key = key_of(issue)?;
        let marks = labels
            .iter()
            .map(|l| mark_of(l))
            .collect::<Result<Vec<_>, _>>()?;
        let markers = vec![marker(fingerprint)?];
        let comment = comment.to_owned();
        self.pass("raise the issue", move |h| {
            let mut w = h.ticket_writes(&by())?;
            for m in &marks {
                w.ensure_mark(&spec_of(m)?)?;
            }
            // The note last: a mark put twice is done, a note is not.
            for m in &marks {
                w.mark(&key, m)?;
            }
            w.note(&key, &comment, &markers).map(|_| ())
        })
        .await
    }
}

/// The lock one pass holds in `--state`.
pub const LOCK: &str = "om.lock";

/// Why a pass stopped before it touched GitHub.
#[derive(Debug)]
pub enum Stop {
    /// Settings or secrets: 78.
    Settings(String),
}

/// `industry om intake`: one pass over every factory with `[om]`. True when
/// every draft read was filed or already filed.
///
/// Each factory's repository is reached through the seam's site of its
/// row: the rows file names the repository, the row's sockets reach the
/// host, and the host holds the tokens. The `repo` and `secrets` the
/// command is passed stood for the App's own minting; the wiring that
/// hands them in goes with its own change (I5), so they stand unused
/// here.
pub async fn once(
    s: &settings::Settings,
    _repo: &Path,
    state: &Path,
    _secrets: &Path,
    say: &mut dyn FnMut(&str),
) -> Result<bool, Stop> {
    let factories: Vec<_> = s
        .factories
        .values()
        .filter_map(|f| f.om_outbox.as_ref().map(|o| (f, o)))
        .collect();
    if factories.is_empty() {
        say("no factory has [om]; nothing to read");
        return Ok(true);
    }
    let sites = Sites::open().map_err(Stop::Settings)?;
    let mut clean = true;
    for (f, outbox) in factories {
        if f.app.is_some() {
            // Its own App's key is in its own layer; v1 files as industry's only.
            say(&format!(
                "{}: has its own [adapter] app; field reports are filed as the adapter's app of industry only, skipped",
                f.name
            ));
            clean = false;
            continue;
        }
        let mut skipped = Vec::new();
        let entries = match read_outbox(outbox, &mut skipped) {
            Ok(e) => e,
            Err(why) => {
                say(&format!("{}: {why}", f.name));
                clean = false;
                continue;
            }
        };
        for why in &skipped {
            say(&format!("{}: {why}", f.name));
        }
        let path = state_path(state, &f.name);
        let mut st = match load(&path) {
            Ok(st) => st,
            Err(why) => {
                say(&format!("{}: {why}", f.name));
                clean = false;
                continue;
            }
        };
        let gh = match OnPorts::new(&sites, &f.repo) {
            Ok(gh) => gh,
            Err(why) => {
                say(&format!("{}: {why}", f.name));
                clean = false;
                continue;
            }
        };
        let mut save_state = |st: &State| save(&path, st);
        let r = intake(&entries, &f.repo, &mut st, &gh, &net::now, &mut save_state).await;
        for (fp, n) in &r.opened {
            say(&format!("{}: filed {fp} as #{n}", f.name));
        }
        for (fp, n) in &r.raised {
            say(&format!("{}: elevated {fp} on #{n}", f.name));
        }
        for p in &r.problems {
            say(&format!("{}: {p}", f.name));
        }
        clean &= r.problems.is_empty() && skipped.is_empty();
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn draft(action: &str, fp: &str, prio: &str) -> String {
        serde_json::json!({"om": 1, "draft": {
            "action": action, "fingerprint": fp, "priority": prio, "alert": false,
            "title": "shop: TimeoutError in charge", "body": "## What the live product shows\n\n- Kind: `TimeoutError`\n",
            "signal": {}, "analysis": {}
        }})
        .to_string()
    }

    fn entry(name: &str, text: String) -> Entry {
        Entry {
            name: name.into(),
            digest: format!("{:x}", Sha256::digest(text.as_bytes())),
            text,
        }
    }

    #[derive(Default)]
    struct Record {
        next: RefCell<u64>,
        opened: RefCell<Vec<(String, String, Vec<String>)>>,
        raised: RefCell<Vec<(u64, Vec<String>)>>,
        found: Option<u64>,
        fail_open: bool,
    }

    impl Tracker for Record {
        async fn project_page(&self) -> Result<WebLink, String> {
            WebLink::new("https://code.test/o/shop").map_err(|_| "no link".to_owned())
        }
        async fn marked(&self, _text: &str) -> Marked {
            Marked::No
        }
        async fn find(
            &self,
            _fingerprint: &str,
            _since: Option<i64>,
        ) -> Result<Option<u64>, Failed> {
            Ok(self.found)
        }
        async fn open(
            &self,
            title: &str,
            body: &str,
            labels: &[String],
            _fingerprint: &str,
        ) -> Result<u64, Failed> {
            if self.fail_open {
                return Err("GitHub answered 502 to open the issue".to_owned().into());
            }
            *self.next.borrow_mut() += 1;
            self.opened
                .borrow_mut()
                .push((title.into(), body.into(), labels.to_vec()));
            Ok(100 + *self.next.borrow())
        }
        async fn raised(
            &self,
            _issue: u64,
            _c: &str,
            _labels: &[String],
            _fingerprint: &str,
            _since: Option<i64>,
        ) -> Result<bool, Failed> {
            Ok(false)
        }
        async fn raise(
            &self,
            issue: u64,
            _c: &str,
            labels: &[String],
            _fingerprint: &str,
        ) -> Result<(), Failed> {
            self.raised.borrow_mut().push((issue, labels.to_vec()));
            Ok(())
        }
    }

    fn pass(entries: &[Entry], state: &mut State, t: &Record) -> Report {
        let mut save = |_: &State| Ok(());
        let clock = || 1_000_000;
        futures_util::FutureExt::now_or_never(intake(
            entries, "o/shop", state, t, &clock, &mut save,
        ))
        .expect("the record never waits")
    }

    const FP: &str = "55e9e1dd33558317";

    /// A body of ours with a time of its last edit and no editor was edited
    /// by somebody nobody names: not ours. With neither it is unedited, and
    /// with an editor of Triage standing it stays ours.
    #[test]
    fn an_edit_by_nobody_named_is_not_ours() {
        use tehas_ports::Caller;
        use tehas_ports::fake::{FakeSite, World};
        let key = TicketKey::Number(NonZeroU64::new(7).unwrap());
        let w = World::new()
            .named("o/shop")
            .with_account("triager", AccountKind::Person, Standing::Triage)
            .ticket(7, |t| t.title("filed").text("the text"));
        let site = FakeSite::new(&w);
        let read = || {
            let no = BlueprintNo::new(7).unwrap();
            let mut b = site.blueprints(&by(), Caller::new("test")).unwrap();
            b.blueprint(no, WHOLE_TEXT).unwrap()
        };
        let mut who = site.identity(&by(), Caller::new("test")).unwrap();
        let unedited = read();
        assert!(unedited.editor.is_none() && unedited.edited.is_none());
        assert_eq!(vouched(&unedited, &mut *who), Ok(true), "unedited");
        w.edit_elsewhere(&key, "the text", "triager");
        let mut edited = read();
        assert!(edited.editor.is_some() && edited.edited.is_some());
        assert_eq!(vouched(&edited, &mut *who), Ok(true), "by a triager");
        edited.editor = None;
        assert_eq!(vouched(&edited, &mut *who), Ok(false), "by nobody named");
    }

    #[test]
    fn the_marker_is_oms_found_by_its_fingerprint() {
        let m = marker(FP).unwrap();
        assert_eq!(
            m.key().unwrap().as_str(),
            format!("fingerprint={FP}").as_str()
        );
        assert!(matches!(&m, Marker::Project { name, .. } if name.as_str() == "industry:om"));
    }

    /// The adapter refuses a text beside a marker that its reader would
    /// trim, so the body filed and noted beside om's marker neither ends
    /// in white space nor starts with a blank line, whatever the draft's
    /// body ends or starts with.
    #[test]
    fn the_composed_body_reads_back_as_sent() {
        let page = WebLink::new("https://code.test/o/shop").unwrap();
        let home = home("o/shop", &page).unwrap();
        for body in [
            "## Seen\n\n- a line\n",
            "a line  \n\n \n",
            "\n\nlate start\n",
            "",
            " \n",
        ] {
            let mut d = parse(&draft("file", FP, "p3")).unwrap();
            d.body = body.into();
            let (_, text) = text(&d, &home).unwrap();
            assert_eq!(text.trim_end(), text, "{body:?}");
            assert!(text.starts_with(HEAD), "{body:?}: {text:?}");
        }
    }

    #[test]
    fn parse_refuses_what_is_not_a_draft() {
        assert!(parse(&draft("file", FP, "p3")).is_ok());
        assert!(parse(&draft("close", FP, "p3")).is_err());
        assert!(parse(&draft("file", "ZZ", "p3")).is_err());
        assert!(parse(&draft("file", FP, "p0")).is_err());
        assert!(parse(r#"{"om":2,"draft":{}}"#).is_err());
    }

    #[test]
    fn the_filed_text_has_the_head_the_labels_and_the_marker_and_no_tehas_label() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(
            &[entry("a-file.json", draft("file", FP, "p1"))],
            &mut st,
            &t,
        );
        assert_eq!(r.opened, vec![(FP.into(), 101)]);
        let (title, body, labels) = t.opened.borrow()[0].clone();
        assert_eq!(title, "shop: TimeoutError in charge");
        assert!(body.starts_with("Filed by tehas-om"));
        assert_eq!(labels, vec!["om".to_string(), "om:p1".to_string()]);
        assert!(labels.iter().all(|l| !l.starts_with("tehas:")));
    }

    #[test]
    fn filed_once_and_elevated_on_the_same_issue() {
        let mut st = State::default();
        let t = Record::default();
        let file = entry(&format!("{FP}-file.json"), draft("file", FP, "p3"));
        pass(std::slice::from_ref(&file), &mut st, &t);
        let again = pass(std::slice::from_ref(&file), &mut st, &t);
        assert!(again.opened.is_empty() && t.opened.borrow().len() == 1);
        let up = entry(&format!("{FP}-elevate.json"), draft("elevate", FP, "p2"));
        let r = pass(&[file, up], &mut st, &t);
        assert_eq!(r.raised, vec![(FP.into(), 101)]);
        assert_eq!(t.raised.borrow()[0].1, vec!["om:p2".to_string()]);
        // A new version of the elevate file is a new elevation.
        let up2 = entry(&format!("{FP}-elevate.json"), draft("elevate", FP, "p1"));
        assert_eq!(pass(&[up2], &mut st, &t).raised.len(), 1);
    }

    #[test]
    fn an_elevation_with_no_issue_opens_one() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(&[entry("x.json", draft("elevate", FP, "p2"))], &mut st, &t);
        assert_eq!(r.opened.len(), 1);
    }

    #[test]
    fn a_failed_write_stays_pending_and_is_found_by_its_marker() {
        let mut st = State::default();
        let failing = Record {
            fail_open: true,
            ..Record::default()
        };
        let e = entry("a.json", draft("file", FP, "p3"));
        let r = pass(std::slice::from_ref(&e), &mut st, &failing);
        assert_eq!(r.problems.len(), 1);
        assert!(st.pending.contains_key(FP));
        // It reached GitHub after all: found, not filed again.
        let found = Record {
            found: Some(7),
            ..Record::default()
        };
        let r = pass(&[e], &mut st, &found);
        assert!(r.opened.is_empty() && found.opened.borrow().is_empty());
        assert_eq!(st.issues.get(FP), Some(&7));
        assert!(st.pending.is_empty());
    }

    #[test]
    fn a_bad_file_is_skipped_and_the_rest_filed() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(
            &[
                entry("a.json", "{".into()),
                entry("b.json", draft("file", FP, "p3")),
            ],
            &mut st,
            &t,
        );
        assert_eq!((r.problems.len(), r.opened.len()), (1, 1));
    }

    #[test]
    fn outbox_reads_regular_json_files_only() {
        let d = std::env::temp_dir().join(format!("om-outbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub.json")).unwrap();
        std::fs::write(d.join("b.json"), draft("file", FP, "p3")).unwrap();
        std::fs::write(d.join(".tmp.json"), "x").unwrap();
        std::fs::write(d.join("note.txt"), "x").unwrap();
        let mut skipped = Vec::new();
        let e = read_outbox(&d, &mut skipped).unwrap();
        assert_eq!(
            e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["b.json"]
        );
        assert_eq!(skipped.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
