//! GitHub as the chat reads and writes it, as the chat's own App: its
//! installation token, the factory's open issues shaped into the queue's
//! view, and the queue rule's ranking handed to the factory by `tehas order
//! set` (`Orders`). No label of order is written or read here. No token is
//! put in a URL, a log line or an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use factory_api::OrderShow;
use github_client::app::{App, Scope, epoch_of};
use github_client::{Bytes, Client, Method, parse};
pub use github_client::{agent_scope, split_repo};
use queue::blocked::{Held, Marker, held_by, last_marker, links};
use queue::pull::{self, Mark};
use queue::ticket::{self, Hold};
use queue::{Epic, Item, Order, Overlap, Picked, State, Unnamed, View};
use serde_json::{Value, json};

use crate::tickets::{LabelEvent, Read};
use workshop_auth as auth;

use queue::ticket::label::{self, BLOCKED, EPIC, PLANNING, READY, REFRESHING, RUNNING};

const AGENT: &str = "tehas-industry-workshop";
/// The dispatcher reads the newest marker among an issue's last 100
/// comments, so the same 100 are read here, with when each was made for the
/// hold comments. The last 100 label events say who set each label and when.
/// The first 50 "blocked by" links, each with its state and repository, are
/// what the dispatcher's `links_ok` holds on; an issue with more reads as
/// cut short, and is held. With them, 50 issues a page asks for about 30,000
/// nodes, well under GitHub's limit of 500,000.
/// The issue's address and author and each comment's address are what a
/// ticket page's first paint takes from this read for its logbook, as
/// [`ISSUE_QUERY`] names them. The labels of the pull requests that close
/// each issue are read apart ([`PULL_LABELS_QUERY`]) and put on them, so the
/// issues read the same as when they came in this read. Each issue's update
/// time and type cost nothing more, and tell the fields pass whether its own
/// last read still holds (`fields::still`).
const ISSUES_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename number title state url body createdAt updatedAt author { login }
        issueType { name }
        milestone { number title state dueOn }
        labels(first: 50) { nodes { name } }
        subIssues(first: 50) { nodes { number } }
        blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }
        comments(last: 100) { nodes { createdAt url author { login } editor { login } body } }
        timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT]) { nodes { __typename
          ... on LabeledEvent { createdAt actor { login } label { name } }
          ... on UnlabeledEvent { createdAt actor { login } label { name } } } }
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { id number headRefName } }
      } } } }";

/// The labels of the repository's open pull requests, by id, for the pull
/// requests that close an issue of [`ISSUES_QUERY`]. Asked apart: under
/// each of 50 issues, five pull requests' 50 labels were half of what a page
/// of the issues cost, and one page of these costs a point.
const PULL_LABELS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    pullRequests(first: 100, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { id labels(first: 50) { nodes { name } } }
    } } }";

/// The labels of pull requests by id, for one that closes an issue and was
/// not among the open ones read: one from another repository, or one that
/// closed between the two reads.
const NODE_LABELS_QUERY: &str = "query($ids: [ID!]!) {
  nodes(ids: $ids) { ... on PullRequest { id labels(first: 50) { nodes { name } } } } }";
/// How many pages of open pull requests the labels read takes. Past it the
/// issues are read with the labels nested.
const PULLS_PAGES_MAX: usize = 10;
/// The most ids GitHub takes in one `nodes(ids:)`.
pub const NODE_IDS_MAX: usize = 100;

/// [`ISSUES_QUERY`] with each closing pull request's labels nested in it, as
/// it once was: read when the labels cannot be read apart.
pub fn nested_issues_query() -> String {
    ISSUES_QUERY.replace(
        "{ id number headRefName }",
        "{ id number headRefName labels(first: 50) { nodes { name } } }",
    )
}

/// The `nodes` of an answer to [`NODE_LABELS_QUERY`], errors or not: GitHub
/// answers an id it cannot resolve with a null node and an error beside the
/// rest. None when the answer has no list of nodes.
pub fn answered_nodes(body: &[u8]) -> Option<Vec<Value>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    v["data"]["nodes"].as_array().cloned()
}

/// One issue for its ticket page: what the queue's read asks of each issue,
/// in the same shape so the same readers take it, with the issue's own text,
/// author and time, and each comment's address, for the logbook; and its
/// milestone, its pull requests and who closed it, for the progress line.
/// `refs` are the pull requests that name or are linked to it, which keep a
/// ticket from being withdrawn.
const ISSUE_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) { __typename number title state url createdAt closedAt body author { login }
      milestone { title }
      labels(first: 50) { nodes { name } }
      blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }
      comments(last: 100) { nodes { createdAt url author { login } editor { login } body } }
      closedByPullRequestsReferences(first: 5, includeClosedPrs: true) { nodes { number url state mergedAt mergedBy { login } } }
      timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT, CLOSED_EVENT]) { nodes { __typename
        ... on LabeledEvent { createdAt actor { login } label { name } }
        ... on UnlabeledEvent { createdAt actor { login } label { name } }
        ... on ClosedEvent { createdAt actor { login } } } }
      refs: timelineItems(last: 100, itemTypes: [CROSS_REFERENCED_EVENT, CONNECTED_EVENT]) { nodes { __typename
        ... on CrossReferencedEvent { source { __typename } } } }
    } } }";

/// The comments of one issue with what GitHub keeps of their edits, for a
/// ticket's debug output. The edits' `diff` is the body as that edit left
/// it.
const COMMENT_EDITS_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) {
      comments(last: 100) { nodes { databaseId body lastEditedAt editor { login }
        userContentEdits(last: 20) { nodes { editedAt editor { login } diff } } } }
    } } }";

/// The achievements read: the issues closed since `$since`, with what a card
/// needs and the merged pull requests that closed each. One query a factory,
/// paged, as `issues` is. GitHub can neither order issues by their close nor
/// filter on it: this asks for the closed issues updated since `$since`, the
/// newest update first. A close is an update, so every close in the window is
/// in the answer, and [`Github::closed_issues`] drops the issues updated in it
/// but closed before it. 25 issues a page is the node budget of this read:
/// 25 issues with 50 labels, 50 sub-issues and 2 pull requests apiece is
/// around 2600 nodes, where the queue's read asks 50 of a selection that
/// carries none of those three. A page is also capped by `ANSWER_MAX`, and a
/// repository whose bodies fill it is a failed read, not a partial one.
const CLOSED_QUERY: &str = "query($owner: String!, $name: String!, $since: DateTime!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 25, after: $after, states: CLOSED, orderBy: {field: UPDATED_AT, direction: DESC}, filterBy: {since: $since}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename number title state body closedAt stateReason
        labels(first: 50) { nodes { name } }
        subIssues(first: 50) { nodes { number } }
        closedByPullRequestsReferences(first: 2, includeClosedPrs: true) { nodes { number mergedAt additions deletions } }
      } } } }";

/// How many pages the closed issues query may be answered before the read
/// gives up. `hasNextPage` and `endCursor` come from the answer, so without a
/// ceiling an answer that repeats - a proxy replaying one page, a GitHub edge
/// holding a stale payload, a caller's own bug - keeps this loop asking, and
/// the task that runs it asks forever. 40 pages of 25 is 1000 closes, past
/// any eight-day window a factory has.
const CLOSED_PAGES_MAX: usize = 40;
/// The same ceiling on the queue's read, whose pages are smaller (50 issues,
/// none of them closed and none with a body this writes back): the window of
/// an open queue has no natural end, so only this side's count bounds it.
const ISSUES_PAGES_MAX: usize = 40;
/// How old the queue's last read of a repository's open issues may be for
/// the milestones' background pass to take the epics from it rather than ask
/// GitHub again (a person's press always reads them fresh): the floor
/// between syncs and a minute more, so a repository's open issues are read
/// once in it, not once for each. Any write this App makes to the
/// repository drops what was kept, so a pass never reads a state older than
/// its own writes.
const EPICS_REUSE: std::time::Duration = std::time::Duration::from_secs(180);
/// The name the queue's read of the open issues is kept and counted under.
pub const ISSUES_NAME: &str = "issues query";
/// How many of an issue's newest comments [`ISSUES_QUERY`] reads. An issue
/// with this many may have older ones the read did not see.
pub const COMMENTS_READ: usize = 100;

/// One page of a connection, as the answer gave it: its nodes, whether it
/// says there is another, and the cursor of that page.
struct Page {
    nodes: Vec<Value>,
    more: bool,
    cursor: Option<String>,
}

/// The nodes of a GraphQL connection, none when it is missing.
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// The labels of an issue or pull request node, by name.
pub fn labels_of(issue: &Value) -> BTreeSet<&str> {
    nodes(&issue["labels"])
        .filter_map(|l| l["name"].as_str())
        .collect()
}

/// The `#N` of a body's list items, in order.
fn list_items(body: &str) -> Vec<u64> {
    body.lines()
        .filter(|line| {
            let t = line.trim_start();
            if t.starts_with("- ") || t.starts_with("* ") {
                return true;
            }
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(". ")
        })
        .flat_map(|line| {
            line.split('#').skip(1).filter_map(|s| {
                let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
                s[..end].parse::<u64>().ok().filter(|n| *n > 0)
            })
        })
        .collect()
}

fn unique(numbers: Vec<u64>) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    numbers.into_iter().filter(|n| seen.insert(*n)).collect()
}

/// An epic's parts in order, by the rule the adapter's `chain` uses: its
/// sub-issues, else the numbers of its last blocked marker, else the `#N`
/// of its body's list items. As in `chain`, a marker by any account gives
/// the parts: this is the epic's shape, not a hold.
pub fn parts(epic: &Value) -> Vec<u64> {
    let sub: Vec<u64> = nodes(&epic["subIssues"])
        .filter_map(|n| n["number"].as_u64())
        .collect();
    if !sub.is_empty() {
        return unique(sub);
    }
    // A marker that does not read gives no parts, as none does: the list is
    // never cut to what reads.
    if let Marker::On(mark) = last_marker(epic, |_| true) {
        return unique(mark);
    }
    unique(list_items(epic["body"].as_str().unwrap_or("")))
}

/// The ids of the pull requests that close one of `issues`, as the queue's
/// read names them.
pub fn closing_pulls(issues: &[Value]) -> BTreeSet<String> {
    issues
        .iter()
        .flat_map(|i| nodes(&i["closedByPullRequestsReferences"]))
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .collect()
}

/// The `labels` of each pull request node among `pulls`, by its id. A node
/// GitHub gave as null, or without an id, is left out.
pub fn labels_by_id(pulls: &[Value]) -> BTreeMap<String, Value> {
    pulls
        .iter()
        .filter_map(|p| {
            let id = p["id"].as_str()?;
            Some((id.to_owned(), p["labels"].clone()))
        })
        .collect()
}

/// Puts on each pull request that closes one of `issues` its labels from
/// `labels`, by id. One whose labels were not read has none, as a pull
/// request without labels: it is in review all the same, and not stuck.
pub fn put_pull_labels(issues: &mut [Value], labels: &BTreeMap<String, Value>) {
    for i in issues {
        let Some(pulls) = i
            .pointer_mut("/closedByPullRequestsReferences/nodes")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for p in pulls {
            let found = p["id"]
                .as_str()
                .and_then(|id| labels.get(id))
                .filter(|l| l.is_object())
                .cloned()
                .unwrap_or_else(|| json!({"nodes": []}));
            if let Some(o) = p.as_object_mut() {
                o.insert("labels".to_owned(), found);
            }
        }
    }
}

