//! Millwright's records, shaped into what the `millwright-decisions` and
//! `millwright-inbox` verbs print: its own actions, newest first, each with
//! the precedent it rested on and how it ended, and what is left to a person.
//!
//! These two verbs answer from millwright's tickets index (crate
//! `millwright`, `tickets::Index`), which holds every factory of the industry
//! in one database. They do not go through a factory's MCP server, so
//! `MW_MCP_URL` and `MW_MCP_KEY_FILE` stay the source of the client for
//! `call` and the factory verbs and nothing here.
//!
//! The index is read through the [`Records`] trait, so a test hands the
//! shapers rows of its own; the command implements it over the real database.

use serde_json::{Map, Value, json};
use settings;

/// The most comments kept with one decision, so one long argument cannot
/// crowd the answer out.
pub const COMMENTS_MAX: usize = 10;
/// The most characters of one comment.
pub const TEXT_MAX: usize = 500;
/// The most tickets read for the precedents of one decision, the bound
/// millwright's own check puts on the precedent it names.
pub const PRECEDENTS_MAX: usize = 10;
/// The most decisions and inbox tickets one call reads.
pub const RECORDS_MAX: u64 = 50;

/// The label of what is left to a person, the same one the millwright's
/// checks put on an issue it cannot decide (`millwright::pulls::STOP_LABEL`).
pub const STOP_LABEL: &str = "needs-human-attention";

/// The kinds a decision may be filtered by: the words of
/// `millwright::marker::Action`, the only action vocabulary the index holds.
/// What every marker of tehas's and millwright's starts with.
const MARKET: &str = "<!-- tehas:";

pub const KINDS: [&str; 4] = ["retry", "change", "person", "ask"];

/// Whether `kind` names one of millwright's actions.
pub fn is_kind(kind: &str) -> bool {
    KINDS.contains(&kind)
}

/// A ticket a decision rested on, as the record names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub project: String,
    pub issue: u64,
    pub comment: Option<u64>,
    /// `sig`: a park of it stopped the same way; `text`: its words match.
    pub found_by: String,
}

impl Citation {
    /// A citation of a ticket, or of one comment of it, and how it was found.
    pub fn new(project: &str, issue: u64, comment: Option<u64>, found_by: &str) -> Citation {
        Citation {
            project: project.to_owned(),
            issue,
            comment,
            found_by: found_by.to_owned(),
        }
    }

    fn value(&self) -> Value {
        let mut out = Map::new();
        out.insert("project".to_owned(), json!(self.project));
        out.insert("issue".to_owned(), json!(self.issue));
        if let Some(c) = self.comment {
            out.insert("comment".to_owned(), json!(c));
        }
        out.insert("found_by".to_owned(), json!(self.found_by));
        Value::Object(out)
    }
}

/// One comment, as a record prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub id: u64,
    pub by: String,
    pub at: String,
    pub text: String,
}

impl Said {
    fn value(&self) -> Value {
        json!({"id": self.id, "by": self.by, "at": self.at, "text": self.text})
    }
}

/// One of millwright's past decisions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub project: String,
    pub issue: u64,
    /// The comment that carries the marker.
    pub comment: u64,
    /// One of [`KINDS`].
    pub action: String,
    pub at: String,
    /// How it ended: `parked again`, or how the ticket ended.
    pub then: String,
    /// The park `sig` the decision rested on, when the record holds one.
    pub sig: Option<String>,
    /// The tickets the decision names as its precedent.
    pub precedents: Vec<Citation>,
    /// The comments of the ticket, oldest first, at most [`COMMENTS_MAX`].
    pub comments: Vec<Said>,
}

impl Decision {
    /// The record as one JSON value, which the verb prints on a line.
    pub fn value(&self) -> Value {
        let mut out = Map::new();
        out.insert("project".to_owned(), json!(self.project));
        out.insert("issue".to_owned(), json!(self.issue));
        out.insert("comment".to_owned(), json!(self.comment));
        out.insert("action".to_owned(), json!(self.action));
        out.insert("at".to_owned(), json!(self.at));
        out.insert("then".to_owned(), json!(self.then));
        if let Some(sig) = &self.sig {
            out.insert("sig".to_owned(), json!(sig));
        }
        if !self.precedents.is_empty() {
            out.insert(
                "precedents".to_owned(),
                Value::Array(self.precedents.iter().map(Citation::value).collect()),
            );
        }
        if !self.comments.is_empty() {
            out.insert(
                "comments".to_owned(),
                Value::Array(self.comments.iter().map(Said::value).collect()),
            );
        }
        Value::Object(out)
    }
}

/// One ticket left to a person: #40's inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub project: String,
    pub issue: u64,
    pub title: String,
    /// `open` or `closed`.
    pub state: String,
    /// How the ticket stands, in the index's own words.
    pub resolution: String,
    pub at: String,
    /// The last thing written on it, which is what a person reads first.
    pub said: Option<Said>,
}

