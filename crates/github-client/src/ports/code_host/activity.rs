//! `CodeHost::activity` on GitHub (I4 slice 16, and its follow-up on
//! tehas-84's ruling, the same as tehas's own adapter's): a pull request's
//! timeline, the newest `n` of it in one GraphQL question, for the
//! millwright's stale read, which asks `Window::Last(50)` of each of a
//! factory's open pull requests through `Board::open_changes`.
//!
//! The adapter's reading of the ports' contract (Decided 124 and 126):
//! - every kind of item the timeline holds is given (no `itemTypes`
//!   filter): a commit, a review, a comment, a mark on or off, a merge, a
//!   close, a reopen and a forced push in the ports' words, and every
//!   other kind `ChangeHappened::Unknown`, with who and when as far as
//!   GitHub names them, so a touch is never lost for its kind;
//! - two items alone are left out, each by a decision that names it: a
//!   review still pending, which no one else sees yet, and a mark event
//!   whose label is gone, which names no mark;
//! - a commit is `Pushed` at its commit time, which is also `committed`:
//!   GitHub's timeline names no push time for it;
//! - an item GitHub gives no time for (a review thread, a commit's comment
//!   thread, a revision marker, a kind this question asks nothing of) takes
//!   the time of the next dated item in the list, else of the previous
//!   one: never a time later than a real event after it. The list's own
//!   order orders the events, never their times (Decided 126). A read in
//!   which no item has a time is `Unread(Malformed)`;
//! - `Window::Last(n)` up to a page of a hundred, `more` when the timeline
//!   holds more than it gave, the items left out among them. A wider
//!   window, or `Whole`, is `Refused(Unsupported)` before any request, the
//!   stricter reading, until a caller needs it;
//! - every account by `account_of`, with the site's bot id (the Ours rule).

use serde::{Deserialize, Serialize};
use tehas_ports::{
    Account, At, ChangeEvent, ChangeHappened, ChangeNo, Outcome, Refusal, Took, Unread, Window,
};

use super::super::identity::account_of;
use super::super::issue_reads::ACCOUNT;
use super::super::site::Handle;
use super::super::words;
use super::changes::{at, malformed};

/// The most events one question gives.
const PAGE: u32 = 100;

/// The timeline's kinds this question asks who and when of, beside the
/// commit, the review, the comment and the two mark events, which it asks
/// more of: each has a time and an actor. Any other kind comes back with
/// its name alone, and is given as `Unknown` with no account.
const ACTORED: [&str; 34] = [
    "AssignedEvent",
    "UnassignedEvent",
    "ClosedEvent",
    "ReopenedEvent",
    "MergedEvent",
    "MilestonedEvent",
    "DemilestonedEvent",
    "RenamedTitleEvent",
    "ReviewRequestedEvent",
    "ReviewRequestRemovedEvent",
    "ReviewDismissedEvent",
    "HeadRefForcePushedEvent",
    "HeadRefDeletedEvent",
    "HeadRefRestoredEvent",
    "BaseRefForcePushedEvent",
    "BaseRefChangedEvent",
    "ReadyForReviewEvent",
    "ConvertToDraftEvent",
    "CrossReferencedEvent",
    "ReferencedEvent",
    "MentionedEvent",
    "SubscribedEvent",
    "UnsubscribedEvent",
    "LockedEvent",
    "UnlockedEvent",
    "DeployedEvent",
    "AutoMergeEnabledEvent",
    "AutoMergeDisabledEvent",
    "PinnedEvent",
    "UnpinnedEvent",
    "MarkedAsDuplicateEvent",
    "UnmarkedAsDuplicateEvent",
    "AddedToProjectEvent",
    "RemovedFromProjectEvent",
];

/// The question of a pull request's newest `$last` items, of every kind.
pub(crate) fn activity_query() -> String {
    let actor = format!("createdAt actor {{ {ACCOUNT} }}");
    let actored: String = ACTORED
        .iter()
        .map(|kind| format!(" ... on {kind} {{ {actor} }}"))
        .collect();
    format!(
        "query($owner: String!, $name: String!, $number: Int!, $last: Int!) {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ number timelineItems(last: $last) {{ totalCount nodes {{ __typename \
         ... on PullRequestCommit {{ commit {{ committedDate author {{ user {{ __typename login databaseId }} }} }} }} \
         ... on PullRequestReview {{ state createdAt author {{ {ACCOUNT} }} }} \
         ... on IssueComment {{ createdAt author {{ {ACCOUNT} }} }} \
         ... on LabeledEvent {{ {actor} label {{ name }} }} \
         ... on UnlabeledEvent {{ {actor} label {{ name }} }}{actored} }} }} }} }} }}"
    )
}

/// The variables of `activity`'s question.
#[derive(Serialize)]
pub(crate) struct ActivityVars<'a> {
    owner: &'a str,
    name: &'a str,
    number: u64,
    last: u32,
}

/// The variables of the question of pull request `no`'s newest `last`.
pub(crate) fn activity_vars<'a>(
    owner: &'a str,
    name: &'a str,
    no: ChangeNo,
    last: u32,
) -> ActivityVars<'a> {
    ActivityVars {
        owner,
        name,
        number: no.get(),
        last,
    }
}

#[derive(Deserialize)]
struct Data {
    repository: Option<Repo>,
}

#[derive(Deserialize)]
struct Repo {
    #[serde(rename = "pullRequest")]
    pull: Option<Timelined>,
}

#[derive(Deserialize)]
struct Timelined {
    number: u64,
    #[serde(rename = "timelineItems")]
    timeline: Timeline,
}

