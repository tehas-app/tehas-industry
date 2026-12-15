//! The tickets port's reads on GitHub, `Tickets`: the project's issues.
//! Each read is one GraphQL question, and more only to page past the first
//! hundred. Writes come later in I4.
//!
//! A ticket and its history come from one mapping: `event` reads every
//! event of a timeline, for `ticket`, `history` and a ticket's close, and
//! `digest` reads every issue's fields, for `ticket`, `list`, `several` and
//! `several_with_closers`. A history is read whole and cut to the window
//! afterwards, by kind, so a window per kind fits without a new question.
//!
//! A ticket's parts and blockers are whole at every depth: GitHub keeps at
//! most a hundred of each, which one page holds; a page that says there is
//! more is `Unread(Cut)`, never a short list.

use std::num::{NonZeroU32, NonZeroU64};

use serde::Deserialize;
use tehas_ports::{
    ALL_MAX, Account, AccountId, AccountKind, At, Blocker, BlockerState, BlueprintNo, Bound,
    ChangeNo, ChangeStates, ChangeToken, CloseReason, ClosedTicket, Closer, Comment, CommentId,
    CommitId, Cursor, Depth, Edit, Filed, Filter, Got, Happened, HappenedKind, Item, Kind, Mark,
    MarkHeld, MarkId, Marker, MarkerKey, MarkerKind, Outcome, Part, Refusal, Target, TargetId,
    TargetName, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketState, Tickets,
    Took, WebLink, Whole, Window, WithCloser, Within,
};

use super::board::{CLOSERS_IN_LIST, Which, closers_fields, stamp};
use super::issue_reads::{
    self, ACCOUNT, ByNumber, CUT, INCONSISTENT, Items, MALFORMED, NAMED, Named, Page, Typed, Var,
    Who, account, alias, at, of_item, of_items, project_vars, revision, several_vars,
};
use super::marker_text;
use super::words;
use crate::encoded;

/// The most items one question of several asks.
const SEVERAL_MAX: usize = 50;

/// The most issues carrying a mark `find_marked` reads, each whole: past
/// it the read is `Unread(Cut)`, so a look for a marker has a bounded cost.
pub(crate) const FIND_MARKED_MAX: u32 = 200;

/// The most pages a list or a history reads before it says it cannot be
/// read whole.
const PAGES_MAX: usize = 100;

/// The fields of an issue every digest is read from.
pub(crate) fn digest_fields() -> String {
    format!(
        "title body state stateReason url createdAt updatedAt closedAt author {{ {ACCOUNT} }} issueType {{ name }} milestone {{ number title state dueOn }} parent {{ number repository {{ nameWithOwner }} }} labels(first: 100) {{ totalCount nodes {{ id name }} }}"
    )
}

/// An assignee of an issue. GitHub lists only users there and refuses the
/// whole question for `ACCOUNT`'s fragment on a bot (#2879).
const USER: &str = "__typename login databaseId";

/// The assignee of an event: every kind of account GitHub assigns.
const ASSIGNEE: &str = "assignee { __typename ... on User { login databaseId } ... on Bot { login databaseId } ... on Mannequin { login } ... on Organization { login } }";

/// What closed an issue, as a close event names it.
const CLOSER: &str = "stateReason closer { __typename ... on PullRequest { number merged url repository { nameWithOwner } } ... on Commit { oid } }";

/// Each kind of event a history reads: the ports' kind, GitHub's item type,
/// its node, and the fields asked of it beside its time and actor.
const EVENTS: [(HappenedKind, &str, &str, &str); 14] = [
    (
        HappenedKind::Marked,
        "LABELED_EVENT",
        "LabeledEvent",
        "label { id name }",
    ),
    (
        HappenedKind::Unmarked,
        "UNLABELED_EVENT",
        "UnlabeledEvent",
        "label { id name }",
    ),
    (
        HappenedKind::Assigned,
        "ASSIGNED_EVENT",
        "AssignedEvent",
        ASSIGNEE,
    ),
    (
        HappenedKind::Unassigned,
        "UNASSIGNED_EVENT",
        "UnassignedEvent",
        ASSIGNEE,
    ),
    (
        HappenedKind::Targeted,
        "MILESTONED_EVENT",
        "MilestonedEvent",
        "milestoneTitle",
    ),
    (
        HappenedKind::Targeted,
        "DEMILESTONED_EVENT",
        "DemilestonedEvent",
        "milestoneTitle",
    ),
    (
        HappenedKind::Retitled,
        "RENAMED_TITLE_EVENT",
        "RenamedTitleEvent",
        "previousTitle currentTitle",
    ),
    (HappenedKind::Closed, "CLOSED_EVENT", "ClosedEvent", CLOSER),
    (
        HappenedKind::Reopened,
        "REOPENED_EVENT",
        "ReopenedEvent",
        "",
    ),
    (
        HappenedKind::Kind,
        "ISSUE_TYPE_ADDED_EVENT",
        "IssueTypeAddedEvent",
        "issueType { name }",
    ),
    (
        HappenedKind::Kind,
        "ISSUE_TYPE_CHANGED_EVENT",
        "IssueTypeChangedEvent",
        "issueType { name }",
    ),
    (
        HappenedKind::Kind,
        "ISSUE_TYPE_REMOVED_EVENT",
        "IssueTypeRemovedEvent",
        "",
    ),
    (
        HappenedKind::BlockerAdded,
        "BLOCKED_BY_ADDED_EVENT",
        "BlockedByAddedEvent",
        "blockingIssue { number state repository { nameWithOwner } }",
    ),
    (
        HappenedKind::BlockerRemoved,
        "BLOCKED_BY_REMOVED_EVENT",
        "BlockedByRemovedEvent",
        "blockingIssue { number state repository { nameWithOwner } }",
    ),
];

