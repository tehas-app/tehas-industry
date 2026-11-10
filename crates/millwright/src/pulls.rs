//! A factory's pull requests: which are stuck, and the title prefixes of
//! tehas-app/tehas#1179 for a factory that does not keep them itself. The
//! rule is in [`queue::pull`]; a factory that lists [`FEATURE`] writes its own
//! titles and this writes none, so the two never fight over one. Only what
//! the factory's bot opened from a cycle's branch is read: a person's pull
//! request is never touched.

use std::collections::BTreeSet;

use chrono::DateTime;
use queue::pull::{self, Mark};
use serde_json::Value;

/// The feature `tehas api --json` lists on a release that keeps the prefixes.
pub use factory_api::PR_TITLE as FEATURE;

/// The label whose newest event is when a cycle stopped.
pub use queue::ticket::label::NEEDS_PERSON as STOP_LABEL;

const MARKER: &str = "<!-- pi-rukas:handoff issue=";
const PROSE: &str = "stopped on the cap `";

/// An open pull request as GitHub gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub draft: bool,
    /// The head branch.
    pub head: String,
    /// The head commit, whose checks [`Checks`] reads.
    pub head_sha: String,
    /// The author as REST names it: `<slug>[bot]` for an app.
    pub author: String,
    pub labels: Vec<String>,
    /// The issues it closes.
    pub issues: Vec<Linked>,
}

/// An issue a pull request closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub number: u64,
    pub labels: Vec<String>,
    /// When [`STOP_LABEL`] last went on it.
    pub stopped: Option<String>,
    /// Its last comments, oldest first.
    pub notes: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub author: String,
    pub body: String,
}

pub trait Titles {
    fn pulls(&self, repo: &str) -> Result<Vec<Pull>, String>;
    fn set_title(&self, repo: &str, number: u64, title: &str) -> Result<(), String>;
}

/// Who writes a factory's titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeper {
    Factory,
    Millwright,
}

/// Who keeps the titles, from what `tehas api --json` printed. An answer that
/// does not read, or that is of another repository, is an error, and the
/// caller writes no title (rule 2).
pub fn keeper(api: &str, repo: &str) -> Result<Keeper, String> {
    let api = factory_api::Api::parse(api).map_err(|e| format!("tehas api: {e}"))?;
    if !api.repo.eq_ignore_ascii_case(repo) {
        return Err(format!("tehas api is of {}, not {repo}", api.repo));
    }
    Ok(if api.has(FEATURE) {
        Keeper::Factory
    } else {
        Keeper::Millwright
    })
}

/// A login: `<name>`, or `<slug>[bot]` for an app.
pub fn is_login(login: &str) -> bool {
    settings::is_login(login.strip_suffix("[bot]").unwrap_or(login))
}

impl Pull {
    /// The factory's own: from a cycle's branch, by its login.
    fn is_factorys(&self, login: &str) -> bool {
        pull::issue_of(&self.head).is_some() && self.author.eq_ignore_ascii_case(login)
    }

    /// The issue its branch names, among those it closes. When it is not
    /// there the state cannot be read.
    fn linked(&self) -> Result<&Linked, String> {
        let number = pull::issue_of(&self.head).unwrap_or(0);
        self.issues
            .iter()
            .find(|i| i.number == number)
            .ok_or_else(|| format!("it does not close issue #{number}"))
    }

    fn mark(&self, issue: &Linked) -> Mark {
        let on_issue: BTreeSet<&str> = issue.labels.iter().map(String::as_str).collect();
        let on_pull: BTreeSet<&str> = self.labels.iter().map(String::as_str).collect();
        pull::mark(&on_issue, &on_pull)
    }
}

/// Brings each of the factory's titles to the rule, or with [`Keeper::Factory`]
/// only says where one differs, which a factory's bare title for a pull request
/// that needs a person does not. One line for each pull request that needs a
/// word. A failed write is a line, and the rest go on.
pub fn keep(
    host: &impl Titles,
    repo: &str,
    login: &str,
    keeper: Keeper,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for p in host.pulls(repo)?.iter().filter(|p| p.is_factorys(login)) {
        let issue = match p.linked() {
            Ok(i) => i,
            Err(why) => {
                lines.push(format!("left #{} {why}", p.number));
                continue;
            }
        };
        let want = pull::titled(&p.title, p.mark(issue));
        if want == p.title {
            continue;
        }
        if want.is_empty() {
            lines.push(format!("left #{} its title is only a prefix", p.number));
        } else if keeper == Keeper::Factory {
            // The factory also reads what the labels do not show: a bare
            // title on a pull request that needs a person is its call.
            let cleared =
                p.mark(issue) == Mark::Halt && pull::titled(&p.title, Mark::Clear) == p.title;
            if !cleared {
                lines.push(format!("differs #{} {want}", p.number));
            }
        } else {
            lines.push(match host.set_title(repo, p.number, &want) {
                Ok(()) => format!("titled #{} {want}", p.number),
                Err(why) => format!("failed #{} {why}", p.number),
            });
        }
    }
    Ok(lines)
}