impl Left {
    /// The record as one JSON value, which the verb prints on a line.
    pub fn value(&self) -> Value {
        let mut out = Map::new();
        out.insert("project".to_owned(), json!(self.project));
        out.insert("issue".to_owned(), json!(self.issue));
        out.insert("title".to_owned(), json!(self.title));
        out.insert("state".to_owned(), json!(self.state));
        out.insert("resolution".to_owned(), json!(self.resolution));
        out.insert("at".to_owned(), json!(self.at));
        if let Some(s) = &self.said {
            out.insert("said".to_owned(), s.value());
        }
        Value::Object(out)
    }
}

/// Whether two GitHub logins are one account: logins do not care for case,
/// and an App is `<slug>[bot]` in REST and `<slug>` in GraphQL. The records
/// read a login a person typed in the settings against authors GitHub itself
/// wrote into the index, so the comparison cannot be byte for byte.
pub fn same_login(a: &str, b: &str) -> bool {
    slug(a).eq_ignore_ascii_case(slug(b))
}

/// A login without the App's `[bot]`, which REST adds and GraphQL leaves off.
/// Settings keep a login as `is_login` wrote it, so the suffix, if any, is
/// what is left to take off.
pub fn slug(login: &str) -> &str {
    login.strip_suffix("[bot]").unwrap_or(login)
}

/// The fold of a login: lower case, without the App's `[bot]`, which is what
/// GitHub compares and what a statement may narrow its rows to with `=`. The
/// record still asks [`same_login`] of the row it read, so the fold only ever
/// lets too many rows through, never one too few, and a record cannot vanish
/// over a letter's case or a `[bot]`.
pub fn login_fold(login: &str) -> String {
    slug(login).to_ascii_lowercase()
}

/// Whether the caller may read `project`'s records: the settings name it as a
/// factory millwright decides for.
pub fn readable(allowed: &[String], project: &str) -> bool {
    allowed.iter().any(|p| p == project)
}

/// The decisions, newest first, of the projects the caller may read, of the
/// kinds asked for, under the precedent rule:
///
/// - a decision of a project the caller may not read is not shown at all;
/// - a decision that rests only on another project's precedent is not shown
///   either, so one project's private text never answers for another;
/// - a decision with a readable precedent beside an unreadable one is shown,
///   with the unreadable citations left out of its record.
///
/// A citation of the decision's own project is one the caller may read, since
/// the decision itself is shown.
pub fn decisions(found: &[Decision], allowed: &[String], kinds: &[&str]) -> Vec<Value> {
    let mut kept: Vec<&Decision> = found
        .iter()
        .filter(|d| readable(allowed, &d.project))
        .filter(|d| kinds.is_empty() || kinds.contains(&d.action.as_str()))
        .filter(|d| {
            d.precedents.is_empty()
                || d.precedents
                    .iter()
                    // A project name is what the settings call it, not a
                    // login: exact, since `is_name` allows no case to fold.
                    .any(|c| c.project == d.project || readable(allowed, &c.project))
        })
        .collect();
    kept.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then(b.comment.cmp(&a.comment))
            .then(b.project.cmp(&a.project))
            .then(b.issue.cmp(&a.issue))
    });
    kept.iter()
        .map(|d| {
            let mut kept = (*d).clone();
            kept.precedents.retain(|c| readable(allowed, &c.project));
            // A sig says nothing a caller can check on its own, and it may
            // have come from a project the caller may not read: it is printed
            // only beside a precedent the caller may read.
            if kept.precedents.is_empty() {
                kept.sig = None;
            }
            kept.value()
        })
        .collect()
}

/// The inbox, newest first, of the projects the caller may read.
pub fn inbox(found: &[Left], allowed: &[String]) -> Vec<Value> {
    let mut kept: Vec<&Left> = found
        .iter()
        .filter(|r| readable(allowed, &r.project))
        .collect();
    kept.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then(b.issue.cmp(&a.issue))
            .then(b.project.cmp(&a.project))
    });
    kept.iter().map(|r| r.value()).collect()
}