/// The pull request of the issue's own cycle, when it is stuck by the title
/// rule. The labels decide, not the title, which lags until the next pass or
/// poll has written it.
fn stuck_pull(issue: &Value) -> Option<u64> {
    let number = issue["number"].as_u64()?;
    let labels = labels_of(issue);
    nodes(&issue["closedByPullRequestsReferences"])
        .filter(|p| pull::issue_of(p["headRefName"].as_str().unwrap_or("")) == Some(number))
        .find(|p| pull::mark(&labels, &labels_of(p)) == Mark::Halt)
        .and_then(|p| p["number"].as_u64())
}

/// Where one open issue stands for the queue. `repo` is the factory's
/// `owner/name`, which a link's blocker is named in; `reserved` is
/// `MW_RESERVED`; `open` the open issues, which a marker's blocker must be
/// among to hold; `markers` the accounts whose blocked marker tehas counts
/// (its allowed labellers and the millwright). `tehas:running` alone says
/// it runs: see [`state_live`] for the reading against the factory's cycles.
pub fn state(
    issue: &Value,
    repo: &str,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> State {
    state_live(issue, repo, reserved, open, markers, None)
}

/// The cycles a `factory_status` answer names, and when the health file
/// they come from was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    /// The issues its cycles name (`factory_api::mcp::cycle_issues`).
    pub issues: BTreeSet<u64>,
    /// Its `time`, in seconds since the epoch.
    pub at: i64,
}

/// How long before a status's `time` a `tehas:running` may have been put
/// on and its cycle still be missing from the status: one poll of the
/// dispatcher, which marks an issue before it starts the cycle.
pub const RUNNING_SLACK: i64 = 120;

impl Live {
    /// The live cycles of a `factory_status` answer, or none when it cannot
    /// say for every cycle or its `time` does not read: then the label
    /// decides.
    pub fn of(status: &Value) -> Option<Live> {
        let issues = factory_api::mcp::cycle_issues(status)?;
        let at = status["time"].as_str().and_then(epoch_of)?;
        Some(Live {
            issues,
            at: i64::try_from(at).ok()?,
        })
    }

    /// Whether `tehas:running` on `issue` belongs to a cycle: one the status
    /// names, or one that started too lately for the status to name it. A
    /// label whose adding is not among the events read counts as a cycle's.
    fn runs(&self, issue: &Value, number: u64) -> bool {
        if self.issues.contains(&number) {
            return true;
        }
        let added = label_events(issue)
            .into_iter()
            .filter(|e| e.added && e.label == RUNNING)
            .map(|e| e.at)
            .max();
        added.is_none_or(|t| t >= self.at - RUNNING_SLACK)
    }
}

/// [`state`], with `live` the factory's cycles now ([`Live::of`]). An
/// issue labelled `tehas:running` that no cycle names, and that was
/// labelled before the status was written, is read by its other labels, so
/// a label a finished cycle left behind does not keep a startable issue out
/// of the line (#1094). A cycle that started after the status was written
/// is in no list yet (tehas `host/docs/mcp-server.md`), so a label put on
/// since keeps the issue running. With `live` none the label decides, as
/// the status could not say.
pub fn state_live(
    issue: &Value,
    repo: &str,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
    live: Option<&Live>,
) -> State {
    let number = issue["number"].as_u64().unwrap_or(0);
    let labels = labels_of(issue);
    let in_review = nodes(&issue["closedByPullRequestsReferences"])
        .next()
        .is_some();
    if let Some(pull) = stuck_pull(issue) {
        return State::Stuck(pull);
    }
    // A reservation is a person's choice and says more than the pull
    // request does, so it wins.
    if reserved.contains(&number) {
        return State::Held;
    }
    if in_review {
        return State::InReview;
    }
    if labels.contains(RUNNING) && live.is_none_or(|l| l.runs(issue, number)) {
        return State::Running;
    }
    if labels.contains(PLANNING) {
        return State::Planning;
    }
    // Industry's cross-project hold, which moved here with the factory's
    // improvement loop: such a finding is held as one in review is, never
    // marked to start.
    if ticket::industry::held(|l| labels.contains(l)) {
        return State::Held;
    }
    // As the dispatcher reads it, links before the label: a link to an open
    // issue holds whatever the labels (`links_ok`). A link the queue cannot
    // name still holds.
    let (mut on, link_unnamed) = links(issue, repo).split();
    // The label holds, and only a marker tehas counts says on what. Without
    // one, tehas holds the issue all the same.
    let mut marker_says = None;
    if labels.contains(BLOCKED) {
        match held_by(issue, markers) {
            Held::Unnamed(why) => marker_says = Some(State::Unnamed(why)),
            // tehas holds it, and it waits on a person to mend the marker,
            // not on other issues.
            Held::Unreadable => marker_says = Some(State::Unreadable),
            Held::On(by) => on.extend(by.into_iter().filter(|b| open.contains(b))),
        }
    }
    on.sort_unstable();
    on.dedup();
    // What is named comes first, so a person sees the issues to close.
    if !on.is_empty() {
        return State::Waits(on);
    }
    if link_unnamed {
        return State::Unnamed(Unnamed::Linked);
    }
    if let Some(held) = marker_says {
        return held;
    }
    if label::starts(|l| labels.contains(l)) {
        State::CanStart
    } else {
        State::NeedsApproval
    }
}

fn title(issue: &Value) -> String {
    issue["title"].as_str().unwrap_or("").to_owned()
}

/// Whether a node has sub-issues in the read: one shape of an epic, the one
/// the chain reads its parts from. `is_epic` asks it beside the label.
pub fn has_sub_issues(issue: &Value) -> bool {
    nodes(&issue["subIssues"]).next().is_some()
}

/// How many label events the issues query reads of each issue: a timeline
/// with this many may be cut, so an older event can be missing from it.
const TIMELINE_LAST: usize = 100;

/// What the read of `issue` says of its `epic` label, for
/// [`queue::epic::to_label`]. A read without a timeline is not whole.
pub fn epic_read(issue: &Value) -> queue::epic::Read<'_> {
    let timeline = issue["timelineItems"]["nodes"].as_array();
    let events = timeline.map_or(0, |t| {
        t.iter()
            .filter(|e| e["label"]["name"].as_str() == Some(EPIC))
            .count()
    });
    queue::epic::Read {
        title: issue["title"].as_str().unwrap_or(""),
        labelled: labels_of(issue).contains(EPIC),
        events,
        whole: timeline.is_some_and(|t| t.len() < TIMELINE_LAST),
    }
}

/// Whether industry writes `epic` on this open issue now.
pub fn epic_to_label(issue: &Value) -> bool {
    let is_issue = issue["__typename"].as_str().is_none_or(|t| t == "Issue");
    let is_open = issue["state"].as_str().is_none_or(|s| s == "OPEN");
    is_issue && is_open && queue::epic::to_label(&epic_read(issue))
}

/// Whether an issue is an epic: sub-issues, the label `epic`, or a title
/// that industry labels `epic` on this sync. The one rule behind the chain:
/// the queue's `view` and the achievements panel both ask it, so the same
/// ticket cannot read as an epic to one and as two loose items to the other.
/// An issue being labelled is an epic already, so none of its parts starts
/// on its own in the sync that writes the label.
pub fn is_epic(issue: &Value) -> bool {
    has_sub_issues(issue) || labels_of(issue).contains(EPIC) || epic_to_label(issue)
}

/// The queue's view of a factory's open issues. An epic is an open issue
/// with sub-issues or the label `epic`; a part of an open epic is in that
/// epic (the lowest numbered, when two name it); every other open issue is
/// loose. Pull requests are left out. Each state is read by [`state`].
pub fn view(
    issues: &[Value],
    repo: &str,
    reserved: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> View {
    view_live(issues, repo, reserved, markers, None)
}

/// [`view`], each state read by [`state_live`] against `live`.
pub fn view_live(
    issues: &[Value],
    repo: &str,
    reserved: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
    live: Option<&Live>,
) -> View {
    let mut by_number: BTreeMap<u64, &Value> = BTreeMap::new();
    for i in issues {
        let is_issue = i["__typename"].as_str().is_none_or(|t| t == "Issue");
        let is_open = i["state"].as_str().is_none_or(|s| s == "OPEN");
        if let Some(n) = i["number"].as_u64()
            && is_issue
            && is_open
        {
            by_number.insert(n, i);
        }
    }
    let open: BTreeSet<u64> = by_number.keys().copied().collect();
    let epic_numbers: BTreeSet<u64> = by_number
        .iter()
        .filter(|(_, i)| is_epic(i))
        .map(|(n, _)| *n)
        .collect();

    let item = |n: u64| Item {
        issue: n,
        title: title(by_number[&n]),
        state: state_live(by_number[&n], repo, reserved, &open, markers, live),
    };
    let mut placed = BTreeSet::new();
    let mut epics = BTreeMap::new();
    for &e in &epic_numbers {
        let parts = parts(by_number[&e])
            .into_iter()
            .filter(|p| open.contains(p) && !epic_numbers.contains(p) && placed.insert(*p))
            .map(item)
            .collect();
        epics.insert(
            e,
            Epic {
                epic: e,
                title: title(by_number[&e]),
                parts,
            },
        );
    }
    let loose = open
        .iter()
        .filter(|n| !epic_numbers.contains(n) && !placed.contains(n))
        .map(|&n| (n, item(n)))
        .collect();
    let releases = by_number
        .iter()
        .filter_map(|(&n, i)| Some((n, release(i)?)))
        .collect();
    let working = by_number
        .iter()
        .filter(|(_, i)| cycle_works(i))
        .map(|(&n, _)| n)
        .collect();
    let refreshing = by_number
        .iter()
        .filter_map(|(&n, i)| {
            let pr = nodes(&i["closedByPullRequestsReferences"])
                .find(|p| labels_of(p).contains(REFRESHING))?;
            Some((n, pr["number"].as_u64()?))
        })
        .collect();
    View {
        epics,
        loose,
        releases,
        working,
        refreshing,
    }
}

/// Puts on `view` each issue whose open pull request is among `asked`, the
/// pull requests industry asked a refresh of and the factory took
/// (`wire::refreshes::Ask::pending`), so the overlap hold counts it as
/// running (#824).
pub fn refreshes_asked(view: &mut View, issues: &[Value], asked: &BTreeSet<u64>) {
    for i in issues {
        let Some(n) = i["number"].as_u64() else {
            continue;
        };
        if let Some(pr) = nodes(&i["closedByPullRequestsReferences"])
            .filter_map(|p| p["number"].as_u64())
            .find(|pr| asked.contains(pr))
        {
            view.refreshing.entry(n).or_insert(pr);
        }
    }
}

/// Whether a cycle works on the issue now, as its labels and its open pull
/// requests' say ([`Mark::Wip`]): for the overlap hold, which `state` alone
/// misses on an issue in review.
fn cycle_works(issue: &Value) -> bool {
    let labels = labels_of(issue);
    labels.contains(RUNNING)
        || nodes(&issue["closedByPullRequestsReferences"])
            .any(|p| pull::mark(&labels, &labels_of(p)) == Mark::Wip)
}

/// The version of the open industry milestone an issue is in. Any other
/// milestone, and a closed one, counts as none, so a project's own
/// milestones never move its queue.
fn release(issue: &Value) -> Option<queue::milestone::Version> {
    let m = &issue["milestone"];
    if m["state"].as_str() != Some("OPEN") {
        return None;
    }
    queue::milestone::parse_title(m["title"].as_str()?).map(|(v, _)| v)
}

/// Each open issue's release as the queue ranks it, by who keeps the
/// factory's milestones: none for a factory without releases; the version
/// of an open industry milestone when industry keeps them ([`view`] reads
/// it so); and the rank of an open milestone a person keeps by hand
/// (`queue::milestone::hand_rank`).
pub fn releases(
    issues: &[Value],
    mode: settings::Milestones,
) -> BTreeMap<u64, queue::milestone::Version> {
    issues
        .iter()
        .filter(|i| i["__typename"].as_str().is_none_or(|t| t == "Issue"))
        .filter(|i| i["state"].as_str().is_none_or(|s| s == "OPEN"))
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let v = match mode {
                settings::Milestones::None => None,
                settings::Milestones::Industry => release(i),
                settings::Milestones::Hand => hand_release(i),
            }?;
            Some((n, v))
        })
        .collect()
}