/// The nodes of the events in `rows`, each with its time and actor.
fn event_nodes(rows: &[&(HappenedKind, &str, &str, &str)]) -> String {
    rows.iter()
        .map(|(_, _, node, fields)| {
            format!("... on {node} {{ createdAt actor {{ {ACCOUNT} }} {fields} }}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The rows a history of the kinds `only` asks; every row for None, and
/// for `Unknown`, which any event may read as.
fn rows_of(
    only: Option<&[HappenedKind]>,
) -> Vec<&'static (HappenedKind, &'static str, &'static str, &'static str)> {
    EVENTS
        .iter()
        .filter(|(k, ..)| {
            only.is_none_or(|ks| ks.contains(k) || ks.contains(&HappenedKind::Unknown))
        })
        .collect()
}

/// A page of a history: the issue's milestone, which a milestone's event
/// is told by, and its events of the kinds `only` asks, the oldest page
/// first for a whole read and the newest first for the last n. None when
/// GitHub keeps no event of those kinds.
pub(crate) fn history_fields(only: Option<&[HappenedKind]>, window: Window) -> Option<String> {
    let rows = rows_of(only);
    if rows.is_empty() {
        return None;
    }
    let types: Vec<&str> = rows.iter().map(|r| r.1).collect();
    let page = match window {
        Window::Whole(_) => "first: 100, after: $cursor",
        Window::Last(_) => "last: 100, before: $cursor",
    };
    Some(format!(
        "milestone {{ number title }} events: timelineItems(itemTypes: [{}], {page}) {{ pageInfo {{ hasNextPage endCursor hasPreviousPage startCursor }} nodes {{ __typename {} }} }}",
        types.join(", "),
        event_nodes(&rows)
    ))
}

/// What a ticket holds beside its digest and its history: its assignees,
/// newest close, what it waits on, its parts and the changes that name it.
pub(crate) fn beside_fields() -> String {
    let closed = event_nodes(&[&EVENTS[7]]);
    format!(
        "assignees(first: 100) {{ totalCount nodes {{ {USER} }} }} closes: timelineItems(itemTypes: [CLOSED_EVENT], last: 1) {{ nodes {{ __typename {closed} }} }} {} {} {}",
        blockers_fields(),
        parts_fields(),
        mentions_fields("first: 100")
    )
}

/// The changes that name an issue, a page of them.
fn mentions_fields(page: &str) -> String {
    format!(
        "mentions: timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], {page}) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ __typename ... on CrossReferencedEvent {{ source {{ __typename ... on PullRequest {{ number repository {{ nameWithOwner }} }} }} }} }} }}"
    )
}

/// The question of a page of an issue's mentions past the first.
pub(crate) fn mentions_question() -> String {
    of_item(
        ", $cursor: String",
        &mentions_fields("first: 100, after: $cursor"),
    )
}

pub(crate) fn parts_fields() -> String {
    format!("subIssues(first: 100) {{ totalCount nodes {{ {NAMED} }} }}")
}

pub(crate) fn blockers_fields() -> String {
    format!("blockedBy(first: 100) {{ totalCount nodes {{ {NAMED} }} }}")
}

/// The question `ticket` asks: the digest, what stands beside it, and the
/// first page of the history `window` takes.
pub(crate) fn ticket_question(window: Option<Window>) -> String {
    let history = window.and_then(|w| history_fields(None, w));
    let vars = if history.is_some() {
        ", $cursor: String"
    } else {
        ""
    };
    of_item(
        vars,
        &format!(
            "{} {} {}",
            digest_fields(),
            beside_fields(),
            history.unwrap_or_default()
        ),
    )
}

/// The question of a history page past the first, or of the first when
/// `ticket` did not ask it.
pub(crate) fn history_question(only: Option<&[HappenedKind]>, window: Window) -> String {
    match history_fields(only, window) {
        Some(fields) => of_item(", $cursor: String", &fields),
        None => of_item("", ""),
    }
}

/// The question `list` asks of a page: the project's issues, oldest filed
/// first. `narrow` is GitHub's filter, which only narrows: each issue is
/// held to the caller's filter again.
pub(crate) fn list_question(narrow: &Narrow) -> String {
    issues_question("CREATED_AT, direction: ASC", narrow)
}

/// The question `recent` asks of a page: the project's issues, newest
/// updated first.
pub(crate) fn recent_question(narrow: &Narrow) -> String {
    issues_question("UPDATED_AT, direction: DESC", narrow)
}

/// The question `count` asks: how many issues GitHub's own filter takes.
pub(crate) fn count_question(narrow: &Narrow) -> String {
    let args = match narrow.args.strip_prefix(", ") {
        Some(f) => format!("({f})"),
        None => String::new(),
    };
    format!(
        "query($owner: String!, $name: String!{}) {{ repository(owner: $owner, name: $name) {{ issues{args} {{ totalCount }} }} }}",
        narrow.decls
    )
}

fn issues_question(order: &str, narrow: &Narrow) -> String {
    format!(
        "query($owner: String!, $name: String!, $cursor: String{}) {{ repository(owner: $owner, name: $name) {{ issues(first: 100, after: $cursor, orderBy: {{field: {order}}}{}) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ number repository {{ nameWithOwner }} {} }} }} }} }}",
        narrow.decls,
        narrow.args,
        digest_fields()
    )
}

/// The question `marks` asks of a page: the project's labels by name.
pub(crate) const MARKS: &str = "query($owner: String!, $name: String!, $cursor: String) { repository(owner: $owner, name: $name) { labels(first: 100, after: $cursor, orderBy: {field: NAME, direction: ASC}) { totalCount pageInfo { hasNextPage endCursor } nodes { id name } } } }";

/// The question `targets` asks of a page: the project's milestones, open
/// and closed, by number.
pub(crate) const TARGETS: &str = "query($owner: String!, $name: String!, $cursor: String) { repository(owner: $owner, name: $name) { milestones(first: 100, after: $cursor, states: [OPEN, CLOSED], orderBy: {field: NUMBER, direction: ASC}) { totalCount pageInfo { hasNextPage endCursor } nodes { number title dueOn createdAt state open: issues(states: [OPEN]) { totalCount } closed: issues(states: [CLOSED]) { totalCount } } } } }";

/// The question of several digests, with the newest close of each when
/// `closers`.
pub(crate) fn several_question(count: usize, closers: bool) -> String {
    let more = if closers {
        format!(
            "{}{}",
            closes_fields(),
            closers_fields(CLOSERS_IN_LIST, true)
        )
    } else {
        String::new()
    };
    of_items(count, &format!("{}{more}", digest_fields()))
}

/// An issue's newest close event, as its closer is read.
fn closes_fields() -> String {
    format!(
        " closes: timelineItems(itemTypes: [CLOSED_EVENT], last: 1) {{ nodes {{ __typename {} }} }}",
        event_nodes(&[&EVENTS[7]])
    )
}

/// The fields of each issue `closed_since` reads: its digest, its newest
/// close, how many parts it has, and the pull requests that close it.
pub(crate) fn closed_fields() -> String {
    format!(
        "{} subIssues {{ totalCount }}{}{}",
        digest_fields(),
        closes_fields(),
        closers_fields(CLOSERS_IN_LIST, true)
    )
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
pub(crate) struct Milestone {
    number: u64,
    title: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default, rename = "dueOn")]
    due_on: Option<String>,
}

#[derive(Deserialize)]
struct Label {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Parent {
    number: u64,
    repository: issue_reads::Repo,
}

/// An issue's fields, as every digest reads them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DigestNode {
    pub(crate) number: u64,
    title: String,
    pub(crate) body: String,
    state: String,
    state_reason: Option<String>,
    url: String,
    pub(crate) created_at: String,
    updated_at: String,
    pub(crate) closed_at: Option<String>,
    author: Option<Who>,
    issue_type: Option<Name>,
    pub(crate) milestone: Option<Milestone>,
    parent: Option<Parent>,
    labels: Page<Label>,
}

/// A ticket's answer: its digest, what stands beside it, and maybe the
/// first page of its history.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TicketNode {
    #[serde(flatten)]
    pub(crate) digest: DigestNode,
    pub(crate) assignees: Page<Who>,
    pub(crate) closes: Page<EventNode>,
    pub(crate) blocked_by: Page<Named>,
    pub(crate) sub_issues: Page<Named>,
    pub(crate) mentions: Page<Mention>,
    #[serde(default)]
    pub(crate) events: Option<Page<EventNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithClosesNode {
    #[serde(flatten)]
    digest: DigestNode,
    closes: Page<EventNode>,
}

/// An issue as `closed_since` reads it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClosedNode {
    #[serde(flatten)]
    with: WithClosesNode,
    sub_issues: Count,
}

#[derive(Deserialize)]
pub(crate) struct HistoryNode {
    #[serde(default)]
    pub(crate) milestone: Option<Milestone>,
    #[serde(default)]
    pub(crate) events: Option<Page<EventNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartsNode {
    #[serde(default)]
    sub_issues: Option<Page<Named>>,
    #[serde(default)]
    blocked_by: Option<Page<Named>>,
}

#[derive(Deserialize)]
struct MentionsNode {
    mentions: Page<Mention>,
}

#[derive(Deserialize)]
pub(crate) struct Mention {
    #[serde(default)]
    source: Option<Typed>,
}

#[derive(Deserialize)]
struct Source {
    number: u64,
    repository: issue_reads::Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Closing {
    #[serde(rename = "__typename")]
    kind: String,
    #[serde(default)]
    number: Option<u64>,
    #[serde(default)]
    merged: Option<bool>,
    #[serde(default)]
    repository: Option<issue_reads::Repo>,
    #[serde(default)]
    oid: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

/// One event of a timeline, of any kind a history reads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventNode {
    #[serde(rename = "__typename")]
    kind: String,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    actor: Option<Who>,
    #[serde(default)]
    label: Option<Label>,
    #[serde(default)]
    assignee: Option<Who>,
    #[serde(default)]
    milestone_title: Option<String>,
    #[serde(default)]
    previous_title: Option<String>,
    #[serde(default)]
    current_title: Option<String>,
    #[serde(default)]
    state_reason: Option<String>,
    #[serde(default)]
    closer: Option<Closing>,
    #[serde(default)]
    issue_type: Option<Name>,
    #[serde(default)]
    blocking_issue: Option<Named>,
}

#[derive(Deserialize)]
struct Issues {
    issues: Page<DigestNode>,
}

#[derive(Deserialize)]
struct Counted {
    issues: Count,
}

#[derive(Deserialize)]
struct Labels {
    labels: Page<Label>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MilestoneNode {
    number: u64,
    title: String,
    due_on: Option<String>,
    created_at: String,
    state: String,
    open: Count,
    closed: Count,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

#[derive(Deserialize)]
struct Milestones {
    milestones: Page<MilestoneNode>,
}

/// The number of a ticket key: GitHub's issues are numbers alone, so a
/// key of another tracker names no issue here.
pub(crate) fn number(key: &TicketKey) -> Got<u64> {
    match key {
        TicketKey::Number(n) => Ok(n.get()),
        TicketKey::Key(_) => Err(Outcome::NotFound),
    }
}

pub(crate) fn ticket_key(n: u64) -> Got<TicketKey> {
    NonZeroU64::new(n).map(TicketKey::Number).ok_or(MALFORMED)
}

/// Why an issue closed, as GitHub words it; none given reads as done.
/// GitHub's duplicate names no original here, so it reads as not planned,
/// as tehas reads it: the original into `Duplicate` is a 2.1 item. A word
/// this copy does not know fails closed.
fn reason(word: Option<&str>) -> Got<CloseReason> {
    match word {
        None | Some("COMPLETED") => Ok(CloseReason::Done),
        Some("NOT_PLANNED" | "DUPLICATE") => Ok(CloseReason::NotPlanned),
        Some(_) => Err(MALFORMED),
    }
}

pub(crate) fn open_of(state: &str) -> Got<bool> {
    match state {
        "OPEN" => Ok(true),
        "CLOSED" => Ok(false),
        _ => Err(MALFORMED),
    }
}

/// Oldest first; of two events in one second an addition before a removal,
/// and of two of one kind the order of the site's answer.
pub(crate) fn order(events: &mut [TicketEvent]) {
    let removal = |e: &TicketEvent| {
        matches!(
            e.what,
            Happened::Unmarked(_) | Happened::Unassigned(_) | Happened::BlockerRemoved(_)
        )
    };
    events.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| removal(a).cmp(&removal(b))));
}

impl Items {
    /// The one reading of an issue's fields.
    pub(crate) fn digest(&self, d: &DigestNode) -> Got<TicketDigest> {
        let state = match open_of(&d.state)? {
            true => TicketState::Open,
            false => TicketState::Closed(reason(d.state_reason.as_deref())?),
        };
        let link = WebLink::new(d.url.clone()).map_err(|_| MALFORMED)?;
        let labels = Page {
            total_count: d.labels.total_count,
            page_info: None,
            nodes: d
                .labels
                .nodes
                .iter()
                .map(|l| {
                    l.as_ref().map(|l| Label {
                        id: l.id.clone(),
                        name: l.name.clone(),
                    })
                })
                .collect(),
        }
        .one_page()?;
        let mut digest = TicketDigest::new(
            ticket_key(d.number)?,
            state,
            at(&d.created_at)?,
            at(&d.updated_at)?,
            revision(&[&d.title, &d.body]),
            link,
        );
        digest.title = d.title.clone();
        digest.kind = d.issue_type.as_ref().map(|t| Kind::named(&t.name));
        digest.marks = labels
            .iter()
            .filter_map(|l| words::mark_of(&l.name))
            .collect();
        // The site's names whole, for display alone (Decided 130).
        digest.labels = labels.iter().map(|l| l.name.clone()).collect();
        digest.target = match &d.milestone {
            None => None,
            Some(m) => {
                let mut t = TargetName::new(TargetId::new(m.number.to_string()), m.title.clone());
                t.open = m.state.as_deref().map(open_of).transpose()?;
                t.due = m.due_on.as_deref().map(at).transpose()?;
                Some(t)
            }
        };
        digest.author = d.author.as_ref().map(|a| account(a, self.h.shared.bot()));
        digest.parent = match &d.parent {
            None => None,
            Some(p) => Some(self.named(&p.repository, p.number, ticket_key)?),
        };
        Ok(digest)
    }

    /// What closed an issue, as its close event names it: a change of
    /// this project, a commit, or by hand the account that closed it.
    fn closer(&self, e: &EventNode) -> Option<Closer> {
        match &e.closer {
            None => e
                .actor
                .as_ref()
                .map(|a| Closer::Account(account(a, self.h.shared.bot()))),
            Some(c) => match c.kind.as_str() {
                "PullRequest" => {
                    let repo = c.repository.as_ref()?;
                    let n = c.number?;
                    if self.mine(repo) {
                        return Some(Closer::Change {
                            no: ChangeNo::new(n)?,
                            merged: c.merged.unwrap_or(false),
                        });
                    }
                    // A change of another project, named as GitHub names
                    // it there, with its link.
                    let link = WebLink::new(c.url.clone()?).ok()?;
                    Some(Closer::change_elsewhere(
                        tehas_ports::ProjectName::new(repo.name_with_owner.clone()),
                        tehas_ports::ItemName::new(n.to_string()),
                        link,
                    ))
                }
                "Commit" => CommitId::new(c.oid.clone()?).ok().map(Closer::Commit),
                _ => None,
            },
        }
    }

    /// The one reading of a timeline's event, for every history and close.
    /// An event GitHub leaves what it names out of, as a label or an
    /// account that is gone, is `Happened::Unknown`.
    pub(crate) fn event(&self, e: &EventNode, milestone: Option<&Milestone>) -> Got<TicketEvent> {
        let mut mark_id = None;
        let what = match e.kind.as_str() {
            "LabeledEvent" | "UnlabeledEvent" => match &e.label {
                Some(l) => match words::mark_of(&l.name) {
                    Some(m) => {
                        mark_id = Some(MarkId::new(l.id.clone()));
                        if e.kind == "LabeledEvent" {
                            Happened::Marked(m)
                        } else {
                            Happened::Unmarked(m)
                        }
                    }
                    None => Happened::Unknown,
                },
                None => Happened::Unknown,
            },
            "AssignedEvent" => e.assignee.as_ref().map_or(Happened::Unknown, |a| {
                Happened::Assigned(account(a, self.h.shared.bot()))
            }),
            "UnassignedEvent" => e.assignee.as_ref().map_or(Happened::Unknown, |a| {
                Happened::Unassigned(account(a, self.h.shared.bot()))
            }),
            "MilestonedEvent" => match (milestone, &e.milestone_title) {
                (Some(m), Some(t)) if m.title == *t => {
                    Happened::Targeted(Some(TargetId::new(m.number.to_string())))
                }
                _ => Happened::Unknown,
            },
            "DemilestonedEvent" => Happened::Targeted(None),
            "RenamedTitleEvent" => match (&e.previous_title, &e.current_title) {
                (Some(from), Some(to)) => Happened::Retitled {
                    from: from.clone(),
                    to: to.clone(),
                },
                _ => Happened::Unknown,
            },
            "ClosedEvent" => Happened::Closed {
                reason: reason(e.state_reason.as_deref())?,
                closer: self.closer(e),
            },
            "ReopenedEvent" => Happened::Reopened,
            "IssueTypeAddedEvent" | "IssueTypeChangedEvent" => {
                e.issue_type.as_ref().map_or(Happened::Unknown, |t| {
                    Happened::Kind(Some(Kind::named(&t.name)))
                })
            }
            "IssueTypeRemovedEvent" => Happened::Kind(None),
            "BlockedByAddedEvent" | "BlockedByRemovedEvent" => match &e.blocking_issue {
                Some(b) => {
                    let on =
                        self.named(&b.repository, b.number, |n| ticket_key(n).map(Item::Ticket))?;
                    if e.kind == "BlockedByAddedEvent" {
                        Happened::BlockerAdded(on)
                    } else {
                        Happened::BlockerRemoved(on)
                    }
                }
                None => Happened::Unknown,
            },
            _ => Happened::Unknown,
        };
        let mut event = TicketEvent::new(what);
        event.by = e.actor.as_ref().map(|a| account(a, self.h.shared.bot()));
        event.at = Some(at(e.created_at.as_deref().ok_or(MALFORMED)?)?);
        event.mark_id = mark_id;
        Ok(event)
    }

    pub(crate) fn part(&self, n: &Named) -> Got<Part> {
        Ok(Part::new(
            self.named(&n.repository, n.number, ticket_key)?,
            open_of(&n.state)?,
        ))
    }

    pub(crate) fn blocker(&self, n: &Named) -> Got<Blocker> {
        let state = match open_of(&n.state)? {
            true => BlockerState::Open,
            false => BlockerState::Closed,
        };
        Ok(Blocker::new(
            self.named(&n.repository, n.number, |n| ticket_key(n).map(Item::Ticket))?,
            state,
        ))
    }

    /// A history, read page by page from `first`, a page already asked,
    /// or from its first page: whole, oldest page first, to its end or past
    /// the bound; the last n, newest page first, until one more than n of
    /// the kinds asked are found or the history begins. Then cut to the
    /// window, by kind.
    pub(crate) fn history_of(
        &mut self,
        number: u64,
        only: Option<&[HappenedKind]>,
        window: Window,
        mut first: Option<HistoryNode>,
    ) -> Got<Took<TicketEvent>> {
        let question = history_question(only, window);
        let back = matches!(window, Window::Last(_));
        let wanted = match window {
            Window::Whole(bound) => bound.get() as usize,
            Window::Last(n) => n.get() as usize,
        };
        let mut taken: Vec<TicketEvent> = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let node = match first.take() {
                Some(n) => n,
                None => {
                    let mut vars = project_vars(self, Some(number));
                    vars.push(("cursor", cursor.clone().map_or(Var::Null, Var::Text)));
                    let item: ByNumber = self.query(&question, &vars)?;
                    self.issue(item.item, number)?
                }
            };
            pages += 1;
            let Some(page) = node.events else {
                // GitHub keeps no event of the kinds asked.
                return Ok(Took::default());
            };
            let mut read = Vec::new();
            for e in page.nodes.iter() {
                let e = e.as_ref().ok_or(INCONSISTENT)?;
                let event = self.event(e, node.milestone.as_ref())?;
                if only.is_none_or(|ks| ks.contains(&event.what.kind())) {
                    read.push(event);
                }
            }
            let next = if back {
                read.extend(taken);
                taken = read;
                page.previous()?
            } else {
                taken.extend(read);
                page.next()?
            };
            if taken.len() > wanted {
                if back {
                    break;
                }
                return Err(CUT);
            }
            match next {
                None => break,
                Some(_) if pages >= PAGES_MAX => {
                    // Too long to read whole, or to tell whether more of
                    // the kinds asked come before.
                    return Err(if back { INCONSISTENT } else { CUT });
                }
                Some(c) => cursor = Some(c),
            }
        }
        // Ordered before the window is cut, so the newest n are the last
        // n of the whole history.
        order(&mut taken);
        let more = taken.len() > wanted;
        let skip = taken.len().saturating_sub(wanted);
        let items: Vec<TicketEvent> = taken.into_iter().skip(skip).collect();
        let mut took = Took::default();
        took.items = items;
        took.more = more;
        Ok(took)
    }

    /// `Tickets::ticket`: one question for the digest, what stands beside
    /// it and the first page of its history, and one more for each page
    /// of history past the first.
    fn ticket_of(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        let n = number(key)?;
        let window = history.or(depth.history());
        let mut vars = project_vars(self, Some(n));
        let question = ticket_question(window);
        if window.and_then(|w| history_fields(None, w)).is_some() {
            vars.push(("cursor", Var::Null));
        }
        let item: ByNumber = self.query(&question, &vars)?;
        let node: TicketNode = self.issue(item.item, n)?;
        self.assemble_ticket(n, key, depth, node, |items, first| match window {
            None => {
                let mut cut = Took::default();
                cut.more = true;
                Ok(cut)
            }
            Some(w) => items.history_of(n, None, w, Some(first)),
        })
    }

    /// The ticket of item `n` from its node, for every reader of a whole
    /// ticket. `history` reads its history from the node's first page of
    /// events, as the reader's ask takes it.
    pub(crate) fn assemble_ticket(
        &mut self,
        n: u64,
        key: &TicketKey,
        depth: Depth,
        node: TicketNode,
        history: impl FnOnce(&mut Items, HistoryNode) -> Got<Took<TicketEvent>>,
    ) -> Got<Ticket> {
        let digest = self.digest(&node.digest)?;
        let closer = match digest.state {
            TicketState::Open => None,
            _ => match node.closes.whole()?.last() {
                Some(e) => match self.event(e, None)?.what {
                    Happened::Closed { closer, .. } => closer,
                    _ => None,
                },
                None => None,
            },
        };
        let bot = self.h.shared.bot();
        let assignees = node
            .assignees
            .one_page()?
            .iter()
            .map(|a| account(a, bot))
            .collect();
        let parts = node
            .sub_issues
            .one_page()?
            .iter()
            .map(|p| self.part(p))
            .collect::<Got<Vec<_>>>()?;
        let blockers = node
            .blocked_by
            .one_page()?
            .iter()
            .map(|b| self.blocker(b))
            .collect::<Got<Vec<_>>>()?;
        let mentioned_by = self.mentions_of(n, node.mentions)?;
        let first = HistoryNode {
            milestone: node.digest.milestone,
            events: node.events,
        };
        let history = history(self, first)?;
        let read = marker_text::read(&node.digest.body, key.same_item());
        let mut ticket = Ticket::new(digest);
        ticket.text = match depth {
            Depth::Cut { .. } => issue_reads::cut(&read.text),
            _ => read.text,
        };
        ticket.closed = match (&ticket.digest.state, &node.digest.closed_at) {
            (TicketState::Open, _) => None,
            (_, Some(t)) => Some(at(t)?),
            (_, None) => return Err(MALFORMED),
        };
        ticket.closer = closer;
        ticket.parts = parts;
        ticket.blockers = blockers;
        ticket.assignees = assignees;
        ticket.markers = read.markers;
        ticket.mentioned_by = mentioned_by;
        ticket.history = history;
        Ok(ticket)
    }

    /// The changes that name issue `n`, each once, from its first page of
    /// cross-references and the pages after it. Past `ALL_MAX` events,
    /// `Unread(Cut)`, never a short list.
    pub(crate) fn mentions_of(
        &mut self,
        n: u64,
        first: Page<Mention>,
    ) -> Got<Vec<tehas_ports::Ref<ChangeNo>>> {
        let mut mentioned_by = Vec::new();
        let mut read = 0usize;
        let mut page = first;
        loop {
            let next = page.next()?;
            for m in page.whole()? {
                read += 1;
                let Some(source) = m.source.filter(|s| s.kind == "PullRequest") else {
                    continue;
                };
                let s: Source = source.read()?;
                let r = self.named(&s.repository, s.number, |n| {
                    ChangeNo::new(n).ok_or(MALFORMED)
                })?;
                if !mentioned_by.contains(&r) {
                    mentioned_by.push(r);
                }
            }
            if read > ALL_MAX.get() as usize {
                return Err(CUT);
            }
            let Some(cursor) = next else {
                return Ok(mentioned_by);
            };
            let mut vars = project_vars(self, Some(n));
            vars.push(("cursor", Var::Text(cursor)));
            let item: ByNumber = self.query(&mentions_question(), &vars)?;
            let node: MentionsNode = self.issue(item.item, n)?;
            page = node.mentions;
        }
    }

    /// What a number names: an issue is a ticket, a pull request a change.
    fn what(&self, node: Option<Typed>, n: u64) -> Got<Item> {
        let node = node.ok_or(Outcome::NotFound)?;
        match node.kind.as_str() {
            "Issue" => {
                let _: issue_reads::Head = self.issue(Some(node), n)?;
                Ok(Item::Ticket(ticket_key(n)?))
            }
            "PullRequest" => {
                let pr: Source = node.read()?;
                if pr.number != n || !self.mine(&pr.repository) {
                    return Err(INCONSISTENT);
                }
                Ok(Item::Change(ChangeNo::new(n).ok_or(MALFORMED)?))
            }
            _ => Err(MALFORMED),
        }
    }

    /// Several items' answers, a question for each `SEVERAL_MAX` numbers,
    /// each read by `read`; a key that names no issue here is `NotFound`
    /// with nothing asked.
    fn each<T: Clone>(
        &mut self,
        keys: &[TicketKey],
        question: impl Fn(usize) -> String,
        read: impl Fn(&Items, Option<Typed>, u64) -> Got<T>,
    ) -> Vec<(TicketKey, Got<T>)> {
        let mut numbers: Vec<u64> = keys.iter().filter_map(|k| number(k).ok()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut answers: Vec<(u64, Got<T>)> = Vec::new();
        for chunk in numbers.chunks(SEVERAL_MAX) {
            let aliases: Vec<String> = (0..chunk.len()).map(alias).collect();
            let vars = several_vars(&self.h.shared.owner, &self.h.shared.name, chunk);
            let got = self.answer(|me| me.query_each(&question(chunk.len()), &vars, &aliases));
            match got {
                Ok(mut items) => {
                    for (n, a) in chunk.iter().zip(&aliases) {
                        let one = match items.remove(a).unwrap_or(Err(MALFORMED)) {
                            Ok(node) => read(self, Some(node), *n),
                            Err(o) => Err(o),
                        };
                        if let Err(o) = &one {
                            self.h.report(o);
                        }
                        answers.push((*n, one));
                    }
                }
                Err(o) => answers.extend(chunk.iter().map(|n| (*n, Err(o.clone())))),
            }
        }
        keys.iter()
            .map(|k| {
                let got = match number(k) {
                    Err(o) => Err(o),
                    Ok(n) => answers
                        .iter()
                        .find(|(m, _)| *m == n)
                        .map_or(Err(MALFORMED), |(_, a)| a.clone()),
                };
                (k.clone(), got)
            })
            .collect()
    }
}

/// Whether `digest` is one `filter` takes.
pub(crate) fn takes(filter: &Filter, digest: &TicketDigest) -> bool {
    filter
        .open
        .is_none_or(|o| o == (digest.state == TicketState::Open))
        && filter.carrying.iter().all(|m| digest.marks.contains(m))
        && (filter.carrying_any.is_empty()
            || filter.carrying_any.iter().any(|m| digest.marks.contains(m)))
        && filter
            .kind
            .as_ref()
            .is_none_or(|k| digest.kind.as_ref() == Some(k))
        && filter
            .target
            .as_ref()
            .is_none_or(|t| digest.target.as_ref().is_some_and(|d| d.id == *t))
}

/// GitHub's own filter for a `Filter`, which only narrows: the state, the
/// labels every taken ticket carries, and the milestone. The labels and the
/// milestone are the question's variables, never its text.
pub(crate) struct Narrow {
    /// The issues' arguments, after their order.
    pub(crate) args: String,
    /// The variables the arguments declare.
    pub(crate) decls: String,
    labels: Option<Vec<String>>,
    milestone: Option<String>,
}

impl Narrow {
    /// The variables of the filter, after the project's and the cursor.
    pub(crate) fn vars(&self) -> Vec<(&'static str, Var)> {
        let mut vars = Vec::new();
        if let Some(labels) = &self.labels {
            vars.push(("labels", Var::Texts(labels.clone())));
        }
        if let Some(m) = &self.milestone {
            vars.push(("milestone", Var::Text(m.clone())));
        }
        vars
    }
}

/// GitHub's filter for `filter`. A mark with no label or a target that is
/// no milestone's number is `Refused(Invalid)`.
pub(crate) fn narrow(filter: &Filter) -> Got<Narrow> {
    let invalid = Outcome::Refused(Refusal::Invalid);
    let mut args = Vec::new();
    let mut decls = String::new();
    match filter.open {
        Some(true) => args.push("states: [OPEN]"),
        Some(false) => args.push("states: [CLOSED]"),
        None => {}
    }
    let label = |m: &Mark| {
        let label = words::mark_name(m);
        if label.is_empty() {
            Err(invalid.clone())
        } else {
            Ok(label)
        }
    };
    let mut labels = None;
    if !filter.carrying.is_empty() {
        labels = Some(filter.carrying.iter().map(label).collect::<Got<Vec<_>>>()?);
        args.push("labels: $labels");
        decls.push_str(", $labels: [String!]");
    }
    filter
        .carrying_any
        .iter()
        .map(label)
        .collect::<Got<Vec<_>>>()?;
    let mut milestone = None;
    if let Some(target) = &filter.target {
        let no = target.as_str();
        if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid);
        }
        milestone = Some(no.to_owned());
        args.push("milestoneNumber: $milestone");
        decls.push_str(", $milestone: String");
    }
    Ok(Narrow {
        args: match args.is_empty() {
            true => String::new(),
            false => format!(", filterBy: {{{}}}", args.join(", ")),
        },
        decls,
        labels,
        milestone,
    })
}

/// The most pages of labels `marks` reads: a project with more labels than
/// these hold is answered `Unread(Cut)`, never a short list of its marks.
const MARK_PAGES: usize = 10;

impl Items {
    /// A page of the project's issues by `question`, after `cursor`.
    fn issues_page(
        &mut self,
        question: &str,
        narrow: &Narrow,
        cursor: Option<String>,
    ) -> Got<Issues> {
        let mut vars = project_vars(self, None);
        vars.push(("cursor", cursor.map_or(Var::Null, Var::Text)));
        vars.extend(narrow.vars());
        self.query(question, &vars)
    }

    /// `Tickets::list`: a question a page of a hundred issues, to the end
    /// or past the bound, held to GitHub's count: every page gives the
    /// same count, and a whole read holds exactly it, so an issue that
    /// went or came between pages is `Unread(Inconsistent)`, read again
    /// once by the caller.
    fn list_of(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        let narrow = narrow(filter)?;
        let question = list_question(&narrow);
        let mut all: Vec<TicketDigest> = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        let mut total = None;
        let mut cursor: Option<String> = None;
        for _ in 0..PAGES_MAX {
            let page = self.issues_page(&question, &narrow, cursor.take())?.issues;
            let count = page.total_count.ok_or(MALFORMED)?;
            if total.is_some_and(|t| t != count) {
                return Err(INCONSISTENT);
            }
            total = Some(count);
            let next = page.next()?;
            for node in page.whole()? {
                if seen.contains(&node.number) {
                    return Err(INCONSISTENT);
                }
                seen.push(node.number);
                let digest = self.digest(&node)?;
                if takes(filter, &digest) {
                    all.push(digest);
                }
            }
            if all.len() > bound.get() as usize {
                return Err(CUT);
            }
            match next {
                Some(c) => cursor = Some(c),
                None => {
                    if u64::try_from(seen.len()).ok() != total {
                        return Err(INCONSISTENT);
                    }
                    all.sort_by(|a, b| {
                        let no = |d: &TicketDigest| number(&d.key).unwrap_or_default();
                        a.created.cmp(&b.created).then_with(|| no(a).cmp(&no(b)))
                    });
                    return Ok(Whole::new(all));
                }
            }
        }
        Err(CUT)
    }

    /// A list of the project paged by `question`, read whole to `bound`:
    /// past it, `Unread(Cut)` from the first page's count, with no page
    /// more asked.
    pub(super) fn paged<P: serde::de::DeserializeOwned, T>(
        &mut self,
        question: &str,
        bound: Bound,
        page_of: impl Fn(P) -> Page<T>,
    ) -> Got<Vec<T>> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        let mut total = None;
        for _ in 0..PAGES_MAX {
            let mut vars = project_vars(self, None);
            vars.push(("cursor", cursor.clone().map_or(Var::Null, Var::Text)));
            let page = page_of(self.query(question, &vars)?);
            let count = page.total_count.ok_or(MALFORMED)?;
            if count > u64::from(bound.get()) {
                return Err(CUT);
            }
            if total.is_some_and(|t| t != count) {
                return Err(INCONSISTENT);
            }
            total = Some(count);
            let next = page.next()?;
            all.extend(page.whole()?);
            match next {
                Some(c) => cursor = Some(c),
                None => {
                    if u64::try_from(all.len()).ok() != total {
                        return Err(INCONSISTENT);
                    }
                    return Ok(all);
                }
            }
        }
        Err(CUT)
    }

    /// `Tickets::recent`: pages of the newest updated issues, each held
    /// to the filter, until one more than `first` are taken or the issues
    /// end, so `more` is exact. An issue updated between two pages moves
    /// to the first, out of the pages read: after more than one page the
    /// first is read again, and a count or first page that moved is
    /// `Unread(Inconsistent)`, read again once by the caller.
    fn recent_of(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        let narrow = narrow(filter)?;
        let question = recent_question(&narrow);
        let wanted = first.get() as usize;
        let mut taken: Vec<TicketDigest> = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        let mut front: Option<(u64, Vec<(u64, String)>)> = None;
        let mut cursor: Option<String> = None;
        let shape = |page: &Page<DigestNode>| -> Got<(u64, Vec<(u64, String)>)> {
            let total = page.total_count.ok_or(MALFORMED)?;
            let nodes = page
                .nodes
                .iter()
                .map(|n| n.as_ref().map(|n| (n.number, n.updated_at.clone())))
                .collect::<Option<Vec<_>>>()
                .ok_or(INCONSISTENT)?;
            Ok((total, nodes))
        };
        for pages in 1..=PAGES_MAX {
            let page = self.issues_page(&question, &narrow, cursor.take())?.issues;
            let now = shape(&page)?;
            match &front {
                None => front = Some(now),
                Some((total, _)) if *total != now.0 => return Err(INCONSISTENT),
                Some(_) => {}
            }
            let next = page.next()?;
            for node in page.whole()? {
                if seen.contains(&node.number) {
                    return Err(INCONSISTENT);
                }
                seen.push(node.number);
                let digest = self.digest(&node)?;
                if takes(filter, &digest) {
                    taken.push(digest);
                }
            }
            if taken.len() > wanted || next.is_none() {
                if pages > 1 {
                    let again = self.issues_page(&question, &narrow, None)?.issues;
                    if Some(shape(&again)?) != front {
                        return Err(INCONSISTENT);
                    }
                }
                let more = taken.len() > wanted;
                taken.truncate(wanted);
                let mut took = Took::default();
                took.items = taken;
                took.more = more;
                return Ok(took);
            }
            cursor = next;
        }
        // Too far to tell whether one more is taken.
        Err(INCONSISTENT)
    }

    /// `Tickets::count`: GitHub's own count, for a filter it can express
    /// whole: the state, at most one mark and the target.
    fn count_of(&mut self, filter: &Filter) -> Got<u64> {
        let marks = filter.carrying.len() + filter.carrying_any.len();
        if marks > 1 || filter.kind.is_some() {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let mut whole = filter.clone();
        whole.carrying.append(&mut whole.carrying_any);
        let narrow = narrow(&whole)?;
        let mut vars = project_vars(self, None);
        vars.extend(narrow.vars());
        let page: Counted = self.query(&count_question(&narrow), &vars)?;
        Ok(page.issues.total_count)
    }

    /// `Tickets::marks`: the project's labels, a hundred a page, to at
    /// most `MARK_PAGES` pages, each that is a mark kept. The bound counts
    /// the marks: past it, or with labels left past the last page read,
    /// `Unread(Cut)`. Every page gives the same count of labels, and the
    /// labels read hold exactly it.
    fn marks_of(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        let mut held: Vec<MarkHeld> = Vec::new();
        let mut read = 0u64;
        let mut total = None;
        let mut cursor: Option<String> = None;
        for _ in 0..MARK_PAGES {
            let mut vars = project_vars(self, None);
            vars.push(("cursor", cursor.take().map_or(Var::Null, Var::Text)));
            let page: Labels = self.query(MARKS, &vars)?;
            let page = page.labels;
            let count = page.total_count.ok_or(MALFORMED)?;
            if total.is_some_and(|t| t != count) {
                return Err(INCONSISTENT);
            }
            total = Some(count);
            let next = page.next()?;
            for l in page.whole()? {
                read += 1;
                let Some(mark) = words::mark_of(&l.name) else {
                    continue;
                };
                if held.iter().any(|h| h.mark == mark || h.id.as_str() == l.id) {
                    return Err(INCONSISTENT);
                }
                held.push(MarkHeld::new(mark, MarkId::new(l.id)));
            }
            if held.len() > bound.get() as usize {
                return Err(CUT);
            }
            match next {
                Some(c) => cursor = Some(c),
                None if Some(read) == total => return Ok(Whole::new(held)),
                None => return Err(INCONSISTENT),
            }
        }
        Err(CUT)
    }

    fn targets_of(&mut self, bound: Bound) -> Got<Whole<Target>> {
        let nodes = self.paged(TARGETS, bound, |m: Milestones| m.milestones)?;
        nodes
            .into_iter()
            .map(|m| {
                let mut t = Target::new(
                    TargetId::new(m.number.to_string()),
                    m.title,
                    at(&m.created_at)?,
                );
                t.due = m.due_on.as_deref().map(at).transpose()?;
                t.open = open_of(&m.state)?;
                t.open_count = u32::try_from(m.open.total_count).map_err(|_| MALFORMED)?;
                t.closed_count = u32::try_from(m.closed.total_count).map_err(|_| MALFORMED)?;
                Ok(t)
            })
            .collect::<Got<Vec<_>>>()
            .map(Whole::new)
    }

    /// `Tickets::find_marked` (I4 slice 21): the issues carrying `mark`,
    /// open, closed or both as `open` asks, listed whole to
    /// `FIND_MARKED_MAX`, then each read whole as its blueprint, its body
    /// and every comment, since ticket and blueprint are one item on
    /// GitHub. A ticket is kept when a marker of `kind` and `key` stands in
    /// its body or a comment that is ours (`vouched`): written by the
    /// factory's own account and unedited, or last edited by it or by an
    /// account of Triage standing or higher. A marker anyone else wrote,
    /// or that anyone else last edited, is never ours. One question for the list, a page a
    /// hundred, then one a ticket and a page of its comments: a caller asks
    /// it only to settle a write that may have been made.
    ///
    /// Any read that fails is the answer: a ticket not read is never left
    /// out. More issues than `FIND_MARKED_MAX` carrying the mark is
    /// `Unread(Cut)` with none read; so is one past `ALL_MAX` comments
    /// whose body holds no marker of ours, since its comments cannot be
    /// read whole.
    #[expect(
        clippy::field_reassign_with_default,
        reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
    )]
    fn find_marked_of(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        let mut filter = Filter::default();
        filter.open = open;
        filter.carrying = vec![mark.clone()];
        let bound = Bound::new(FIND_MARKED_MAX).ok_or(MALFORMED)?;
        let listed = self.settled(|me| me.list_of(&filter, bound))?;
        let holds = |markers: &[Marker]| {
            markers
                .iter()
                .any(|m| m.kind() == *kind && m.key().as_ref() == Some(key))
        };
        let mut found = Vec::new();
        for digest in listed.into_items() {
            let no = BlueprintNo::new(number(&digest.key)?).ok_or(MALFORMED)?;
            let read = match self.settled(|me| me.blueprint_of(no, Depth::All)) {
                Ok(read) => read,
                // Past `ALL_MAX` comments: its body may still vouch for it.
                Err(o) if o == CUT => {
                    let body = self.settled(|me| me.blueprint_of(no, Depth::Cut { notes: 0 }))?;
                    if holds(&body.markers)
                        && self.vouched(body.author.as_ref(), body.editor.as_ref())?
                    {
                        found.push(digest.key);
                        continue;
                    }
                    return Err(CUT);
                }
                Err(o) => return Err(o),
            };
            let mut is_marked =
                holds(&read.markers) && self.vouched(read.author.as_ref(), read.editor.as_ref())?;
            for c in read.comments.items.iter().filter(|c| holds(&c.markers)) {
                if is_marked {
                    break;
                }
                is_marked = self.vouched(c.author.as_ref(), c.editor.as_ref())?;
            }
            if is_marked {
                found.push(digest.key);
            }
        }
        Ok(Whole::new(found))
    }

    /// Whether a text by `author`, last edited by `editor`, is ours to
    /// trust (the lead's ruling on I4 slice 21): written by the factory's
    /// own account (`AccountKind::Ours`, the App's bot by its type and
    /// numeric id) and unedited, or last edited by that account or by one
    /// whose standing on the project (`Identity::standing`, the one rule of
    /// who may act) is Triage or higher. Anyone else's edit, or an editor
    /// with no id, makes it not ours; so does one GitHub names no
    /// permission of. Any other standing that cannot be read is the answer.
    fn vouched(&mut self, author: Option<&Account>, editor: Option<&Account>) -> Got<bool> {
        let ours = |a: &Account| a.kind == AccountKind::Ours;
        if !author.is_some_and(ours) {
            return Ok(false);
        }
        match editor {
            None => Ok(true),
            Some(e) if ours(e) => Ok(true),
            Some(e) => match &e.id {
                None => Ok(false),
                // An account GitHub names no permission of on the project
                // has none.
                Some(id) => match tehas_ports::Identity::standing(&mut self.h, id) {
                    Ok(standing) => Ok(standing >= tehas_ports::Standing::Triage),
                    Err(Outcome::NotFound) => Ok(false),
                    Err(o) => Err(o),
                },
            },
        }
    }

    /// The closer of an issue's newest close event, if it names one.
    fn last_closer(&self, closes: Page<EventNode>) -> Got<Option<Closer>> {
        Ok(match closes.whole()?.last() {
            Some(e) => match self.event(e, None)?.what {
                Happened::Closed { closer, .. } => closer,
                _ => None,
            },
            None => None,
        })
    }

    /// `closed_since`: the list of closed issues updated since `since`,
    /// read whole (`work_pages`, which holds it to its total and reads the
    /// first page again when it spans more). A kind or a target the read
    /// cannot ask is `Refused(Unsupported)`, open tickets
    /// `Refused(Invalid)`; the marks are held to the filter here, before
    /// the bound is counted. Past `bound`, `Unread(Cut)`.
    fn closed_since_of(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        if filter.open == Some(true) {
            return Err(Outcome::Refused(Refusal::Invalid));
        }
        if filter.kind.is_some() || filter.target.is_some() {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let stamp = stamp(since).ok_or(Outcome::Refused(Refusal::Invalid))?;
        let which = Which::ClosedSince(stamp);
        let fields = closed_fields();
        let mut listed = self.settled(|me| me.work_pages(&which, &fields, false))?;
        listed.retain(|l| l.closed.is_some_and(|c| c >= since));
        listed.sort_by_key(|l| (l.created, l.number));
        let mut out = Vec::new();
        for l in listed {
            let closed = l.closed.ok_or(MALFORMED)?;
            let c = self.closed_ticket(l.node?, l.number, closed)?;
            if takes(filter, &c.digest) {
                out.push(c);
            }
        }
        if out.len() > bound.get() as usize {
            return Err(CUT);
        }
        Ok(Whole::new(out))
    }

    /// One closed issue of `closed_since`'s list.
    fn closed_ticket(&self, node: Typed, n: u64, closed: At) -> Got<ClosedTicket> {
        let merged = self.nested_closers(&node, ChangeStates::Merged)?;
        let d: ClosedNode = self.issue(Some(node), n)?;
        let digest = self.digest(&d.with.digest)?;
        let mut c = ClosedTicket::new(digest, closed);
        c.closer = self.last_closer(d.with.closes)?;
        c.part_count = u32::try_from(d.sub_issues.total_count).unwrap_or(u32::MAX);
        c.merged = merged;
        Ok(c)
    }

    /// One issue's parts or blockers, by its own question.
    fn parts_node(&mut self, key: &TicketKey, fields: &str) -> Got<PartsNode> {
        let n = number(key)?;
        let vars = project_vars(self, Some(n));
        let item: ByNumber = self.query(&of_item("", fields), &vars)?;
        self.issue(item.item, n)
    }

    /// A read this slice does not answer yet: past the deadline a
    /// timeout, as any call, else `Refused(Unsupported)`, which fails
    /// closed (slice 2's pattern).
    fn not_yet<T>(&mut self) -> Got<T> {
        self.answer(|_| Err(Outcome::Refused(Refusal::Unsupported)))
    }
}