/// The cap in one of the factory's comments on `issue`: pi-rukas's handoff
/// marker, or the words tehas's cycle writes where it has no marker.
pub fn cap_of(body: &str, issue: u64) -> Option<String> {
    if let Some(at) = body.find(MARKER) {
        let rest = &body[at + MARKER.len()..];
        let (number, rest) = rest.split_once(" cap=")?;
        let cap = rest.split_whitespace().next()?;
        return (number == issue.to_string() && cap != "none").then(|| cap.to_owned());
    }
    let at = body.find(PROSE)? + PROSE.len();
    let (cap, _) = body[at..].split_once('`')?;
    (!cap.is_empty()).then(|| cap.to_owned())
}

/// How long ago `since` was, at `now`: `3h5m`, or `2d3h` past a day. None for a
/// time that does not read or has not come.
pub fn ago(since: &str, now: i64) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(since).ok()?.timestamp();
    let seconds = now.checked_sub(at).filter(|s| *s >= 0)?;
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    Some(if days > 0 {
        format!("{days}d{hours}h")
    } else {
        format!("{hours}h{minutes}m")
    })
}

/// What a pull request's checks say. A read that was refused or cut short is
/// [`Checks::Unreadable`], never a pass: on one install GitHub answered a
/// check read with 403, and the line then looked like a green one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    /// Every check finished and none failed.
    Ok,
    /// A check failed, timed out, was cancelled or waits on an action.
    Failing,
    /// A check has not finished.
    Pending,
    /// The head has no check run and no status.
    None,
    Unreadable,
}

impl Checks {
    pub fn word(self) -> &'static str {
        match self {
            Checks::Ok => "ok",
            Checks::Failing => "failing",
            Checks::Pending => "pending",
            Checks::None => "none",
            Checks::Unreadable => "unreadable",
        }
    }
}

/// The checks of a head from REST's two answers: its check runs
/// (`commits/<sha>/check-runs`) and its combined status (`commits/<sha>/status`).
/// A failure seen is a failure even in a list that was cut short; anything else
/// in one is unreadable, as is an answer without the fields it should have.
pub fn checks_of(runs: &Value, status: &Value) -> Checks {
    let (Some(list), Some(total)) = (runs["check_runs"].as_array(), runs["total_count"].as_u64())
    else {
        return Checks::Unreadable;
    };
    let (Some(state), Some(statuses)) = (status["state"].as_str(), status["total_count"].as_u64())
    else {
        return Checks::Unreadable;
    };
    let mut seen = Vec::new();
    for run in list {
        seen.push(match (run["status"].as_str(), run["conclusion"].as_str()) {
            (Some("completed"), Some("success" | "neutral" | "skipped")) => Checks::Ok,
            (Some("completed"), Some(_)) => Checks::Failing,
            (Some(_), _) => Checks::Pending,
            (None, _) => Checks::Unreadable,
        });
    }
    // With no status at all GitHub says `pending`: that is no status, not one
    // that waits.
    if statuses > 0 {
        seen.push(match state {
            "success" => Checks::Ok,
            "failure" | "error" => Checks::Failing,
            "pending" => Checks::Pending,
            _ => Checks::Unreadable,
        });
    }
    if seen.contains(&Checks::Failing) {
        Checks::Failing
    } else if total != list.len() as u64 || seen.contains(&Checks::Unreadable) {
        Checks::Unreadable
    } else if seen.contains(&Checks::Pending) {
        Checks::Pending
    } else if seen.is_empty() {
        Checks::None
    } else {
        Checks::Ok
    }
}

/// The factory's pull requests stopped by the rule, one line each, and one
/// for each whose state cannot be read. The cap and the time are what GitHub
/// says, or `-`. `checks` is asked only for a stuck one.
pub fn stuck(
    pulls: &[Pull],
    login: &str,
    now: i64,
    checks: impl Fn(&Pull) -> Checks,
) -> Vec<String> {
    let mut lines = Vec::new();
    for p in pulls.iter().filter(|p| p.is_factorys(login)) {
        let issue = match p.linked() {
            Ok(i) => i,
            Err(why) => {
                lines.push(format!("left #{} {why}", p.number));
                continue;
            }
        };
        if p.mark(issue) != Mark::Halt {
            continue;
        }
        let cap = issue
            .notes
            .iter()
            .rev()
            .filter(|n| n.author.eq_ignore_ascii_case(login))
            .find_map(|n| cap_of(&n.body, issue.number));
        let since = issue.stopped.as_deref();
        lines.push(format!(
            "stuck #{} issue={} cap={} draft={} checks={} since={} for={} {}",
            p.number,
            issue.number,
            cap.as_deref().unwrap_or("-"),
            if p.draft { "yes" } else { "no" },
            checks(p).word(),
            since.unwrap_or("-"),
            since.and_then(|s| ago(s, now)).as_deref().unwrap_or("-"),
            p.title,
        ));
    }
    lines
}