/// The rank of the open milestone an issue is in, when a person keeps the
/// milestones by hand. A closed one counts as none.
fn hand_release(issue: &Value) -> Option<queue::milestone::Version> {
    let m = &issue["milestone"];
    if m["state"].as_str() != Some("OPEN") {
        return None;
    }
    let due = m["dueOn"]
        .as_str()
        .and_then(epoch_of)
        .and_then(|t| i64::try_from(t).ok());
    Some(queue::milestone::hand_rank(
        m["title"].as_str()?,
        due,
        m["number"].as_u64()?,
    ))
}

/// A GitHub time of a node's `createdAt`, in seconds since the epoch.
pub fn created(v: &Value) -> Option<i64> {
    v["createdAt"]
        .as_str()
        .and_then(epoch_of)
        .and_then(|t| i64::try_from(t).ok())
}

/// An issue's label events, as its timeline gives them. An event that does
/// not read (no time, no label) is left out.
pub fn label_events(issue: &Value) -> Vec<LabelEvent> {
    nodes(&issue["timelineItems"])
        .filter_map(|e| {
            let added = match e["__typename"].as_str()? {
                "LabeledEvent" => true,
                "UnlabeledEvent" => false,
                _ => return None,
            };
            Some(LabelEvent {
                at: created(e)?,
                label: e["label"]["name"].as_str()?.to_owned(),
                added,
                actor: e["actor"]["login"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// An issue's live hold and when its comment was posted: its hold comments,
/// as `queue::ticket::hold_live` reads them, against the newest
/// `tehas:ready` added in `events`. A hold comment someone other than its
/// author edited holds nothing, as a blocked marker edited by another
/// account does not.
pub fn hold_of(issue: &Value, events: &[LabelEvent]) -> Option<(Hold, i64)> {
    let comments: Vec<(u64, &str, &str)> = nodes(&issue["comments"])
        .filter(|c| c["editor"].is_null() || c["editor"]["login"] == c["author"]["login"])
        .filter_map(|c| {
            let at = u64::try_from(created(c)?).ok()?;
            Some((at, c["author"]["login"].as_str()?, c["body"].as_str()?))
        })
        .collect();
    let ready_at = events
        .iter()
        .filter(|e| e.added && e.label == READY)
        .map(|e| e.at)
        .max()
        .and_then(|t| u64::try_from(t).ok());
    let hold = ticket::hold_live(&comments, ready_at)?;
    let posted = comments
        .iter()
        .filter(|(_, author, body)| *author == hold.by && ticket::is_hold_comment(body))
        .map(|(at, _, _)| *at)
        .max()
        .and_then(|t| i64::try_from(t).ok())?;
    Some((hold, posted))
}

/// What a sync reads of each open issue for a managed factory's ticket
/// state: its labels, label events, live hold, and what it waits on as
/// `view` says.
pub fn ticket_reads(issues: &[Value], view: &View) -> Vec<Read> {
    issues
        .iter()
        .filter(|i| i["__typename"].as_str().is_none_or(|t| t == "Issue"))
        .filter(|i| i["state"].as_str().is_none_or(|s| s == "OPEN"))
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let events = label_events(i);
            let hold = hold_of(i, &events);
            let waits = match view.state(n) {
                Some(State::Waits(on)) => on.clone(),
                _ => Vec::new(),
            };
            let unnamed = crate::ticket_chat::unnamed_of(view, n);
            let labels = labels_of(i).into_iter().map(str::to_owned).collect();
            Some(Read::new(n, labels, events, waits, unnamed, hold))
        })
        .collect()
}

/// The `owner/name` of a GitHub remote, as `git remote get-url` prints it:
/// `https://github.com/owner/name(.git)` or `git@github.com:owner/name(.git)`.
/// None for any other remote.
pub fn repo_of_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    split_repo(path).ok().map(|_| path.to_owned())
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, of seconds since the epoch: the
/// form `since` takes, and the form [`epoch_of`] reads back. The two are
/// each other's inverse, so a change to the shape is made in both. None for a
/// second no UTC date names - a negative window, or a clock past the last
/// year chrono can stamp.
fn github_stamp(seconds: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(seconds, 0).map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// What a token for the wizard may do: read the code, the issues and the
/// repository's metadata, and nothing else.
pub fn wizard_permissions() -> BTreeMap<String, String> {
    [
        ("contents", "read"),
        ("issues", "read"),
        ("metadata", "read"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// GitHub as the one App of the industry.
pub struct Gh {
    client: Client,
}

// The client leaves out the key and the token, so a log line of a Gh holds
// neither (rule 5).
impl fmt::Debug for Gh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gh").field("client", &self.client).finish()
    }
}

impl Gh {
    pub fn new(app: App) -> Gh {
        Gh::of(Client::new(AGENT, app))
    }

    fn of(client: Client) -> Gh {
        Gh { client }
    }

    /// What the client keeps of `name` and `part` on `repo`, younger than
    /// `max_age` and read since this App last wrote to the repository.
    pub(crate) fn kept(
        &self,
        repo: &str,
        name: &str,
        part: &str,
        max_age: std::time::Duration,
    ) -> Option<github_client::cache::Kept> {
        self.client.kept(repo, name, part, max_age)
    }

    /// Keeps `value`, read of `name` and `part` on `repo` from `at` under
    /// `generation`.
    pub(crate) fn keep(
        &self,
        repo: &str,
        name: &str,
        part: &str,
        generation: u64,
        at: std::time::Instant,
        value: Value,
    ) {
        self.client.keep(repo, name, part, generation, at, value);
    }

    /// Counts a kept read of `name` this App used.
    pub(crate) fn served(&self, repo: &str, name: &str) {
        self.client.served(repo, name);
    }

    /// `repo`'s generation, which each write this App makes to it moves on.
    pub(crate) fn generation(&self, repo: &str) -> u64 {
        self.client.generation(repo)
    }

    /// One GraphQL query, served from what is kept while younger than
    /// `max_age` and nothing was written to `repo` since.
    pub(crate) async fn graphql_kept(
        &self,
        repo: &str,
        query: Value,
        name: &str,
        max_age: std::time::Duration,
    ) -> Result<std::sync::Arc<Value>, String> {
        self.client.graphql_kept(repo, query, name, max_age).await
    }

    /// The same App for a host LLM agent over `repos` (`owner/name`): its own
    /// reads and writes use the tokens of [`agent_scope`], never a wider one.
    pub fn as_agent(self, repos: &[String]) -> Gh {
        Gh::of(self.client.as_agent(repos))
    }

    /// The token of this `Gh`'s own work on `repo`: narrowed when it is an
    /// agent's, else the installation's whole.
    async fn act_token(&self, repo: &str) -> Result<String, String> {
        self.client.act_token(repo).await
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(self, api: &str) -> Gh {
        Gh::of(self.client.with_api(api))
    }

    /// A token of the App's installation on `repo`'s owner (`owner/name`),
    /// narrowed to `scope` when given. Kept per owner and scope until five
    /// minutes before it expires.
    pub async fn token_for(&self, repo: &str, scope: Option<&Scope>) -> Result<String, String> {
        self.client.token_for(repo, scope).await
    }

    /// The login the App acts under, `<slug>[bot]`.
    pub async fn login(&self) -> Result<String, String> {
        self.client.login().await
    }

    /// A token for the ticket wizard (spec `2026-11-06-ticket-wizard.md`,
    /// "Private repositories"): for `repo` alone, and able only to read. The
    /// App may write, so the token is narrowed where the key is: the wizard
    /// never holds the key. Gives the token, GitHub's `expires_at` and that
    /// time in seconds.
    pub async fn read_token(&self, repo: &str) -> Result<(String, String, u64), String> {
        let t = self
            .client
            .narrowed_token(repo, wizard_permissions())
            .await
            .map_err(|e| format!("the wizard's token for {repo}: {e}"))?;
        Ok((t.value, t.at, t.expires))
    }

    /// A person's user token for the `code` GitHub's sign-in gave, through
    /// the App's web flow at `web` (`https://github.com`). The secret goes in
    /// the body only, and no error names it or the code.
    pub async fn user_token(
        &self,
        web: &str,
        client_id: &str,
        client_secret: &str,
        code: &str,
    ) -> Result<String, String> {
        let url = format!("{}/login/oauth/access_token", web.trim_end_matches('/'));
        let body = json!({"client_id": client_id, "client_secret": client_secret, "code": code});
        let req = self
            .client
            .request(Method::POST, &url)
            .header("content-type", "application/json")
            .body(Bytes::from(body.to_string()).into())
            .map_err(|_| "the sign-in request could not be made".to_owned())?;
        let (status, answer) = self.client.send(req, "the sign-in").await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the sign-in"));
        }
        let v: Value = serde_json::from_slice(&answer)
            .map_err(|_| "GitHub's answer to the sign-in could not be read".to_owned())?;
        if let Some(e) = v["error"].as_str() {
            // GitHub's error is a code such as bad_verification_code.
            let e: String = e
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            return Err(format!("GitHub refused the sign-in: {e}"));
        }
        v["access_token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer to the sign-in has no token".to_owned())
    }

    /// The login of the person whose user token `token` is.
    pub async fn user_login(&self, token: &str) -> Result<String, String> {
        let url = format!("{}/user", self.client.api());
        let (status, body) = self.client.ask(Method::GET, &url, token, None).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to who signed in"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer of who signed in could not be read".to_owned())?;
        v["login"]
            .as_str()
            .filter(|l| queue::login::is_login(l))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer of who signed in has no login".to_owned())
    }

    /// Whether `login` may write to `repo`, as its collaborator permission
    /// says, read as the App: the millwright takes only such a person's
    /// comment as the answer to its ask (millwright's `facts.rs`).
    pub async fn can_write(&self, repo: &str, login: &str) -> Result<bool, String> {
        split_repo(repo)?;
        if !queue::login::is_login(login) {
            return Ok(false);
        }
        let token = self.act_token(repo).await?;
        let url = format!(
            "{}/repos/{repo}/collaborators/{login}/permission",
            self.client.api()
        );
        let (status, body) = self.client.ask(Method::GET, &url, &token, None).await?;
        match status {
            200 => {
                let v: Value = serde_json::from_slice(&body)
                    .map_err(|_| "GitHub's answer of a permission could not be read")?;
                Ok(matches!(v["permission"].as_str(), Some("admin" | "write")))
            }
            // Not a collaborator, or an account GitHub does not know.
            404 => Ok(false),
            s => Err(format!(
                "GitHub answered {s} to a collaborator's permission"
            )),
        }
    }

    /// One REST call as the person whose user token `token` is: the status
    /// and the JSON of the answer, `null` when it has none. `path` starts at
    /// `/repos/`, so the token is never in it. For the wizard's reads and
    /// writes, which GitHub shows as the person's own.
    pub async fn as_person(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        if !path.starts_with("/repos/") {
            return Err(format!("{path:?} is not a repository path"));
        }
        let url = format!("{}{path}", self.client.api());
        let (status, bytes) = self.client.ask(method, &url, token, body).await?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// One page of a GraphQL connection: the ask, its status, its JSON, the
    /// `nodes` of `repository`'s connection and its `pageInfo`. Every
    /// connection read of this module asks through here, so a page that is
    /// refused says so the same way whatever asked for it, and the ceiling on
    /// pages is a property of the reader rather than of the one call site that
    /// remembered to ask. `name` names the query in a reason; a reason never
    /// holds the request, so none of them can carry a token.
    async fn graphql_page(
        &self,
        token: &str,
        query: Value,
        name: &str,
        field: &str,
    ) -> Result<Page, String> {
        let url = format!("{}/graphql", self.client.api());
        let (status, body) = self
            .client
            .ask_named(name, Method::POST, &url, token, Some(query))
            .await
            .map_err(|e| format!("the {name}: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the {name}"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the {name} could not be read"))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("the {name} failed: {why}"));
        }
        let issues = &v["data"]["repository"][field];
        Ok(Page {
            // Moved out of the answer, not cloned out of a page kept alive
            // beside it: a page's bodies are the biggest thing the achievements
            // read holds, and a pass keeps them once.
            nodes: issues["nodes"]
                .as_array()
                .cloned()
                .ok_or_else(|| format!("the {name} gave no {field}"))?,
            more: issues["pageInfo"]["hasNextPage"].as_bool() == Some(true),
            // `endCursor` must be a string to be asked with again: a page that
            // says there is another and hands back `null`, or a number, names
            // no page this read can go to.
            cursor: match &issues["pageInfo"]["endCursor"] {
                Value::String(c) => Some(c.clone()),
                Value::Null => None,
                _ => return Err(format!("the {name} gave a cursor that is not text")),
            },
        })
    }

    /// The nodes of one connection, every page of it, bounded by `pages_max`;
    /// `unique` says whether an issue already read is asked for again. Both
    /// reads page from `hasNextPage`/`endCursor`, which the answer supplies,
    /// so without this an answer that repeats - a proxy replaying one page, a
    /// GitHub edge holding a stale payload, a caller's own bug - keeps the
    /// task that runs it asking forever. `pages_max` is this side's own count
    /// of pages, so the ceiling is a property of paging a connection here and
    /// not of whichever reader remembered to ask for it.
    pub(crate) async fn connection(
        &self,
        token: &str,
        query: impl Fn(Value) -> Value,
        name: &str,
        pages_max: usize,
        unique: bool,
    ) -> Result<Vec<Value>, String> {
        self.connection_of("issues", token, query, name, pages_max, unique)
            .await
    }

    /// [`Gh::connection`] of the repository's connection `field`.
    async fn connection_of(
        &self,
        field: &str,
        token: &str,
        query: impl Fn(Value) -> Value,
        name: &str,
        pages_max: usize,
        unique: bool,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        // The cursors already asked for, and the numbers already kept: an edge
        // can serve the same node twice, which a cursor guard does not catch.
        // Only the achievements read dedupes: it reads a bounded window and a
        // repeat there is a fault, while the queue's read is told to take what
        // it is given.
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut kept: BTreeSet<u64> = BTreeSet::new();
        let mut after = Value::Null;
        for pages in 1..=pages_max {
            let page = self.graphql_page(token, query(after), name, field).await?;
            out.extend(page.nodes.into_iter().filter(|n| {
                if !unique {
                    return true;
                }
                match n["number"].as_u64() {
                    // A node with no number is not one this read can name, so
                    // it is kept as it came rather than dropped for a field a
                    // card does not read.
                    None => true,
                    Some(number) => kept.insert(number),
                }
            }));
            if !page.more {
                return Ok(out);
            }
            // The cursor is asked for before the page bound is reported, so a
            // reason never says "too many pages" of a read stuck on one page.
            let next = match page.cursor {
                Some(c) if seen.insert(c.clone()) => c,
                Some(_) => return Err(format!("the {name} repeated its page")),
                None => return Err(format!("the {name} gave no next page")),
            };
            if pages == pages_max {
                return Err(format!("the {name} gave more than {pages_max} pages"));
            }
            after = Value::from(next);
        }
        unreachable!("the page bound returns")
    }

    /// One GraphQL request, its `data` as GitHub answered it: a read that is
    /// not one answer, or a mutation, which has no connection to page. `name`
    /// names it in a reason, which never holds the request.
    pub(crate) async fn graphql(
        &self,
        repo: &str,
        query: Value,
        name: &str,
    ) -> Result<Value, String> {
        self.client.graphql(repo, query, name).await
    }

    /// One GraphQL mutation, as [`Gh::graphql`], with a refusal for good
    /// told apart from a failure worth trying again.
    pub(crate) async fn mutation(
        &self,
        repo: &str,
        query: Value,
        name: &str,
    ) -> Result<Value, github_client::WriteFailure> {
        self.client.mutation(repo, query, name).await
    }

    /// The repository's open issues, every page: number, title, state,
    /// body, labels, sub-issues, the last 100 comments with their authors,
    /// and the open pull requests that close each.
    pub async fn issues(&self, repo: &str) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let at = std::time::Instant::now();
        let generation = self.client.generation(repo);
        let issues = self
            .connection(
                &token,
                |after| {
                    json!({
                        "query": ISSUES_QUERY,
                        "variables": {"owner": owner, "name": name, "after": after},
                    })
                },
                ISSUES_NAME,
                ISSUES_PAGES_MAX,
                false,
            )
            .await?;
        let issues = self.with_pull_labels(repo, &token, issues).await?;
        // What the other readers take from this read: the milestones' epics,
        // what the fields pass checks its own last read against, and what
        // each issue's markers name, which the fields read does not ask for.
        let epics = issues.iter().filter(|i| is_epic(i)).cloned().collect();
        self.client.keep(
            repo,
            ISSUES_NAME,
            "epics",
            generation,
            at,
            Value::Array(epics),
        );
        self.client.keep(
            repo,
            ISSUES_NAME,
            "fields",
            generation,
            at,
            crate::fields::digest(&issues),
        );
        self.client.keep(
            repo,
            ISSUES_NAME,
            crate::fields::NAMED_PART,
            generation,
            at,
            crate::fields::named(&issues),
        );
        Ok(issues)
    }

    /// `issues` with the labels of each pull request that closes one put on
    /// it, as [`ISSUES_QUERY`] once asked for them: the open pull requests'
    /// labels in one read, and any it did not give by their ids. Nothing is
    /// read when no pull request closes an issue. When that read cannot give
    /// every label (too many open pull requests, a request that fails, an id
    /// GitHub does not resolve), the issues are read again with the labels
    /// nested ([`nested_issues_query`]), as before: the sync is no worse off
    /// for the cheaper read.
    async fn with_pull_labels(
        &self,
        repo: &str,
        token: &str,
        mut issues: Vec<Value>,
    ) -> Result<Vec<Value>, String> {
        let wanted = closing_pulls(&issues);
        if wanted.is_empty() {
            return Ok(issues);
        }
        match self.pull_labels(repo, token, &wanted).await {
            Ok(labels) => {
                put_pull_labels(&mut issues, &labels);
                Ok(issues)
            }
            Err(why) => {
                eprintln!(
                    "industry-workshop: {repo}: the closing pull requests' labels are read nested this time: {why}"
                );
                let (owner, name) = split_repo(repo)?;
                let query = nested_issues_query();
                self.connection(
                    token,
                    |after| {
                        json!({
                            "query": query,
                            "variables": {"owner": owner, "name": name, "after": after},
                        })
                    },
                    "nested issues query",
                    ISSUES_PAGES_MAX,
                    false,
                )
                .await
            }
        }
    }

    /// The labels of every pull request in `wanted`, by id, or why not all
    /// could be read.
    async fn pull_labels(
        &self,
        repo: &str,
        token: &str,
        wanted: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let open = self
            .connection_of(
                "pullRequests",
                token,
                |after| {
                    json!({
                        "query": PULL_LABELS_QUERY,
                        "variables": {"owner": owner, "name": name, "after": after},
                    })
                },
                "pull request labels query",
                PULLS_PAGES_MAX,
                false,
            )
            .await?;
        let mut labels = labels_by_id(&open);
        let missing: Vec<String> = wanted
            .iter()
            .filter(|id| !labels.contains_key(*id))
            .cloned()
            .collect();
        let url = format!("{}/graphql", self.client.api());
        for ids in missing.chunks(NODE_IDS_MAX) {
            let query = json!({"query": NODE_LABELS_QUERY, "variables": {"ids": ids}});
            let (status, body) = self
                .client
                .ask_named(
                    "closing pull request labels query",
                    Method::POST,
                    &url,
                    token,
                    Some(query),
                )
                .await?;
            if status != 200 {
                return Err(format!(
                    "GitHub answered {status} to the closing pull request labels query"
                ));
            }
            let found = answered_nodes(&body)
                .ok_or("GitHub's answer to the closing pull request labels query has no nodes")?;
            labels.extend(labels_by_id(&found));
        }
        let unread = wanted.iter().filter(|id| !labels.contains_key(*id)).count();
        if unread > 0 {
            return Err(format!(
                "{unread} closing pull requests' labels could not be read"
            ));
        }
        Ok(labels)
    }

    /// The files each of `prs` changes, by pull request, for the start
    /// hold (#824): only those whose every changed file was read, up to
    /// [`FILES_MAX`]. A pull request left out may change anything.
    pub async fn pull_files(
        &self,
        repo: &str,
        prs: &BTreeSet<u64>,
    ) -> Result<BTreeMap<u64, Vec<String>>, String> {
        let Some(q) = files_query(repo, prs)? else {
            return Ok(BTreeMap::new());
        };
        let data = self
            .graphql(repo, q, "read of refreshed pull requests' files")
            .await?;
        Ok(pull_files(&data))
    }

    /// The epics among `repo`'s open issues: those of the last
    /// [`Gh::issues`] when it is younger than [`EPICS_REUSE`] and this App
    /// has written nothing to the repository since it began, else a read of
    /// their own.
    pub async fn open_epics(&self, repo: &str) -> Result<Vec<Value>, String> {
        if let Some(k) = self.client.kept(repo, ISSUES_NAME, "epics", EPICS_REUSE) {
            self.client.served(repo, ISSUES_NAME);
            return Ok(k.value.as_array().cloned().unwrap_or_default());
        }
        let issues = self.issues(repo).await?;
        Ok(issues.into_iter().filter(is_epic).collect())
    }

    /// The repository's issues closed since `since` (seconds since the
    /// epoch), every page: number, title, state, body, `closedAt`,
    /// `stateReason`, labels, sub-issues, and the merged pull requests that
    /// closed each with their additions and deletions. The achievements
    /// read, once a factory every `ACHIEVEMENTS_EVERY`. `since` is a signed
    /// second because that is the domain the window is worked out in; a second
    /// no UTC date names - a clock far past the epoch - is a failed read, not
    /// the widest query GitHub offers.
    pub async fn closed_issues(&self, repo: &str, since: i64) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        // Checked before the token is minted: a window no date names asks
        // nothing of GitHub at all.
        let start = since;
        let since = github_stamp(since).ok_or("the window's start is not a GitHub time")?;
        let token = self.act_token(repo).await?;
        let updated = self
            .connection(
                &token,
                |after| {
                    json!({
                        "query": CLOSED_QUERY,
                        "variables": {"owner": owner, "name": name, "since": since, "after": after},
                    })
                },
                "closed issues query",
                CLOSED_PAGES_MAX,
                true,
            )
            .await?;
        // The query reads updates, not closes: keep the issues closed in the
        // window. One with no close time it can read is dropped too, as one
        // closed before the window is.
        Ok(updated
            .into_iter()
            .filter(|i| {
                i["closedAt"]
                    .as_str()
                    .and_then(epoch_of)
                    .and_then(|t| i64::try_from(t).ok())
                    .is_some_and(|t| t >= start)
            })
            .collect())
    }

    /// Issue `n` of `repo` as the App reads it, in the shape of
    /// [`ISSUE_QUERY`]; None when the repository has no such issue (a pull
    /// request's number is none).
    pub async fn issue(&self, repo: &str, n: u64) -> Result<Option<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let number = i32::try_from(n).map_err(|_| format!("#{n} is out of range"))?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/graphql", self.client.api());
        let query = json!({
            "query": ISSUE_QUERY,
            "variables": {"owner": owner, "name": name, "number": number},
        });
        let (status, body) = self
            .client
            .ask_named("issue query", Method::POST, &url, &token, Some(query))
            .await
            .map_err(|e| format!("the issue query: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the issue query"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer to the issue query could not be read".to_owned())?;
        let issue = &v["data"]["repository"]["issue"];
        if issue.is_object() {
            return Ok(Some(issue.clone()));
        }
        // GitHub answers an issue it cannot find with a NOT_FOUND error and
        // a null issue; any other error is a failed read, not "no issue".
        let errors = v["errors"].as_array().cloned().unwrap_or_default();
        if errors.iter().all(|e| e["type"] == "NOT_FOUND") && v["data"]["repository"].is_object() {
            return Ok(None);
        }
        let why = errors
            .first()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("no issue in the answer");
        Err(format!("the issue query failed: {why}"))
    }

    /// The last 100 comments of issue `n` of `repo` with their edit
    /// history, as the App reads them: each one's `databaseId`, body,
    /// `lastEditedAt`, `editor` and its last 20 `userContentEdits`, oldest
    /// first. For a ticket's debug output (`crate::flow::edit_events`).
    pub async fn comment_edits(&self, repo: &str, n: u64) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let number = i32::try_from(n).map_err(|_| format!("#{n} is out of range"))?;
        let query = json!({
            "query": COMMENT_EDITS_QUERY,
            "variables": {"owner": owner, "name": name, "number": number},
        });
        let data = self.graphql(repo, query, "comment edits query").await?;
        data["repository"]["issue"]["comments"]["nodes"]
            .as_array()
            .cloned()
            .ok_or_else(|| "the comment edits query gave no comments".to_owned())
    }

    /// What one press on a ticket page writes to issue `n` of `repo`, as
    /// the person whose `token` it is: the comment first, then the labels.
    /// Returns the comment's address.
    pub async fn write_step(
        &self,
        repo: &str,
        n: u64,
        step: &ticket::Step,
        token: &str,
    ) -> Result<String, String> {
        split_repo(repo)?;
        let url = format!("{}/repos/{repo}/issues/{n}/comments", self.client.api());
        let (status, body) = self
            .client
            .ask(
                Method::POST,
                &url,
                token,
                Some(json!({"body": step.comment})),
            )
            .await?;
        if status != 201 {
            return Err(format!("GitHub answered {status} to the comment on #{n}"));
        }
        let comment = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v["html_url"].as_str().map(str::to_owned))
            .ok_or_else(|| format!("GitHub's answer to the comment on #{n} has no address"))?;
        for label in &step.remove {
            let url = format!(
                "{}/repos/{repo}/issues/{n}/labels/{}",
                self.client.api(),
                label.replace(':', "%3A")
            );
            let (status, _) = self.client.ask(Method::DELETE, &url, token, None).await?;
            // 404: the issue no longer has the label, which is the aim.
            if !matches!(status, 200 | 204 | 404) {
                return Err(format!(
                    "GitHub answered {status} to taking a label off #{n}"
                ));
            }
        }
        if !step.add.is_empty() {
            let url = format!("{}/repos/{repo}/issues/{n}/labels", self.client.api());
            let (status, _) = self
                .client
                .ask(Method::POST, &url, token, Some(json!({"labels": step.add})))
                .await?;
            if !matches!(status, 200 | 201) {
                return Err(format!("GitHub answered {status} to a label on #{n}"));
            }
        }
        if let Some(reason) = step.close {
            self.close_issue(repo, n, reason, token).await?;
        }
        Ok(comment)
    }

    /// Saves `tick` on the question comment of `repo` as the person whose
    /// `token` it is: the comment read afresh, and saved only while it still
    /// reads as the body the tick was made from, so a box ticked or an edit
    /// made meanwhile is never overwritten. The answer is the comment's
    /// address, or None when it changed or is gone.
    pub async fn save_tick(
        &self,
        repo: &str,
        tick: &ticket::Tick,
        token: &str,
    ) -> Result<Option<String>, String> {
        split_repo(repo)?;
        let url = format!(
            "{}/repos/{repo}/issues/comments/{}",
            self.client.api(),
            tick.comment
        );
        let (status, body) = self.client.ask(Method::GET, &url, token, None).await?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!("GitHub answered {status} to reading the question"));
        }
        let now = serde_json::from_slice::<Value>(&body)
            .map_err(|_| "GitHub's question does not read".to_owned())?;
        if now["body"].as_str() != Some(tick.before.as_str()) {
            return Ok(None);
        }
        let (status, body) = self
            .client
            .ask(
                Method::PATCH,
                &url,
                token,
                Some(json!({"body": tick.after})),
            )
            .await?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!(
                "GitHub answered {status} to the tick on the question"
            ));
        }
        serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v["html_url"].as_str().map(str::to_owned))
            .map(Some)
            .ok_or_else(|| "GitHub's answer to the tick has no address".to_owned())
    }

    /// Closes issue `n` of `repo` with `reason`, as the person whose `token`
    /// it is. A tracker that does not take "duplicate" as a reason closes it
    /// as not planned; the comment before it still names the ticket it
    /// duplicates.
    async fn close_issue(
        &self,
        repo: &str,
        n: u64,
        reason: ticket::Reason,
        token: &str,
    ) -> Result<(), String> {
        let url = format!("{}/repos/{repo}/issues/{n}", self.client.api());
        let close = |r: ticket::Reason| json!({"state": "closed", "state_reason": r.word()});
        let (mut status, _) = self
            .client
            .ask(Method::PATCH, &url, token, Some(close(reason)))
            .await?;
        if status == 422 && reason == ticket::Reason::Duplicate {
            (status, _) = self
                .client
                .ask(
                    Method::PATCH,
                    &url,
                    token,
                    Some(close(ticket::Reason::NotPlanned)),
                )
                .await?;
        }
        if status != 200 {
            return Err(format!("GitHub answered {status} to closing #{n}"));
        }
        Ok(())
    }

    /// Puts `label` on issue `n` of `repo`, as the App.
    pub async fn add_label(&self, repo: &str, n: u64, label: &str) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/repos/{repo}/issues/{n}/labels", self.client.api());
        let (status, _) = self
            .client
            .ask(Method::POST, &url, &token, Some(json!({"labels": [label]})))
            .await?;
        match status {
            200 | 201 => Ok(()),
            s => Err(format!("GitHub answered {s} to {label} on #{n}")),
        }
    }
}

