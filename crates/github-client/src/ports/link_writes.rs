//! The tickets port's writes of a ticket's type, its links and the
//! targets on GitHub (I4, slice 8b): `set_kind`, `wait_on`,
//! `stop_waiting`, `add_part`, `remove_part`, `new_target` and
//! `edit_target`. They hold to the rules of `ticket_writes`: who may
//! write, the read before a write, one request sent once through
//! `Items::send_write`, and a 2xx held to what was asked.
//!
//! - A type is GitHub's issue type, set by its name on the issue
//!   (`PATCH .../issues/{n}` with `type`), or taken off with `null`.
//! - A wait is GitHub's "blocked by" link and a part its sub-issue, each
//!   made and taken off by GitHub's GraphQL mutation, as industry 1.0's
//!   fields pass writes its links (workshop-sync/src/fields.rs). The
//!   mutation's answer names both issues, and a part's names the child's
//!   parent after it, so the answer shows the write applied.
//! - A target is a milestone, `TargetId` its number, as the reads give it.
//!   A ticket's target is its milestone, set by its number on the issue
//!   (`PATCH .../issues/{n}` with `milestone`), or taken off with `null`
//!   (I4 slice 19). The issue's milestone is read first, so the target it
//!   has already is done with nothing sent; a set that may have landed is
//!   settled by that read again, never sent twice.
//!
//! A link already there, or already gone, is done with nothing sent. A
//! loop is `Refused(Cycle)` before anything is sent, found by reading the
//! links of this project from the other end, as tehas-ports' fake refuses
//! one at any remove; a walk longer than `PAGE` issues is `Unread(Cut)`.
//! Only this project's links are followed: another project's issue ends
//! the walk.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tehas_ports::{
    At, Did, Got, Item, Kind, Outcome, Refusal, Sent, TargetEdit, TargetId, TicketKey,
};

use super::issue_reads::{
    CUT, INCONSISTENT, Items, MALFORMED, PAGE, Page, Repo, alias, of_items, several_vars,
};
use super::pools::GRAPHQL;
use super::ticket_writes::{NOT_APPLIED, Name, invalid, unsent};
use super::tickets::number;
use crate::{Answer, Method};

/// The fields the read before a wait asks of each issue: its node id, and
/// the issues it waits on, one page.
pub(crate) const WAITS_FIELDS: &str =
    "id blockedBy(first: 100) { totalCount nodes { number repository { nameWithOwner } } }";

/// The fields the walk for a loop of waits asks of each issue it reaches.
pub(crate) const BLOCKERS_FIELDS: &str =
    "blockedBy(first: 100) { totalCount nodes { number repository { nameWithOwner } } }";

/// The fields the read before a part's link asks of each issue: its node
/// id and its parent.
pub(crate) const PART_FIELDS: &str = "id parent { number repository { nameWithOwner } }";

/// The field the walk up a parent's parents asks of each.
pub(crate) const PARENT_FIELDS: &str = "parent { number repository { nameWithOwner } }";

/// The field the read before a type asks: the issue's type.
pub(crate) const KIND_FIELDS: &str = "issueType { name }";

/// The field the read before a target's set asks: the issue's milestone.
pub(crate) const TARGET_FIELDS: &str = "milestone { number }";

/// `key` waits on `on`.
pub(crate) const WAIT_ON: &str = "mutation($issue: ID!, $blocking: ID!) { done: addBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } blockingIssue { number } } }";

/// `key` no longer waits on `on`.
pub(crate) const STOP_WAITING: &str = "mutation($issue: ID!, $blocking: ID!) { done: removeBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } blockingIssue { number } } }";

/// `part` made a sub-issue of `issue`.
pub(crate) const ADD_PART: &str = "mutation($issue: ID!, $part: ID!) { done: addSubIssue(input: {issueId: $issue, subIssueId: $part}) { issue { number } subIssue { number parent { number } } } }";