/// Text cut to [`TEXT_MAX`] characters, with an ellipsis when it was cut.
pub fn cut(text: &str) -> String {
    if text.chars().count() <= TEXT_MAX {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(TEXT_MAX).collect();
    out.push('…');
    out
}

/// A comment's text as the record shows it. millwright writes its decision's
/// marker as the first line; tehas writes a park's marker above or below the
/// words of the stop. Either marker is bookkeeping, so the words a person
/// reads are what is left of the body, and the cut is marked.
pub fn said_text(body: &str) -> String {
    let mut said = body;
    if let Some(line) = said.lines().next().filter(|l| is_marker(l)) {
        // The line and its newline.
        said = said.get(line.len() + 1..).unwrap_or("");
    }
    // A marker further down is not what a person reads either.
    if let Some(at) = said.find(MARKET) {
        said = &said[..at];
    }
    cut(said.trim())
}

/// Whether `s` is a park `sig`: 64 lower-case hex characters, the only form
/// millwright's own park reader (`millwright::marker::park`) takes. A `sig` is
/// printed only when it is one, so a record never says parked beside a sig no
/// park could have written.
pub fn is_sig(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `line` is one of tehas's or millwright's own markers, written for
/// the index and not for the person reading the ticket.
fn is_marker(line: &str) -> bool {
    line.trim_start().starts_with(MARKET)
}

/// Whether `body` carries `label` in the index's JSON list of labels.
pub fn has_label(labels: &str, label: &str) -> bool {
    serde_json::from_str::<Vec<String>>(labels).is_ok_and(|v| v.iter().any(|l| l == label))
}

/// The most comments read for one ticket, oldest first.
pub const fn comments_max() -> usize {
    COMMENTS_MAX
}

/// How a ticket ended, in the index's words, from the columns of its
/// `tickets` table. The same reading as `millwright::tickets`' own, kept here
/// because this crate does not depend on it.
pub fn resolution(
    pull: bool,
    state: &str,
    reason: Option<&str>,
    merged: bool,
    labels: &str,
) -> String {
    match (pull, state) {
        (true, _) if merged => "merged",
        (true, "closed") => "closed without merging",
        (false, "closed") if has_label(labels, "tehas:shipped") => {
            "shipped: a merged pull request closed it"
        }
        (false, "closed") if reason == Some("not_planned") => "closed as not planned",
        (false, "closed") => "closed",
        (_, _) if has_label(labels, STOP_LABEL) => "open, parked",
        (true, _) if has_label(labels, "tehas:awaiting-merge") => "open, awaiting merge",
        _ => "open",
    }
    .to_owned()
}

/// A record whose `then` comes from a park by `bot` after the decision, or
/// from how the ticket ended. The index's own `Index::past` answers only for
/// a decision that started a cycle; these verbs answer for every action, so
/// the caller gives the rows and this decides what came of each.
pub fn then(parked_after: bool, ended: impl FnOnce() -> String) -> String {
    if parked_after {
        "parked again".to_owned()
    } else {
        ended()
    }
}

/// The tickets a comment names as its precedent: every `#<n>` or
/// `<project>#<n>` in its text, in the order they are written, each one the
/// index holds and none the decision's own ticket. `found` says whether the
/// index holds that ticket; a citation of a ticket it does not have is
/// dropped, so a marker no one can check is never shown as precedent.
pub fn cited(
    body: &str,
    here: &str,
    issue: u64,
    mut found: impl FnMut(&str, u64) -> bool,
) -> Vec<Citation> {
    let mut out: Vec<Citation> = Vec::new();
    // A citation is `#12` or `owner/name#12`, with or without the space:
    // GitHub's own form and the one a sentence reads best. The project is a
    // settings' name (`is_name`) or a repository's `owner/name`.
    let citation = |head: &str, number: &str| -> Option<(String, u64)> {
        let project = match head {
            "" => here.to_owned(),
            p if settings::is_repo(p) || settings::is_name(p) => p.to_owned(),
            _ => return None,
        };
        // Digits only, and no leading zero: the same check the verbs make of
        // an issue number on their own command line.
        let n = number.parse::<u64>().ok()?;
        if number.starts_with('0') {
            return None;
        }
        Some((project, n))
    };
    // A number is a run of digits that follows a `#`, and the project is the
    // run of name characters before it, if any.
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    for (at, _) in body.match_indices('#') {
        // Past the `#` itself: the number is what follows it.
        let (_, after) = body.split_at(at + 1);
        let before = &body[..at];
        let head = before
            .rsplit(|c: char| {
                !(c.is_alphanumeric() || c == '/' || c == '-' || c == '.' || c == '_')
            })
            .next()
            .unwrap_or("");
        let number = after
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap_or("");
        if !digits(number) {
            continue;
        }
        let Some((project, n)) = citation(head, number) else {
            continue;
        };
        // A ticket is not its own precedent.
        if project == here && n == issue {
            continue;
        }
        if out.iter().any(|c| c.project == project && c.issue == n) || !found(&project, n) {
            continue;
        }
        out.push(Citation::new(&project, n, None, "text"));
        if out.len() == PRECEDENTS_MAX {
            break;
        }
    }
    out
}

/// The rows of the records, read from millwright's tickets index by the
/// command. A test hands rows of its own, so the shaping is checked without a
/// database.
pub trait Records {
    /// Millwright's decisions in `projects`, of any action. `me` is
    /// millwright's login: only its own comments count.
    fn decisions(
        &self,
        projects: &[String],
        me: &str,
        bot: &str,
        limit: u64,
    ) -> Result<Vec<Decision>, String>;

    /// The tickets of `projects` that carry `label`, newest first.
    fn left(&self, projects: &[String], label: &str, limit: u64) -> Result<Vec<Left>, String>;
}