/// GitHub's web flow, the sign-in's [`auth::SignIn`]: its authorize page,
/// and a code traded for the person's token and then their login, as the
/// App's client from the settings and the secrets.
pub struct GitHubSignIn {
    /// Where people sign in: `https://github.com`, or a test's fake.
    pub web: String,
    pub client_id: String,
    pub client_secret: String,
    /// The client that trades the code and asks who signed in.
    pub gh: Arc<Gh>,
}

impl auth::SignIn for GitHubSignIn {
    fn authorize_url(&self, site: &str, state: &str) -> String {
        format!(
            "{}/login/oauth/authorize?client_id={}&redirect_uri={}&state={state}&allow_signup=false",
            self.web.trim_end_matches('/'),
            auth::form(&self.client_id),
            auth::form(&auth::callback(site)),
        )
    }

    fn exchange<'a>(&'a self, code: &'a str) -> auth::Exchange<'a> {
        Box::pin(async move {
            let token = self
                .gh
                .user_token(&self.web, &self.client_id, &self.client_secret, code)
                .await?;
            let login = self.gh.user_login(&token).await?;
            Ok(auth::Person::new(login, token))
        })
    }
}

// The secret is left out (rule 5).
impl fmt::Debug for GitHubSignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubSignIn")
            .field("client_id", &self.client_id)
            .field("web", &self.web)
            .finish_non_exhaustive()
    }
}