/// `part` taken out of `issue`'s sub-issues.
pub(crate) const REMOVE_PART: &str = "mutation($issue: ID!, $part: ID!) { done: removeSubIssue(input: {issueId: $issue, subIssueId: $part}) { issue { number } subIssue { number parent { number } } } }";

/// How many parents up the walk for a loop of parts goes. GitHub nests
/// sub-issues eight deep; a chain past this bound is `Unread(Cut)`.
const PARENTS_MAX: usize = 10;

/// An issue another names: its number and its project.
#[derive(Deserialize)]
struct Linked {
    number: u64,
    repository: Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waits {
    id: String,
    blocked_by: Page<Linked>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Blockers {
    blocked_by: Page<Linked>,
}

#[derive(Deserialize)]
struct Parted {
    id: String,
    parent: Option<Linked>,
}

#[derive(Deserialize)]
struct ParentOf {
    parent: Option<Linked>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KindNode {
    issue_type: Option<Name>,
}

/// An issue's milestone, as the read before a target's set gives it.
#[derive(Deserialize)]
struct TargetNode {
    milestone: Option<Num>,
}

/// The body of an issue's target set: the milestone's number, or `null`
/// to take it off.
#[derive(Serialize)]
struct MilestoneBody {
    milestone: Option<u64>,
}

/// GitHub's answer to an issue's target set: the issue and its milestone.
#[derive(Deserialize)]
struct TargetSet {
    number: u64,
    #[serde(default)]
    milestone: Option<Num>,
}

/// GitHub's answer to an issue's type set.
#[derive(Deserialize)]
struct KindSet {
    number: u64,
    #[serde(default, rename = "type")]
    kind: Option<Name>,
}

/// The body of a GraphQL mutation.
#[derive(Serialize)]
struct Mutation<'a, V> {
    query: &'a str,
    variables: V,
}

#[derive(Serialize)]
struct WaitVars<'a> {
    issue: &'a str,
    blocking: &'a str,
}

#[derive(Serialize)]
struct PartVars<'a> {
    issue: &'a str,
    part: &'a str,
}

/// The body of an issue's type set: its name, or `null` to take it off.
#[derive(Serialize)]
struct KindBody<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
}

/// The body of a milestone made or changed: only what is asked.
/// `due_on: Some(None)` sends `null`, a date taken off.
#[derive(Serialize)]
struct TargetBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_on: Option<Option<String>>,
}

/// GitHub's answer to a milestone made or changed.
#[derive(Deserialize)]
struct Milestone {
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    due_on: Option<String>,
}

/// A mutation's answer, its payload under the alias `done`.
#[derive(Deserialize)]
struct Done<T> {
    data: DoneData<T>,
}

#[derive(Deserialize)]
struct DoneData<T> {
    done: Option<T>,
}

#[derive(Deserialize)]
struct Num {
    number: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WaitDone {
    issue: Num,
    blocking_issue: Num,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartDone {
    issue: Num,
    sub_issue: PartNode,
}

#[derive(Deserialize)]
struct PartNode {
    number: u64,
    parent: Option<Num>,
}

fn refused(r: Refusal) -> Outcome {
    Outcome::Refused(r)
}

/// GitHub's name of a ticket's type, as the reads take it back
/// (`Kind::named`). `Refused(Invalid)` for a kind this copy does not know.
pub(crate) fn kind_name(kind: &Kind) -> Got<&str> {
    match kind {
        Kind::Feature => Ok("Feature"),
        Kind::Bug => Ok("Bug"),
        Kind::Task => Ok("Task"),
        Kind::Epic => Ok("Epic"),
        Kind::Other(name) => Ok(name.as_str()),
        _ => Err(invalid()),
    }
}

/// The milestone's number a target's id is, as the reads make it. Any
/// other id names no target of this project: `NotFound`.
pub(crate) fn target_number(id: &TargetId) -> Got<u64> {
    let text = id.as_str();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Outcome::NotFound);
    }
    text.parse::<u64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(Outcome::NotFound)
}

