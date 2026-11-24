//! `CodeHost::activity` on GitHub (I4 slice 16): a pull request's
//! timeline, the newest `n` of it in one GraphQL question, for the
//! millwright's stale read, which asks `Window::Last(50)` of each of a
//! factory's open pull requests through `Board::open_changes`.
//!
//! What it holds to:
//! - the timeline's kinds a person or a tool touches a pull request with,
//!   as 1.x's stale read asked them: a commit, a review, a comment, a mark
//!   on or off, a merge, a close, a reopen, a forced push, a draft turned
//!   ready or back, an assignment and a cross reference. The last four
//!   have no word in the ports and are `ChangeHappened::Unknown`, with
//!   who and when kept, so a touch is never lost for its kind;
//! - a commit is `Pushed` at its commit time, which is also `committed`:
//!   GitHub's timeline names no push time for it;
//! - every event has a time, or the answer is `Unread(Malformed)`;
//! - `Window::Last(n)` up to a page of a hundred, `more` when the
//!   timeline holds more than it gave. A wider window, or `Whole`, is
//!   `Refused(Unsupported)` before any request, the stricter reading, until
//!   a caller needs it;
//! - every account by `account_of`, with the site's bot id (the Ours rule).

use serde::{Deserialize, Serialize};
use tehas_ports::{ChangeEvent, ChangeHappened, ChangeNo, Outcome, Refusal, Took, Unread, Window};

use super::super::identity::account_of;
use super::super::issue_reads::ACCOUNT;
use super::super::site::Handle;
use super::super::words;
use super::changes::{at, malformed};

/// The most events one question gives.
const PAGE: u32 = 100;

/// The timeline's kinds the question asks, GitHub's item types.
const KINDS: &str = "PULL_REQUEST_COMMIT, PULL_REQUEST_REVIEW, ISSUE_COMMENT, LABELED_EVENT, \
     UNLABELED_EVENT, MERGED_EVENT, CLOSED_EVENT, REOPENED_EVENT, HEAD_REF_FORCE_PUSHED_EVENT, \
     READY_FOR_REVIEW_EVENT, CONVERT_TO_DRAFT_EVENT, ASSIGNED_EVENT, CROSS_REFERENCED_EVENT";

/// The question of a pull request's newest `$last` events.
pub(crate) fn activity_query() -> String {
    let actor = format!("createdAt actor {{ {ACCOUNT} }}");
    format!(
        "query($owner: String!, $name: String!, $number: Int!, $last: Int!) {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ number timelineItems(last: $last, itemTypes: [{KINDS}]) {{ totalCount nodes {{ __typename \
         ... on PullRequestCommit {{ commit {{ committedDate author {{ user {{ __typename login databaseId }} }} }} }} \
         ... on PullRequestReview {{ createdAt author {{ {ACCOUNT} }} }} \
         ... on IssueComment {{ createdAt author {{ {ACCOUNT} }} }} \
         ... on LabeledEvent {{ {actor} label {{ name }} }} \
         ... on UnlabeledEvent {{ {actor} label {{ name }} }} \
         ... on MergedEvent {{ {actor} }} \
         ... on ClosedEvent {{ {actor} }} \
         ... on ReopenedEvent {{ {actor} }} \
         ... on HeadRefForcePushedEvent {{ {actor} }} \
         ... on ReadyForReviewEvent {{ {actor} }} \
         ... on ConvertToDraftEvent {{ {actor} }} \
         ... on AssignedEvent {{ {actor} }} \
         ... on CrossReferencedEvent {{ {actor} }} }} }} }} }} }}"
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
    created_at: Option<String>,
    actor: Option<Who>,
    author: Option<Who>,
    commit: Option<Commit>,
    label: Option<Label>,
}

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
        let mut items = Vec::with_capacity(pull.timeline.nodes.len());
        for e in &pull.timeline.nodes {
            let event = match e.kind.as_str() {
                "PullRequestCommit" => {
                    let c = e.commit.as_ref().ok_or_else(malformed)?;
                    let when = at(c.committed_date.as_deref().ok_or_else(malformed)?)?;
                    let mut event = ChangeEvent::new(ChangeHappened::Pushed, when);
                    event.by = account(c.author.as_ref().and_then(|a| a.user.as_ref()));
                    event.committed = Some(when);
                    event
                }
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
                    let when = at(e.created_at.as_deref().ok_or_else(malformed)?)?;
                    let mut event = ChangeEvent::new(what, when);
                    event.by = account(e.actor.as_ref().or(e.author.as_ref()));
                    event
                }
            };
            items.push(event);
        }
        let mut took = Took::default();
        took.items = items;
        took.more = pull.timeline.total > held;
        Ok(took)
    }
}