/// `s` as one part of a URL path: anything but a letter, a digit or `-._~/`
/// is percent-encoded.
fn path_part(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Gh {
    /// Whether the branch `branch` (already a path part) holds a bump
    /// industry made: its head is one commit titled as the bump, on a parent
    /// the default branch holds. Anything else is a person's branch.
    async fn is_bump(
        &self,
        token: &str,
        repo: &str,
        default: &str,
        branch: &str,
        bump: &crate::milestones::Bump,
    ) -> Result<bool, String> {
        let head = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{branch}"),
                None,
                &[200],
                "the bump branch",
            )
            .await?;
        let sha = parse(&head, "branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let commit = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{sha}"),
                None,
                &[200],
                "the bump branch's commit",
            )
            .await?;
        let (message, parents) = parse(&commit, "commit", |v| {
            let message = v["message"].as_str()?.to_owned();
            let parents: Vec<String> = v["parents"]
                .as_array()?
                .iter()
                .filter_map(|p| p["sha"].as_str().map(str::to_owned))
                .collect();
            Some((message, parents))
        })?;
        let [parent] = parents.as_slice() else {
            return Ok(false);
        };
        if message.trim_end() != bump.title {
            return Ok(false);
        }
        let compared = self
            .client
            .call(
                token,
                Method::GET,
                &format!(
                    "/repos/{repo}/compare/{}...{}",
                    path_part(default),
                    path_part(parent)
                ),
                None,
                &[200],
                "the bump branch's parent",
            )
            .await?;
        let status = parse(&compared, "comparison", |v| {
            v["status"].as_str().map(str::to_owned)
        })?;
        // "identical" or "behind": the parent is the default branch's head or
        // one of its ancestors.
        Ok(matches!(status.as_str(), "identical" | "behind"))
    }
}