/// A time as GitHub writes one, `YYYY-MM-DDTHH:MM:SSZ`: the inverse of
/// `app::epoch_of`, by Howard Hinnant's algorithm for the civil date.
pub(crate) fn github_time(at: At) -> Got<String> {
    let secs = at.secs();
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    if !(1..=9999).contains(&y) {
        return Err(invalid());
    }
    Ok(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    ))
}

/// A milestone's due date as it is sent: noon UTC of the day asked.
/// GitHub keeps a due date as a day, read in a time zone of its own, and
/// noon keeps that day the same in every zone of a day's width.
fn due_text(at: At) -> Got<String> {
    let day = at.secs().div_euclid(86_400);
    github_time(At::new(day * 86_400 + 43_200))
}

/// The day since the epoch of a GitHub time; None for one that does not
/// read.
fn day_of(text: &str) -> Option<i64> {
    crate::app::epoch_of(text)
        .and_then(|s| i64::try_from(s).ok())
        .map(|s| s.div_euclid(86_400))
}

/// Whether a milestone's due date GitHub answers is the one asked. GitHub
/// answers the day it keeps at a time of its own, which may fall on the
/// day before or after in UTC, so a day within one of the one asked
/// holds; none asked is none answered.
fn same_day(answered: Option<&str>, asked: Option<&str>) -> bool {
    match (answered, asked) {
        (None, None) => true,
        (Some(a), Some(b)) => match (day_of(a), day_of(b)) {
            (Some(a), Some(b)) => (a - b).abs() <= 1,
            _ => false,
        },
        _ => false,
    }
}

/// Whether a text GitHub answers is the one sent, but for the white space
/// around it, which GitHub may tidy.
pub(crate) fn same_text(answered: &str, sent: &str) -> bool {
    answered.trim() == sent.trim()
}

/// A mutation's payload; a payload GitHub left null with no error is a
/// write it did not apply.
fn done_of<T: DeserializeOwned>(answer: &Answer) -> Got<T> {
    let done: Done<T> = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
    done.data.done.ok_or(NOT_APPLIED)
}

impl Items {
    /// The number of an issue another names, when it is this project's.
    fn here(&self, l: &Linked) -> Option<u64> {
        self.mine(&l.repository).then_some(l.number)
    }

    /// The numbers of this project's issues on one page of links: more
    /// than a page holds is `Unread(Cut)`.
    fn here_all(&self, page: Page<Linked>) -> Got<Vec<u64>> {
        Ok(page
            .one_page()?
            .iter()
            .filter_map(|l| self.here(l))
            .collect())
    }

    /// `fields` of issues `a` and `b` of this project, in one question,
    /// each with its own outcome. Every failure is one with nothing sent.
    fn two<T: DeserializeOwned>(&mut self, a: u64, b: u64, fields: &str) -> Got<(Got<T>, Got<T>)> {
        let vars = several_vars(&self.h.shared.owner, &self.h.shared.name, &[a, b]);
        let mut map = self
            .query_each(&of_items(2, fields), &vars, &[alias(0), alias(1)])
            .map_err(unsent)?;
        let mut take = |i: usize, n: u64| -> Got<Got<T>> {
            let node = map.remove(&alias(i)).ok_or(MALFORMED)?;
            Ok(node.and_then(|t| self.issue(Some(t), n)).map_err(unsent))
        };
        Ok((take(0, a)?, take(1, b)?))
    }

    /// One mutation, its body typed, through `send_write`; its payload.
    fn mutate<V: Serialize, T: DeserializeOwned>(&mut self, query: &str, variables: V) -> Got<T> {
        let body = Mutation { query, variables };
        let answer = self.judged_write(Method::POST, GRAPHQL.to_owned(), Some(&body))?;
        done_of(&answer)
    }