#[derive(Deserialize)]
struct Timeline {
    #[serde(rename = "totalCount")]
    total: u64,
    nodes: Vec<Event>,
}

#[derive(Deserialize)]
struct Who {
    #[serde(rename = "__typename")]
    kind: String,
    login: String,
    #[serde(rename = "databaseId", default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Author {
    user: Option<Who>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    committed_date: Option<String>,
    author: Option<Author>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    #[serde(rename = "__typename")]
    kind: String,
    state: Option<String>,
    created_at: Option<String>,
    actor: Option<Who>,
    author: Option<Who>,
    commit: Option<Commit>,
    label: Option<Label>,
}

/// One item as read: what happened, by whom, its own time where GitHub
/// gives one, and a commit's time.
type Item = (ChangeHappened, Option<Account>, Option<At>, Option<At>);

/// How many events a window asks in one question, or `Unsupported`.
fn last_of(window: Window) -> Result<u32, Outcome> {
    match window {
        Window::Last(n) if n.get() <= PAGE => Ok(n.get()),
        _ => Err(Outcome::Refused(Refusal::Unsupported)),
    }
}

impl Handle {
    /// Pull request `no`'s newest events in `window`, oldest first.
    pub(crate) fn activity_of(
        &mut self,
        no: ChangeNo,
        window: Window,
    ) -> Result<Took<ChangeEvent>, Outcome> {
        let last = last_of(window)?;
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let bot = self.shared.bot();
        let data: Data =
            self.graphql_read(&activity_query(), &activity_vars(&owner, &name, no, last))?;
        // GitHub names a number it holds no pull request of in an error,
        // which `graphql_read` reads as `NotFound`; a null with none is no
        // answer.
        let pull = data
            .repository
            .ok_or_else(malformed)?
            .pull
            .ok_or_else(malformed)?;
        if pull.number != no.get() {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        let held = pull.timeline.nodes.len() as u64;
        if held > u64::from(last) || held > pull.timeline.total {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        let account = |w: Option<&Who>| w.map(|w| account_of(&w.login, Some(&w.kind), w.id, bot));
        // Each item in the list's order, its time where GitHub gives one.
        let mut read: Vec<Item> = Vec::with_capacity(pull.timeline.nodes.len());
        for e in &pull.timeline.nodes {
            match e.kind.as_str() {
                "PullRequestCommit" => {
                    let c = e.commit.as_ref().ok_or_else(malformed)?;
                    let when = c.committed_date.as_deref().map(at).transpose()?;
                    let by = account(c.author.as_ref().and_then(|a| a.user.as_ref()));
                    read.push((ChangeHappened::Pushed, by, when, when));
                }
                // A review still pending is the reviewer's own until it is
                // sent: left out, by name (the ports' decision on reviews).
                "PullRequestReview" if e.state.as_deref() == Some("PENDING") => {}
                // A mark event whose label is gone names no mark: left out.
                "LabeledEvent" | "UnlabeledEvent" if e.label.is_none() => {}
                kind => {
                    let what = match kind {
                        "PullRequestReview" => ChangeHappened::Reviewed,
                        "IssueComment" => ChangeHappened::Commented,
                        "LabeledEvent" | "UnlabeledEvent" => {
                            match e.label.as_ref().and_then(|l| words::mark_of(&l.name)) {
                                Some(m) if kind == "LabeledEvent" => ChangeHappened::Marked(m),
                                Some(m) => ChangeHappened::Unmarked(m),
                                None => ChangeHappened::Unknown,
                            }
                        }
                        "MergedEvent" => ChangeHappened::Merged,
                        "ClosedEvent" => ChangeHappened::Closed,
                        "ReopenedEvent" => ChangeHappened::Reopened,
                        "HeadRefForcePushedEvent" => ChangeHappened::Pushed,
                        _ => ChangeHappened::Unknown,
                    };
                    let when = e.created_at.as_deref().map(at).transpose()?;
                    read.push((
                        what,
                        account(e.actor.as_ref().or(e.author.as_ref())),
                        when,
                        None,
                    ));
                }
            }
        }
        let times = dated(&read.iter().map(|r| r.2).collect::<Vec<_>>())?;
        let mut items = Vec::with_capacity(read.len());
        for ((what, by, _, committed), when) in read.into_iter().zip(times) {
            let mut event = ChangeEvent::new(what, when);
            event.by = by;
            event.committed = committed;
            items.push(event);
        }
        let mut took = Took::default();
        took.items = items;
        took.more = pull.timeline.total > held;
        Ok(took)
    }
}

/// Each item's time: its own, or for one GitHub gives none the next dated
/// item's, else the previous dated item's, so an undated item is never
/// later than a real event after it. With items and not one of them dated
/// the read is `Unread(Malformed)`; no items is no times.
pub(crate) fn dated(times: &[Option<At>]) -> Result<Vec<At>, Outcome> {
    if times.is_empty() {
        return Ok(Vec::new());
    }
    let mut next: Vec<Option<At>> = vec![None; times.len()];
    let mut seen = None;
    for (i, t) in times.iter().enumerate().rev() {
        seen = t.or(seen);
        next[i] = seen;
    }
    let mut before = None;
    let mut out = Vec::with_capacity(times.len());
    for (i, t) in times.iter().enumerate() {
        let when = t.or(next[i]).or(before).ok_or_else(malformed)?;
        if t.is_some() {
            before = *t;
        }
        out.push(when);
    }
    Ok(out)
}