/// Every issue of one milestone, open and closed, with what the release
/// rules read of each: its state, why it closed, its type, its labels and
/// the open pull requests that would close it (`closedByPullRequestsReferences`
/// gives open ones only by default), as the queue reads one in review.
pub const MEMBERS_QUERY: &str = "query($owner: String!, $name: String!, $milestone: String!, $after: String) { repository(owner: $owner, name: $name) { issues(first: 100, after: $after, filterBy: {milestoneNumber: $milestone}) { pageInfo { hasNextPage endCursor } nodes { number title state stateReason issueType { name } labels(first: 50) { nodes { name } } closedByPullRequestsReferences(first: 5) { nodes { number } } } } } }";

/// The most pages of a milestone's issues one decision reads.
const MEMBERS_PAGES_MAX: usize = 10;

/// One node of [`MEMBERS_QUERY`]. A node whose number or state does not
/// read stops the read: a release is never decided on an issue it cannot
/// name.
fn member_of(n: &Value) -> Result<crate::milestones::InRelease, String> {
    let issue = n["number"]
        .as_u64()
        .ok_or("the milestone's issues query gave an issue with no number")?;
    let open = match n["state"].as_str() {
        Some("OPEN") => true,
        Some("CLOSED") => false,
        _ => {
            return Err(format!(
                "the milestone's issues query gave #{issue} no state"
            ));
        }
    };
    let title = n["title"].as_str().unwrap_or("").to_owned();
    let labels: BTreeSet<&str> = nodes(&n["labels"])
        .filter_map(|l| l["name"].as_str())
        .collect();
    Ok(crate::milestones::InRelease {
        issue,
        kind: crate::milestones::sort_of(n["issueType"]["name"].as_str(), &title),
        title,
        open,
        completed: !open && n["stateReason"].as_str() == Some("COMPLETED"),
        held: ticket::industry::held(|l| labels.contains(l)),
        open_pull: nodes(&n["closedByPullRequestsReferences"]).find_map(|p| p["number"].as_u64()),
    })
}

impl Gh {
    async fn as_token(&self, repo: &str, who: crate::milestones::As<'_>) -> Result<String, String> {
        match who {
            crate::milestones::As::App => self.act_token(repo).await,
            crate::milestones::As::Person(t) => Ok(t.to_owned()),
        }
    }
}

impl crate::milestones::Forge for Gh {
    async fn milestones(&self, repo: &str) -> Result<Vec<crate::milestones::Milestone>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/milestones?state=all"),
                "list of milestones",
            )
            .await?;
        Ok(items
            .iter()
            .filter_map(|m| {
                Some(crate::milestones::Milestone {
                    number: m["number"].as_u64()?,
                    title: m["title"].as_str()?.to_owned(),
                    open: m["state"].as_str()? == "open",
                    open_issues: m["open_issues"].as_u64().unwrap_or(0),
                    closed_issues: m["closed_issues"].as_u64().unwrap_or(0),
                    due: m["due_on"]
                        .as_str()
                        .and_then(epoch_of)
                        .and_then(|t| i64::try_from(t).ok()),
                })
            })
            .collect())
    }

    async fn tags(&self, repo: &str) -> Result<Vec<String>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(repo, &format!("/repos/{repo}/tags?"), "list of tags")
            .await?;
        Ok(items
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect())
    }

    async fn epics(&self, repo: &str) -> Result<Vec<crate::milestones::Epic>, String> {
        let issues = self.issues(repo).await?;
        Ok(epics_of(issues.into_iter().filter(is_epic)))
    }

    async fn recent_epics(&self, repo: &str) -> Result<Vec<crate::milestones::Epic>, String> {
        Ok(epics_of(self.open_epics(repo).await?.into_iter()))
    }

    async fn closed(
        &self,
        repo: &str,
        since: i64,
    ) -> Result<Vec<queue::milestone::Closed>, String> {
        split_repo(repo)?;
        let stamp = github_stamp(since).ok_or("the milestones' start is not a GitHub time")?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&since={stamp}"),
                "list of closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter_map(|i| {
                let labels: BTreeSet<&str> = i["labels"]
                    .as_array()
                    .map(|l| l.iter().filter_map(|l| l["name"].as_str()).collect())
                    .unwrap_or_default();
                Some(queue::milestone::Closed {
                    number: i["number"].as_u64()?,
                    title: i["title"].as_str().unwrap_or("").to_owned(),
                    issue_type: i["type"]["name"].as_str().map(str::to_owned),
                    completed: i["state_reason"].as_str() == Some("completed"),
                    is_epic: labels.contains(EPIC)
                        || i["sub_issues_summary"]["total"].as_u64().unwrap_or(0) > 0,
                    in_milestone: !i["milestone"].is_null(),
                    closed_at: i["closed_at"]
                        .as_str()
                        .and_then(epoch_of)
                        .and_then(|t| i64::try_from(t).ok())?,
                })
            })
            .collect())
    }

    async fn closed_in(&self, repo: &str, milestone: u64) -> Result<Vec<(u64, String)>, String> {
        Ok(self
            .closed_held(repo, milestone)
            .await?
            .into_iter()
            .map(|h| (h.issue, h.title))
            .collect())
    }

    async fn closed_held(
        &self,
        repo: &str,
        milestone: u64,
    ) -> Result<Vec<crate::milestones::Held>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&milestone={milestone}"),
                "list of a milestone's closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter(|i| i["state_reason"].as_str() == Some("completed"))
            .filter_map(|i| {
                let title = i["title"].as_str()?.to_owned();
                Some(crate::milestones::Held {
                    issue: i["number"].as_u64()?,
                    kind: crate::milestones::sort_of(i["type"]["name"].as_str(), &title),
                    title,
                })
            })
            .collect())
    }

    async fn make_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        title: &str,
    ) -> Result<u64, String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let body = self
            .client
            .call(
                &token,
                Method::POST,
                &format!("/repos/{repo}/milestones"),
                Some(json!({"title": title})),
                &[201],
                "a new milestone",
            )
            .await?;
        parse(&body, "new milestone", |v| v["number"].as_u64())
    }

    async fn edit_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        number: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let mut change = serde_json::Map::new();
        if let Some(t) = title {
            change.insert("title".into(), json!(t));
        }
        if let Some(o) = open {
            change.insert("state".into(), json!(if o { "open" } else { "closed" }));
        }
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/milestones/{number}"),
                Some(Value::Object(change)),
                &[200],
                &format!("a change of milestone {number}"),
            )
            .await
            .map(|_| ())
    }

    async fn set_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        issue: u64,
        milestone: u64,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/issues/{issue}"),
                Some(json!({"milestone": milestone})),
                &[200],
                &format!("the milestone of #{issue}"),
            )
            .await
            .map(|_| ())
    }

    async fn base(&self, repo: &str, paths: &[String]) -> Result<crate::milestones::Base, String> {
        use base64::Engine as _;
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let r = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}"),
                None,
                &[200],
                "the repository",
            )
            .await?;
        let branch = parse(&r, "repository", |v| {
            v["default_branch"].as_str().map(str::to_owned)
        })?;
        let head = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{}", path_part(&branch)),
                None,
                &[200],
                "the default branch",
            )
            .await?;
        let sha = parse(&head, "default branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let mut files = Vec::new();
        for p in paths {
            let answer = self
                .client
                .call(
                    &token,
                    Method::GET,
                    &format!("/repos/{repo}/contents/{}?ref={sha}", path_part(p)),
                    None,
                    &[200],
                    &format!("the file {p}"),
                )
                .await?;
            let b64 = parse(&answer, "file", |v| {
                v["content"].as_str().map(str::to_owned)
            })?;
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64.replace(['\n', '\r'], ""))
                .map_err(|_| format!("{p}: GitHub's content is not base64"))?;
            let text = String::from_utf8(raw).map_err(|_| format!("{p}: not UTF-8 text"))?;
            files.push((p.clone(), text));
        }
        Ok(crate::milestones::Base { branch, sha, files })
    }

    async fn open_bump(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        base: &crate::milestones::Base,
        bump: &crate::milestones::Bump,
    ) -> Result<crate::milestones::Opened, String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let token = token.as_str();
        let commit = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{}", base.sha),
                None,
                &[200],
                "the default branch's commit",
            )
            .await?;
        let tree = parse(&commit, "commit", |v| {
            v["tree"]["sha"].as_str().map(str::to_owned)
        })?;
        let entries: Vec<Value> = bump
            .files
            .iter()
            .map(|(path, text)| json!({"path": path, "mode": "100644", "type": "blob", "content": text}))
            .collect();
        let made = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/trees"),
                Some(json!({"base_tree": tree, "tree": entries})),
                &[201],
                "the bump's tree",
            )
            .await?;
        let new_tree = parse(&made, "tree", |v| v["sha"].as_str().map(str::to_owned))?;
        let made = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/commits"),
                Some(json!({"message": bump.title, "tree": new_tree, "parents": [base.sha]})),
                &[201],
                "the bump's commit",
            )
            .await?;
        let new_commit = parse(&made, "commit", |v| v["sha"].as_str().map(str::to_owned))?;
        let url = format!("{}/repos/{repo}/git/refs", self.client.api());
        let made = json!({"ref": format!("refs/heads/{}", bump.branch), "sha": new_commit});
        match self
            .client
            .ask(Method::POST, &url, token, Some(made))
            .await?
            .0
        {
            201 => {}
            // The branch is there: GitHub keeps the branch of a pull request
            // closed unmerged, so a press of the same version again finds it.
            // It is moved to the bump unless an open pull request uses it.
            422 => {
                let (owner, _) = split_repo(repo)?;
                let branch = path_part(&bump.branch);
                let open = self
                    .client
                    .call(
                        token,
                        Method::GET,
                        &format!("/repos/{repo}/pulls?state=open&head={owner}:{branch}"),
                        None,
                        &[200],
                        "the bump branch's pull requests",
                    )
                    .await?;
                let using = parse(&open, "list of pull requests", |v| {
                    v.as_array().map(|a| {
                        a.iter()
                            .filter_map(|p| p["number"].as_u64())
                            .collect::<Vec<_>>()
                    })
                })?;
                if let Some(n) = using.first() {
                    return Err(format!(
                        "the branch {} is in open pull request #{n}: merge or close it first",
                        bump.branch
                    ));
                }
                // Only a bump industry made is moved: a person's branch of
                // the same name is theirs, and moving it would lose their
                // work (AGENTS.md rule 2, fail closed).
                if !self
                    .is_bump(token, repo, &base.branch, &branch, bump)
                    .await?
                {
                    return Err(format!(
                        "the branch {} is there and is not a version bump industry made: \
                         rename or delete it first",
                        bump.branch
                    ));
                }
                self.client
                    .call(
                        token,
                        Method::PATCH,
                        &format!("/repos/{repo}/git/refs/heads/{branch}"),
                        Some(json!({"sha": new_commit, "force": true})),
                        &[200],
                        "the move of the bump's branch",
                    )
                    .await?;
            }
            s => return Err(format!("GitHub answered {s} to the bump's branch")),
        }
        let pr = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/pulls"),
                Some(json!({"title": bump.title, "head": bump.branch, "base": base.branch, "body": bump.body})),
                &[201],
                "the bump's pull request",
            )
            .await?;
        parse(&pr, "pull request", |v| {
            Some(crate::milestones::Opened {
                number: v["number"].as_u64()?,
                head: Some(new_commit.clone()),
                url: v["html_url"].as_str().map(str::to_owned),
            })
        })
    }

    async fn pull(&self, repo: &str, number: u64) -> Result<crate::milestones::Pull, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let body = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/pulls/{number}"),
                None,
                &[200],
                &format!("pull request #{number}"),
            )
            .await?;
        parse(&body, "pull request", |v| {
            Some(crate::milestones::Pull {
                open: v["state"].as_str()? == "open",
                merged: v["merged"].as_bool().unwrap_or(false),
                merge_sha: v["merge_commit_sha"].as_str().map(str::to_owned),
                merged_by: v["merged_by"]["login"].as_str().map(str::to_owned),
                head: v["head"]["sha"].as_str().map(str::to_owned),
                mergeable: v["mergeable"].as_bool(),
                mergeable_state: v["mergeable_state"].as_str().map(str::to_owned),
                url: v["html_url"].as_str().map(str::to_owned),
            })
        })
    }

    async fn close_pull(&self, repo: &str, number: u64) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/pulls/{number}"),
                Some(json!({"state": "closed"})),
                &[200],
                &format!("the close of pull request #{number}"),
            )
            .await
            .map(|_| ())
    }

    async fn members(
        &self,
        repo: &str,
        milestone: u64,
    ) -> Result<Vec<crate::milestones::InRelease>, String> {
        let (owner, name) = split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let number = milestone.to_string();
        let nodes = self
            .connection(
                &token,
                |after| {
                    json!({
                        "query": MEMBERS_QUERY,
                        "variables": {"owner": owner, "name": name, "milestone": number, "after": after},
                    })
                },
                "milestone's issues query",
                MEMBERS_PAGES_MAX,
                true,
            )
            .await?;
        nodes.iter().map(member_of).collect()
    }

    async fn merge(
        &self,
        token: &str,
        repo: &str,
        number: u64,
        head: &str,
    ) -> Result<crate::milestones::Merge, String> {
        use crate::milestones::Merge;
        split_repo(repo)?;
        // `sha` makes GitHub refuse a head moved since the gate read it.
        let url = format!("{}/repos/{repo}/pulls/{number}/merge", self.client.api());
        let (status, _) = self
            .client
            .ask(Method::PUT, &url, token, Some(json!({"sha": head})))
            .await?;
        Ok(match status {
            200 => Merge::Done,
            409 => Merge::Refused(crate::milestones::BUMP_CHANGED.to_owned()),
            405 => Merge::Refused("The version bump cannot be merged now.".to_owned()),
            403 | 404 => Merge::Refused("Your account cannot merge in this repository.".to_owned()),
            401 => return Err("GitHub answered 401 to the merge".to_owned()),
            s => return Err(format!("GitHub answered {s} to the merge")),
        })
    }

    async fn tag(&self, repo: &str, tag: &str, sha: &str) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/repos/{repo}/git/refs", self.client.api());
        let body = json!({"ref": format!("refs/tags/{tag}"), "sha": sha});
        let (status, _) = self
            .client
            .ask(Method::POST, &url, &token, Some(body))
            .await?;
        match status {
            201 => Ok(()),
            // There already: fine when it is on the same commit, as after a
            // restart between the tag and the store's write.
            422 => {
                let there = self
                    .client
                    .call(
                        &token,
                        Method::GET,
                        &format!("/repos/{repo}/git/ref/tags/{}", path_part(tag)),
                        None,
                        &[200],
                        &format!("the tag {tag}"),
                    )
                    .await?;
                let on = parse(&there, "tag", |v| {
                    v["object"]["sha"].as_str().map(str::to_owned)
                })?;
                if on == sha {
                    Ok(())
                } else {
                    Err(format!("the tag {tag} is already on another commit"))
                }
            }
            s => Err(format!("GitHub answered {s} to the tag {tag}")),
        }
    }
}