    /// The ticket's type set by its name, or taken off: the issue's type
    /// read first, the same type done with nothing sent, then one `PATCH`
    /// whose answer must name the type asked.
    pub(crate) fn kind_set(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        let name = kind.map(kind_name).transpose()?;
        let n = number(key)?;
        let node: KindNode = self.before(n, KIND_FIELDS)?;
        if node.issue_type.as_ref().map(|t| t.name.as_str()) == name {
            return Ok(());
        }
        let path = self.issue_path(n);
        let answer = self.judged_write(Method::PATCH, path, Some(&KindBody { kind: name }))?;
        let set: KindSet = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        if set.number != n {
            return Err(INCONSISTENT);
        }
        let held = match (set.kind.as_ref(), name) {
            (None, None) => true,
            (Some(t), Some(n)) => t.name.trim().eq_ignore_ascii_case(n.trim()),
            _ => false,
        };
        if held { Ok(()) } else { Err(NOT_APPLIED) }
    }

    /// `key` waits on `on`. A change is `Refused(Unsupported)`: GitHub's
    /// issues wait on issues alone. Both issues read in one question; a
    /// wait already there is done; a loop is `Refused(Cycle)`; then one
    /// mutation.
    pub(crate) fn waits_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        let n = number(key)?;
        let b = match on {
            Item::Ticket(k) => number(k)?,
            Item::Change(_) => return Err(refused(Refusal::Unsupported)),
        };
        if n == b {
            return Err(refused(Refusal::Cycle));
        }
        let (mine, theirs) = self.two::<Waits>(n, b, WAITS_FIELDS)?;
        let (mine, theirs) = (mine?, theirs?);
        if self.here_all(mine.blocked_by)?.contains(&b) {
            return Ok(());
        }
        let first = self.here_all(theirs.blocked_by)?;
        self.no_loop_of_waits(n, first)?;
        let vars = WaitVars {
            issue: &mine.id,
            blocking: &theirs.id,
        };
        let done: WaitDone = self.mutate(WAIT_ON, vars)?;
        if done.issue.number != n || done.blocking_issue.number != b {
            return Err(INCONSISTENT);
        }
        Ok(())
    }

    /// Whether `key` is among the issues `frontier` waits on, at any
    /// remove: `Refused(Cycle)` if so. Each step reads the next issues'
    /// waits in one question; an issue gone is a dead end.
    fn no_loop_of_waits(&mut self, key: u64, mut frontier: Vec<u64>) -> Did {
        let mut seen: Vec<u64> = Vec::new();
        loop {
            frontier.sort_unstable();
            frontier.dedup();
            frontier.retain(|n| !seen.contains(n));
            if frontier.contains(&key) {
                return Err(refused(Refusal::Cycle));
            }
            if frontier.is_empty() {
                return Ok(());
            }
            seen.extend(&frontier);
            if seen.len() > PAGE {
                return Err(CUT);
            }
            let vars = several_vars(&self.h.shared.owner, &self.h.shared.name, &frontier);
            let aliases: Vec<String> = (0..frontier.len()).map(alias).collect();
            let mut map = self
                .query_each(&of_items(frontier.len(), BLOCKERS_FIELDS), &vars, &aliases)
                .map_err(unsent)?;
            let mut next = Vec::new();
            for (i, n) in frontier.iter().enumerate() {
                let node = map.remove(&alias(i)).ok_or(MALFORMED)?;
                match node.and_then(|t| self.issue::<Blockers>(Some(t), *n)) {
                    Ok(b) => next.extend(self.here_all(b.blocked_by)?),
                    Err(Outcome::NotFound) => {}
                    Err(o) => return Err(unsent(o)),
                }
            }
            frontier = next;
        }
    }

    /// `key` no longer waits on `on`. A wait not there is done with
    /// nothing sent: a change, on which GitHub lets no issue wait, after
    /// the issue is read; then one mutation.
    pub(crate) fn stops_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        let n = number(key)?;
        let b = match on {
            Item::Ticket(k) => number(k)?,
            Item::Change(_) => return self.there(n),
        };
        if n == b {
            return self.there(n);
        }
        let (mine, theirs) = self.two::<Waits>(n, b, WAITS_FIELDS)?;
        let mine = mine?;
        if !self.here_all(mine.blocked_by)?.contains(&b) {
            return Ok(());
        }
        let theirs = theirs?;
        let vars = WaitVars {
            issue: &mine.id,
            blocking: &theirs.id,
        };
        let done: WaitDone = self.mutate(STOP_WAITING, vars)?;
        if done.issue.number != n || done.blocking_issue.number != b {
            return Err(INCONSISTENT);
        }
        Ok(())
    }

    /// `child` made a part of `parent`. Both read in one question; a child
    /// of `parent` already is done; a child of another parent is
    /// `Refused(Invalid)`, since GitHub gives an issue one parent and this
    /// write moves none (tehas#3202's law); `parent` among `child`'s parts at any remove is
    /// `Refused(Cycle)`; then one mutation, whose answer must name
    /// `parent` as the child's parent.
    pub(crate) fn part_added(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        let p = number(parent)?;
        let c = number(child)?;
        if p == c {
            return Err(refused(Refusal::Cycle));
        }
        let (pn, cn) = self.two::<Parted>(p, c, PART_FIELDS)?;
        let (pn, cn) = (pn?, cn?);
        match cn.parent.as_ref() {
            Some(l) if self.here(l) == Some(p) => return Ok(()),
            Some(_) => return Err(refused(Refusal::Invalid)),
            None => {}
        }
        self.no_loop_of_parts(c, pn.parent)?;
        let vars = PartVars {
            issue: &pn.id,
            part: &cn.id,
        };
        let done: PartDone = self.mutate(ADD_PART, vars)?;
        if done.issue.number != p || done.sub_issue.number != c {
            return Err(INCONSISTENT);
        }
        match done.sub_issue.parent {
            Some(Num { number }) if number == p => Ok(()),
            _ => Err(NOT_APPLIED),
        }
    }

    /// Whether `child` is among the parents above `first`: `Refused(Cycle)`
    /// if so. One read per parent up.
    fn no_loop_of_parts(&mut self, child: u64, first: Option<Linked>) -> Did {
        let mut next = first;
        let mut hops = 0;
        while let Some(l) = next {
            let Some(up) = self.here(&l) else {
                return Ok(());
            };
            if up == child {
                return Err(refused(Refusal::Cycle));
            }
            hops += 1;
            if hops > PARENTS_MAX {
                return Err(CUT);
            }
            let node: ParentOf = self.before(up, PARENT_FIELDS)?;
            next = node.parent;
        }
        Ok(())
    }

    /// `child` taken out of `parent`'s parts. Both read in one question; a
    /// child not of `parent`, or not there, is done with nothing sent, as
    /// tehas-ports' fake has it; then one mutation, whose answer must name
    /// the child with `parent` no longer its parent.
    pub(crate) fn part_removed(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        let p = number(parent)?;
        let c = number(child)?;
        if p == c {
            return self.there(p);
        }
        let (pn, cn) = self.two::<Parted>(p, c, PART_FIELDS)?;
        let pn = pn?;
        let cn = match cn {
            Ok(cn) => cn,
            Err(Outcome::NotFound) => return Ok(()),
            Err(o) => return Err(o),
        };
        if cn.parent.as_ref().and_then(|l| self.here(l)) != Some(p) {
            return Ok(());
        }
        let vars = PartVars {
            issue: &pn.id,
            part: &cn.id,
        };
        let done: PartDone = self.mutate(REMOVE_PART, vars)?;
        if done.issue.number != p || done.sub_issue.number != c {
            return Err(INCONSISTENT);
        }
        match done.sub_issue.parent {
            Some(Num { number }) if number == p => Err(NOT_APPLIED),
            _ => Ok(()),
        }
    }

    /// The milestone of issue `n`, as the read before a target's set asks
    /// it: its number, None for none. A failure is its outcome with nothing
    /// sent.
    fn milestone_number(&mut self, n: u64) -> Got<Option<u64>> {
        let node: TargetNode = self.before(n, TARGET_FIELDS)?;
        Ok(node.milestone.map(|m| m.number))
    }

    /// The ticket's target set to the milestone `target` names, or taken
    /// off with None: the issue's milestone read first, the same done with
    /// nothing sent, then one `PATCH` whose answer must name the milestone
    /// asked. An id that is no milestone's number is `NotFound` with no
    /// request. A set that may have landed (`Unavailable { sent: Maybe }`)
    /// is settled by reading the issue's milestone again: done when it is
    /// the one asked, else that outcome, never sent again.
    pub(crate) fn target_set(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        let asked = target.map(target_number).transpose()?;
        let n = number(key)?;
        if self.milestone_number(n)? == asked {
            return Ok(());
        }
        let path = self.issue_path(n);
        let body = MilestoneBody { milestone: asked };
        match self.judged_write(Method::PATCH, path, Some(&body)) {
            Ok(answer) => {
                let set: TargetSet = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
                if set.number != n {
                    return Err(INCONSISTENT);
                }
                if set.milestone.map(|m| m.number) == asked {
                    Ok(())
                } else {
                    Err(NOT_APPLIED)
                }
            }
            Err(
                o @ Outcome::Unavailable {
                    sent: Sent::Maybe, ..
                },
            ) => match self.milestone_number(n) {
                Ok(now) if now == asked => Ok(()),
                _ => Err(o),
            },
            Err(o) => Err(o),
        }
    }

    /// The REST path of this project's milestones.
    fn milestones_path(&self) -> String {
        format!(
            "/repos/{}/{}/milestones",
            self.h.shared.owner, self.h.shared.name
        )
    }

    /// A milestone made, open, with its title and due date: one `POST`.
    /// Its number is the target's id. Once GitHub answers a number, the
    /// milestone stands and its id is the answer, whatever else the answer
    /// holds: a caller told otherwise might make it again. What the
    /// answer does not show as asked is told as a report (`Forbidden`)
    /// for the operator. A 2xx with no number that reads is
    /// `Unread(Malformed)`. An empty title is `Refused(Invalid)` with no
    /// request.
    pub(crate) fn target_made(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        if title.trim().is_empty() {
            return Err(invalid());
        }
        let due_on = due.map(due_text).transpose()?;
        let body = TargetBody {
            title: Some(title),
            state: None,
            due_on: due_on.clone().map(Some),
        };
        let path = self.milestones_path();
        let answer = self.judged_write(Method::POST, path, Some(&body))?;
        let key: Num = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let held = serde_json::from_slice::<Milestone>(&answer.body).is_ok_and(|made| {
            same_text(&made.title, title)
                && made.state == "open"
                && same_day(made.due_on.as_deref(), due_on.as_deref())
        });
        if !held {
            self.h.report(&NOT_APPLIED);
        }
        Ok(TargetId::new(key.number.to_string()))
    }

    /// A milestone changed as `edit` says: one `PATCH` of that alone,
    /// whose answer must show it. No read first: the change is the same
    /// whatever the milestone was.
    pub(crate) fn target_changed(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        let n = target_number(id)?;
        let mut body = TargetBody {
            title: None,
            state: None,
            due_on: None,
        };
        match edit {
            TargetEdit::Retitle(title) if title.trim().is_empty() => return Err(invalid()),
            TargetEdit::Retitle(title) => body.title = Some(title),
            TargetEdit::Due(due) => body.due_on = Some(due.map(due_text).transpose()?),
            TargetEdit::Close => body.state = Some("closed"),
            TargetEdit::Reopen => body.state = Some("open"),
        }
        let path = format!("{}/{n}", self.milestones_path());
        let answer = self.judged_write(Method::PATCH, path, Some(&body))?;
        let now: Milestone = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        if now.number != n {
            return Err(INCONSISTENT);
        }
        let held = body.title.is_none_or(|t| same_text(&now.title, t))
            && body.state.is_none_or(|s| now.state == s)
            && body
                .due_on
                .as_ref()
                .is_none_or(|d| same_day(now.due_on.as_deref(), d.as_deref()));
        if held { Ok(()) } else { Err(NOT_APPLIED) }
    }
}