impl Tickets for Items {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.answer(|me| me.ticket_of(key, depth, history))
    }

    fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
        self.answer(|me| {
            let n = number.get();
            let vars = project_vars(me, Some(n));
            let item: ByNumber = me.query(&of_item("", ""), &vars)?;
            me.what(item.item, n)
        })
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        let keys: Vec<TicketKey> = numbers.iter().map(|n| TicketKey::Number(*n)).collect();
        self.each(
            &keys,
            |count| of_items(count, ""),
            |me, node, n| me.what(node, n),
        )
        .into_iter()
        .zip(numbers)
        .map(|((_, got), n)| (*n, got))
        .collect()
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.answer(|me| me.settled(|me| me.list_of(filter, bound)))
    }

    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        self.each(
            keys,
            |count| several_question(count, false),
            |me, node, n| {
                let d: DigestNode = me.issue(node, n)?;
                me.digest(&d)
            },
        )
    }

    /// Each closed issue's merged changes are the pull requests of this
    /// project GitHub lists as closing it, nested in the same question, as
    /// `closed_since` reads them.
    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        self.each(
            keys,
            |count| several_question(count, true),
            |me, node, n| {
                let merged = node
                    .as_ref()
                    .map(|t| me.nested_closers(t, ChangeStates::Merged));
                let d: WithClosesNode = me.issue(node, n)?;
                let digest = me.digest(&d.digest)?;
                let open = digest.state == TicketState::Open;
                let mut with = WithCloser::new(digest);
                if !open {
                    with.closer = me.last_closer(d.closes)?;
                    with.merged = merged.transpose()?.unwrap_or_default();
                }
                Ok(with)
            },
        )
    }

    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        self.answer(|me| {
            let n = number(key)?;
            if history_fields(only, window).is_none() {
                // GitHub keeps no event of these kinds: the issue's read
                // alone says whether it is there.
                let vars = project_vars(me, Some(n));
                let item: ByNumber = me.query(&of_item("", ""), &vars)?;
                let _: issue_reads::Head = me.issue(item.item, n)?;
                return Ok(Took::default());
            }
            me.history_of(n, only, window, None)
        })
    }

    /// Where ticket and blueprint are one item, a ticket has no notes of
    /// its own: its comments are the blueprint's. The issue is read, so a
    /// ticket that is not there is `NotFound`.
    fn notes(&mut self, key: &TicketKey, _window: Window) -> Got<Took<Comment>> {
        self.answer(|me| {
            let n = number(key)?;
            let vars = project_vars(me, Some(n));
            let item: ByNumber = me.query(&of_item("", ""), &vars)?;
            let _: issue_reads::Head = me.issue(item.item, n)?;
            Ok(Took::default())
        })
    }

    fn note_edits(&mut self, _id: &CommentId, _bound: Bound) -> Got<Whole<Edit>> {
        self.not_yet()
    }

    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
        self.answer(|me| {
            let node = me.parts_node(key, &blockers_fields())?;
            let page = node.blocked_by.ok_or(MALFORMED)?;
            let all = page
                .one_page()?
                .iter()
                .map(|b| me.blocker(b))
                .collect::<Got<Vec<_>>>()?;
            Ok(Whole::new(all))
        })
    }

    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.answer(|me| {
            let node = me.parts_node(key, &parts_fields())?;
            let page = node.sub_issues.ok_or(MALFORMED)?;
            let all = page
                .one_page()?
                .iter()
                .map(|p| me.part(p))
                .collect::<Got<Vec<_>>>()?;
            Ok(Whole::new(all))
        })
    }

    /// The closed issues GitHub saw updated since `since`, newest first
    /// as it reads them (a close is an update), each with its nested
    /// closers; those closed before `since` are left out, the rest put in
    /// list order (`closed_since_of`).
    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        self.answer(|me| me.closed_since_of(filter, since, bound))
    }

    /// GitHub's search, its hits held to the words (`search::search_of`).
    /// Pages that move under it are read again once.
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        self.answer(|me| me.settled(|me| me.search_of(words, within, open, first)))
    }

    /// The account's login read, then REST's list of the issues it
    /// opened, newest first, page by page until one older than `since`
    /// (`filed_by`).
    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
        self.answer(|me| me.filed_by_of(by, since, bound))
    }

    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        self.answer(|me| me.find_marked_of(mark, kind, key, open))
    }

    /// The types of issue the project offers (`kinds`).
    fn kinds(&mut self) -> Got<Whole<Kind>> {
        self.answer(|me| me.kinds_of())
    }

    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        self.answer(|me| me.settled(|me| me.recent_of(filter, first)))
    }

    /// Its `ClosedTicket`s carry the merged changes that closed them, the
    /// code host's reads (slice 4): not built yet.
    fn recently_closed(&mut self, _first: NonZeroU32) -> Got<Took<ClosedTicket>> {
        self.not_yet()
    }

    fn count(&mut self, filter: &Filter) -> Got<u64> {
        self.answer(|me| me.count_of(filter))
    }

    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        self.answer(|me| me.marks_of(bound))
    }

    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        self.answer(|me| me.targets_of(bound))
    }

    fn members(&mut self, target: &TargetId, bound: Bound) -> Got<Whole<TicketDigest>> {
        let filter = Filter {
            target: Some(target.clone()),
            ..Filter::default()
        };
        self.answer(|me| me.settled(|me| me.list_of(&filter, bound)))
    }

    fn changed(&mut self, _since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.not_yet()
    }

    /// The issues GitHub last saw change since the cursor (`deltas`).
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.answer(|me| me.ticket_delta(from, bound))
    }

    /// GitHub's page for a new issue of the project, with the title and
    /// text filled in. A link too long for a `WebLink` leaves the text
    /// out, then the title.
    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        let page = format!("{}/issues/new", self.web());
        [
            format!("{page}?title={}&body={}", encoded(title), encoded(text)),
            format!("{page}?title={}", encoded(title)),
            page,
        ]
        .into_iter()
        .find_map(|l| WebLink::new(l).ok())
        .unwrap_or_else(|| WebLink::new(WEB).expect("GitHub's own page is a link"))
    }
}

/// GitHub's web root.
const WEB: &str = issue_reads::WEB;

impl Items {
    /// The project's page on GitHub's web.
    fn web(&self) -> String {
        format!("{WEB}/{}", self.project())
    }
}