/// What one sync saw and changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub view: View,
    /// What starts next: the first `lanes - running` of the ranking.
    pub next: Vec<u64>,
    /// The rule's whole ranking, which the factory gets.
    pub ranked: Vec<u64>,
    /// What the overlap hold kept out of the ranking, and why.
    pub held: BTreeMap<u64, Overlap>,
    /// The issues left out of the ranking as stalled, each with the
    /// dispatcher's reason (`queue::stall`).
    pub skipped: BTreeMap<u64, String>,
    /// What this sync learnt of the issues the factory keeps refusing, for
    /// the next sync's [`Rules::stalls`].
    pub stalls: queue::stall::Stalls,
    /// Why the factory's decisions were not read, when they were not: then
    /// nothing is stalled.
    pub decisions_unread: Option<String>,
    /// Why the files of the pull requests being refreshed were not read,
    /// when they were not: their issues then count every path.
    pub files_unread: Option<String>,
    /// The start order the factory said it holds after this sync's `tehas
    /// order set`.
    pub order: OrderShow,
    /// The issues labelled `epic` on this sync, for their marked titles.
    pub labelled: Vec<u64>,
    /// Why each `epic` label this sync meant to write was not written.
    pub unlabelled: Vec<String>,
    /// What was read of each open ticket, for a managed factory's state.
    /// Empty for a factory whose tickets are kept by labels alone.
    pub tickets: Vec<Read>,
    /// The cycles the factory's status says are running.
    pub running: u32,
    /// Each open issue's creation, in seconds since the epoch.
    pub created: BTreeMap<u64, i64>,
    /// Each open issue as read, by number: a ticket page paints first from
    /// it, before it reads the issue again.
    pub open: BTreeMap<u64, Value>,
}

/// The factory's start order, as the workshop reaches it (the gate's
/// `factory order <p>`). A trait, so tests can stand in. The gate adds
/// `--only` and its own reason to every order it sends.
pub trait Orders: Send + Sync {
    /// The factory's `tehas api --json`, for whether it has `start-order`.
    fn api(&self) -> crate::ticket_chat::Fut<'_, factory_api::Api>;
    /// `tehas order set --issues <issues> --only`, with no expiry, and what
    /// the factory then holds. The factory keeps it on disk until it is
    /// replaced or cleared.
    fn set<'a>(&'a self, issues: &'a [u64]) -> crate::ticket_chat::Fut<'a, OrderShow>;
    /// `tehas order clear`, and what the factory then holds. Industry sends
    /// it when its own ranking has nothing to say, so the factory goes back
    /// to starting ready issues by its own rule.
    fn clear(&self) -> crate::ticket_chat::Fut<'_, OrderShow>;
}

/// What the queue of one factory is kept by.
#[derive(Clone, Copy)]
pub struct Rules<'a> {
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: &'a BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts.
    pub markers: &'a BTreeSet<String>,
    /// The workshop's App login when the factory's tickets are managed, none when
    /// they are kept by labels alone.
    pub managed: Option<&'a str>,
    /// The factory's start order, which gets the whole ranking.
    pub orders: &'a dyn Orders,
    /// The pull requests whose refresh industry asked for and the factory
    /// took, from `industry status --json`: an issue whose paths meet one is
    /// held out of the start order until the refresh is done (#824).
    pub refreshes: &'a BTreeSet<u64>,
    /// Who keeps the factory's milestones, which the queue ranks by
    /// ([`releases`]).
    pub milestones: settings::Milestones,
    /// What the last sync learnt of the issues the factory keeps refusing
    /// (`queue::stall`).
    pub stalls: &'a queue::stall::Stalls,
}

/// The epics among `issues`, as the milestones read them.
fn epics_of(issues: impl Iterator<Item = Value>) -> Vec<crate::milestones::Epic> {
    issues
        .filter_map(|i| {
            Some(crate::milestones::Epic {
                number: i["number"].as_u64()?,
                title: title(&i),
                milestone: i["milestone"]["number"].as_u64(),
                parts: parts(&i),
            })
        })
        .collect()
}

/// How many cycles the factory says are running, from `factory_status`.
/// An answer without a status, or of another repository, is refused, and
/// the start order is left as it is.
fn running(status: &Value, repo: &str) -> Result<u32, String> {
    let status = factory_api::mcp::Status::read(status)?;
    status.health()?;
    if let Some(r) = status.repo.as_deref()
        && !r.is_empty()
        && !r.eq_ignore_ascii_case(repo)
    {
        return Err(format!(
            "factory_status is of {r}, not {repo}: the MCP setting names another factory"
        ));
    }
    let building = status.queue.building.unwrap_or(0);
    Ok(u32::try_from((status.running() as u64).max(building)).unwrap_or(u32::MAX))
}

/// The most decisions one sync reads, the most `factory_decisions` gives.
const DECISIONS: u64 = 200;

/// The newest decision of each issue the factory's dispatcher logged, as
/// the stall rule reads it (`queue::stall`).
async fn decisions(mcp: &mcp::Client) -> Result<BTreeMap<u64, queue::stall::Decided>, String> {
    use factory_api::mcp::DecisionKind;
    use queue::stall::{Decided, Said};
    let answer = mcp
        .call("factory_decisions", json!({ "limit": DECISIONS }))
        .await
        .map_err(|e| format!("the factory's decisions could not be read: {e}"))?;
    let read = factory_api::mcp::Decisions::read(&answer)?;
    Ok(read
        .newest()
        .into_iter()
        .filter_map(|(n, d)| {
            let said = match d.decision {
                DecisionKind::Skip | DecisionKind::Hold => Said::Refused,
                DecisionKind::Wait => Said::Waits,
                _ => Said::Other,
            };
            let reason = d.reason.clone().unwrap_or_default();
            Some((
                n,
                Decided {
                    at: d.at()?,
                    said,
                    reason,
                },
            ))
        })
        .collect())
}

/// Why an issue is left out of the start order as stalled, in a clause for
/// the chat.
pub fn stalled_says(reason: &str) -> String {
    format!(
        "the factory refused it on {} syncs running while it was first and a lane was free: {reason}",
        queue::stall::SYNCS
    )
}

/// Why an issue is held for an overlap, in a clause for the chat.
pub fn overlap_says(o: &Overlap) -> String {
    if let Some(pr) = o.refresh {
        return format!(
            "it changes {} too, and a refresh of #{pr}, the pull request of #{}, is asked or running",
            o.shared.join(", "),
            o.with
        );
    }
    let what = if o.busy {
        "is in progress"
    } else {
        "goes first"
    };
    format!(
        "it changes {} too, and #{} {what}",
        o.shared.join(", "),
        o.with
    )
}

/// The paths each open issue's body names, for the overlap hold.
pub fn issue_paths(issues: &[Value]) -> BTreeMap<u64, Vec<String>> {
    issues
        .iter()
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let named = queue::paths::paths(i["body"].as_str().unwrap_or(""));
            (!named.is_empty()).then_some((n, named))
        })
        .collect()
}

/// The most changed files of one pull request the start hold reads. Past
/// it the pull request may change anything, as the refresh hold reads it
/// (`industry::reviews::FILES_MAX`).
pub const FILES_MAX: u64 = 100;

/// The query of the changed files of `prs`, one field each, or None when
/// there are none to read.
pub fn files_query(repo: &str, prs: &BTreeSet<u64>) -> Result<Option<Value>, String> {
    let (owner, name) = split_repo(repo)?;
    if prs.is_empty() {
        return Ok(None);
    }
    let fields: String = prs
        .iter()
        .map(|n| {
            format!(
                "    p{n}: pullRequest(number: {n}) {{ number files(first: {FILES_MAX}) {{ totalCount nodes {{ path }} }} }}\n"
            )
        })
        .collect();
    let text = format!(
        "query($owner: String!, $name: String!) {{\n  repository(owner: $owner, name: $name) {{\n{fields}  }}\n}}"
    );
    Ok(Some(
        json!({"query": text, "variables": {"owner": owner, "name": name}}),
    ))
}

/// The files of each pull request in GitHub's `data` for [`files_query`]
/// whose every changed file it gave. One with more, or with no count, is
/// left out: it may change anything.
pub fn pull_files(data: &Value) -> BTreeMap<u64, Vec<String>> {
    data["repository"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|p| {
            let n = p["number"].as_u64()?;
            let files: Vec<String> = nodes(&p["files"])
                .filter_map(|f| f["path"].as_str().map(str::to_owned))
                .collect();
            let total = p["files"]["totalCount"].as_u64()?;
            (total <= FILES_MAX && u64::try_from(files.len()).is_ok_and(|l| l == total))
                .then_some((n, files))
        })
        .collect()
}

/// Adds to `paths` the files of the pull request a refresh is asked for or
/// runs on ([`View::refreshing`]) as paths of its issue, so the start hold
/// meets what the refresh changes and not only what the issue's body names,
/// as the refresh hold and `industry-millwright overlap` read it (#824).
/// `files` are those read ([`pull_files`]): a pull request whose files were
/// not all read may change anything, so its issue counts every path an
/// issue names, and each issue that names one waits.
pub fn refresh_paths(
    paths: &mut BTreeMap<u64, Vec<String>>,
    view: &View,
    files: &BTreeMap<u64, Vec<String>>,
) {
    let every: Vec<String> = paths.values().flatten().cloned().collect();
    for (&issue, pr) in &view.refreshing {
        let more = files.get(pr).unwrap_or(&every);
        if more.is_empty() {
            continue;
        }
        let p = paths.entry(issue).or_default();
        p.extend(more.iter().cloned());
        p.sort();
        p.dedup();
    }
}

/// The reason the gate gives every order it sends, so a person reading
/// `tehas order` on the factory knows whose it is.
pub const ORDER_REASON: &str = "industry queue";

/// The issues to send as the start order: the ranking, cut to what tehas
/// takes. Empty when nothing ranks: with `--only` the factory then starts no
/// ready issue, so an issue held for an overlap still waits.
pub fn order_issues(picked: &Picked) -> Vec<u64> {
    picked
        .ranked
        .iter()
        .take(factory_api::ORDER_MAX)
        .copied()
        .collect()
}

/// Whether a number industry reserves is one tehas would start: it carries a
/// label tehas reads as ready, which is all tehas reads about it. `state`
/// answers Held before it looks at labels, so this is where the two facts
/// meet.
fn reserved_starts(issues: &[Value], reserved: &BTreeSet<u64>) -> bool {
    issues.iter().any(|i| {
        i["number"]
            .as_u64()
            .is_some_and(|n| reserved.contains(&n) && label::starts(|l| labels_of(i).contains(l)))
    })
}

/// Whether the queue has nothing to say about this factory's line. Issues held
/// for an overlap say "these wait", and the empty list with `--only` is what
/// keeps them waiting. Nothing ranked and nothing held is a different fact: the
/// queue has no opinion at all, while the factory counts issues as ready by its
/// own labels. An empty order with `--only` would then hold them indefinitely,
/// and tehas never reaches its epic rule for an issue the order holds, so a
/// readied epic is never handed to the millwright, no part of it ever becomes
/// startable, and the factory stays idle however long it waits. A reserved
/// number carrying a ready label says something too: industry keeps reserved
/// numbers out of its queue, tehas has no rule for them, and the order naming no
/// issue is the only thing holding such an issue back.
fn order_has_nothing_to_say(picked: &Picked, reserved_ready: bool) -> bool {
    picked.ranked.is_empty() && picked.held.is_empty() && !reserved_ready
}

/// Hands the ranking to a factory with `start-order`, and checks that the
/// factory holds what was sent. The order has no expiry, so it outlasts a
/// restart of the factory or of the workshop's host; each sync sends it
/// again, which the factory takes as no change when it is the same. With
/// nothing to say the sync clears the order instead, which is the only way a
/// factory holding ready issues on an old order starts them again. A failure
/// changes nothing more: the factory keeps the order it held.
async fn send_order(
    orders: &dyn Orders,
    picked: &Picked,
    reserved_ready: bool,
) -> Result<OrderShow, String> {
    let issues = order_issues(picked);
    if order_has_nothing_to_say(picked, reserved_ready) {
        let shown = orders
            .clear()
            .await
            .map_err(|e| format!("the start order could not be cleared: {e}"))?;
        if shown.order.state != factory_api::OrderState::None {
            return Err(format!(
                "the factory holds a start order after a clear: {:?}",
                shown.order
            ));
        }
        return Ok(shown);
    }
    let shown = orders
        .set(&issues)
        .await
        .map_err(|e| format!("the start order could not be set: {e}"))?;
    let asked = factory_api::OrderSet {
        issues,
        only: true,
        for_seconds: None,
        reason: Some(ORDER_REASON.to_owned()),
    };
    if !shown.holds(&asked) {
        return Err(format!(
            "the factory holds another start order than the one sent: {:?}",
            shown.order
        ));
    }
    Ok(shown)
}

/// Hands what the queue rule ranks for `order` to the factory, and puts
/// `epic` on each open issue whose title marks it an epic (`queue::epic`).
/// `factory_status` is read first: when it cannot be read, nothing changes.
/// The factory gets the whole ranking by `tehas order set --only`, so an
/// issue the rule holds back does not start. No label of order is written
/// or read.
pub async fn sync(
    gh: &Gh,
    mcp: &mcp::Client,
    repo: &str,
    order: &Order,
    rules: &Rules<'_>,
) -> Result<SyncReport, String> {
    let status = mcp
        .call("factory_status", json!({}))
        .await
        .map_err(|e| format!("the factory's status could not be read: {e}"))?;
    let running = running(&status, repo)?;
    let live = Live::of(&status);
    let (decided, decisions_unread) = match decisions(mcp).await {
        Ok(d) => (Some(d), None),
        Err(why) => (None, Some(why)),
    };
    let issues = gh.issues(repo).await?;
    let mut view = view_live(&issues, repo, rules.reserved, rules.markers, live.as_ref());
    view.releases = releases(&issues, rules.milestones);
    refreshes_asked(&mut view, &issues, rules.refreshes);
    // The label is for people: `view` already reads these issues as epics.
    // A write that fails is retried on the next sync and keeps nothing else
    // from being put in step.
    let mut labelled = Vec::new();
    let mut unlabelled = Vec::new();
    for n in issues
        .iter()
        .filter(|i| epic_to_label(i))
        .filter_map(|i| i["number"].as_u64())
    {
        match gh.add_label(repo, n, EPIC).await {
            Ok(()) => labelled.push(n),
            Err(why) => {
                // A spent rate limit refuses the rest too: say it once, and
                // the next sync labels them.
                let spent = github_client::limit::is_spent(&why);
                unlabelled.push(format!("#{n} could not be labelled {EPIC}: {why}"));
                if spent {
                    break;
                }
            }
        }
    }
    // An issue the stored order has not met yet still gets a place in it.
    let order = queue::reconcile(order, &view);
    let mut paths = issue_paths(&issues);
    let refreshed: BTreeSet<u64> = view.refreshing.values().copied().collect();
    let (files, files_unread) = match gh.pull_files(repo, &refreshed).await {
        Ok(f) => (f, None),
        Err(e) => (
            BTreeMap::new(),
            Some(format!(
                "the files of the pull requests being refreshed could not be read, so each counts as changing every path an issue names: {e}"
            )),
        ),
    };
    refresh_paths(&mut paths, &view, &files);
    let mut picked = queue::rank(&order, &view, rules.lanes, &paths, &rules.stalls.stalled());
    let stalls = rules.stalls.step(&queue::stall::Seen {
        decided,
        first: picked.ranked.first().copied(),
        free: running < rules.lanes,
        updated: issues
            .iter()
            .filter_map(|i| Some((i["number"].as_u64()?, i["updatedAt"].as_str()?.to_owned())))
            .collect(),
    });
    if stalls.stalled() != rules.stalls.stalled() {
        picked = queue::rank(&order, &view, rules.lanes, &paths, &stalls.stalled());
    }
    let shown = send_order(
        rules.orders,
        &picked,
        reserved_starts(&issues, rules.reserved),
    )
    .await?;
    let next = picked.first(rules.lanes, running);
    let tickets = match rules.managed {
        Some(_) => ticket_reads(&issues, &view),
        None => Vec::new(),
    };
    let created = issues
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, created(i)?)))
        .collect();
    let open = issues
        .into_iter()
        .filter_map(|i| Some((i["number"].as_u64()?, i)))
        .collect();
    Ok(SyncReport {
        view,
        next,
        ranked: picked.ranked,
        held: picked.held,
        skipped: picked.skipped,
        stalls,
        decisions_unread,
        files_unread,
        order: shown,
        labelled,
        unlabelled,
        tickets,
        running,
        created,
        open,
    })
}

/// `gh`'s configuration in `dir` (its `GH_CONFIG_DIR`) with `token`. The
/// pi process's `gh` reads it on each call, so a renewed token reaches it
/// without a restart. The files are mode 600 and replaced atomically, so
/// `gh` never reads half of one.
pub fn write_gh_config(dir: &Path, token: &str) -> io::Result<()> {
    // A token is one word; anything else could add lines to the file.
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the token is empty or not one word",
        ));
    }
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    // Version 1 tells gh the hosts file is in its current form. Without it
    // gh migrates the file, which needs the account's name, and an App's
    // installation token cannot give it.
    settings::write_atomic(&dir.join("config.yml"), b"version: \"1\"\n", 0o600)?;
    let hosts = format!("github.com:\n    oauth_token: {token}\n    git_protocol: https\n");
    settings::write_atomic(&dir.join("hosts.yml"), hosts.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the fields pass takes as a full window of comments is what the
    /// queue's read asks for.
    #[test]
    fn the_comment_window_is_the_one_the_read_asks_for() {
        let asked = format!("comments(last: {COMMENTS_READ})");
        assert!(ISSUES_QUERY.contains(&asked), "{asked}");
    }

    /// The window's start as `since` takes it, and the reading back of
    /// GitHub's own times: the two must be the same shape, and each is the
    /// inverse of the other. The strings themselves are fixed once by
    /// `epoch_of` above, so this test only asks that writing reads back and
    /// that a second no date names is refused.
    #[test]
    fn github_times_are_written_as_they_are_read() {
        for t in [0i64, 1_793_277_005, 1_793_683_200] {
            assert_eq!(
                epoch_of(&github_stamp(t).unwrap()),
                Some(u64::try_from(t).unwrap()),
                "{t}"
            );
        }
        // A clock past the last year chrono can name a date of this shape. A
        // window before the epoch is not refused here - it stamps a date, as
        // any second does - and is not what the reader is ever given: the pass
        // takes the clock as a `u64` of seconds since the epoch, so its window
        // is a signed second no earlier than the epoch minus the window.
        assert_eq!(github_stamp(i64::MAX), None);
    }
}
