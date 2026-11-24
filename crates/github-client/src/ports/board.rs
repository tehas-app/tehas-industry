//! The board on GitHub (I4 slice 9): `Board`, the joined reads, from
//! workshop-sync's queue read (its ISSUES, ISSUE, CLOSED and MEMBERS
//! questions and the open pull requests' labels read apart), rewritten
//! behind the port on slices 4 and 5's handle and mappings. workshop-sync
//! keeps its own reads until a later slice moves it here.
//!
//! On GitHub a ticket and its blueprint are one issue, so a work item is
//! read from one node: its digest, what stands beside it (assignees,
//! parts, blockers, mentions, close), its comments as the blueprint's,
//! and its history, all in the question of the list's page. Every list is
//! read in pages, oldest filed first, with a second alias of the same
//! list beside it (`keys`) that names each node's number, so a node GitHub
//! answers null, or with an error under it, fails that item alone with the
//! error's outcome; the others are answered. A list that moves between
//! pages (its total, an item twice) is read again once inside the
//! deadline, then `Unread(Inconsistent)`.
//!
//! Which failure fails what (the lead's ruling): a node not found,
//! malformed or past a bound fails its item alone; GitHub, the budget, the
//! deadline or the credential failing on any request, an item's extra
//! pages included, fails the read. A closing pull request of another
//! repository is left out on every path.
//!
//! The history: a window per kind (`BoardAsk::history_by_kind`, P3) is
//! asked as one timeline connection per kind in the same question, each
//! under its own alias, so asking kinds apart costs no request more; a
//! kind's window past what one page holds is read on by slice 5's
//! `history_of`, for that item alone.
//!
//! The changes that close an item, when asked: for the open changes, one
//! read of the project's open pull requests apart, each joined to the
//! issues it closes (workshop-sync's cheap read of the closing pull
//! requests' labels), and nothing read when no open issue is closed by
//! one. When that read cannot give every one (too many open pull requests,
//! a list that moved, a pull request that does not read), the list is
//! read again with each issue's closing pull requests nested in it, as
//! workshop-sync falls back. Other states, and a single item, are read
//! nested.
//!
//! `open_changes` is answered for a filter `CodeHost::changes` answers,
//! with each change's files, the blueprints it closes with their tickets,
//! and the open changes that close the same blueprints. Files and closing
//! blueprints asked are read inside the list's own pages, as 1.x's reviews
//! read did: pages of `PARTS_PAGE`, each change with its first files (one
//! past the ask's bound, at most `FILES_IN_LIST`) and its first
//! `CLOSING_IN_LIST` closing issues, their marks with them. A change whose page holds less than the whole of
//! a part (more files or closing issues than it gives) has that part read
//! apart, for that change alone: its files by REST (asked again with their
//! ETag), its blueprints by one question of several. A filter of numbers,
//! which is not read in pages, reads every change's parts apart. Files
//! from the page are not kept with an ETag: they come with the head they
//! belong to, and a GraphQL page has no ETag to ask again with. The
//! closing issues are asked twice on purpose: the digest's own count of
//! a hundred, by number, names what a change closes for every caller and
//! for siblings; the page's five carry what a blueprint is read with, and
//! are taken only where they are the digest's, told by the repository's
//! id. Pages with the parts that fail as a passing outage, an answer that
//! does not read (GitHub's resource limits, a part null with its error)
//! or a list that moved are read again light, as slice 9 read them: the
//! answer is never kept, as no `open_changes` answer is. The pages stop at
//! the same thousand changes as the light list's, forty of 25. Each
//! change's activity, when asked, is `CodeHost::activity`'s one question
//! of that change (slice 16), the newest up to a hundred; a wider window
//! is `Refused(Unsupported)` before any request, as `activity` answers it.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use tehas_ports::{
    At, Blueprint, BlueprintNo, Board, BoardAsk, Bound, ChangeAsk, ChangeDigest, ChangeFilter,
    ChangeItem, ChangeNo, ChangeState, ChangeStates, ChangedFile, Depth, Filter, Got, HappenedKind,
    OpenWork, Outcome, Ref, Refusal, RepoPath, Report, Reports, TargetId, Ticket, TicketDigest,
    TicketEvent, TicketKey, TicketState, Tickets, Took, WebLink, Whole, Window, WorkItem,
};

use super::blueprints::{BlueprintNode, Take, comments_page, edited};
use super::board_cache::{self, BoardCache, Served};
use super::code_host::changes::{Node as PullNode, Paged, changes_query, read_whole};
use super::issue_reads::{
    self, ACCOUNT, ByNumber, CUT, INCONSISTENT, Items, MALFORMED, Page, Typed, Var, account, alias,
    at, of_item, of_items, project_vars, revision,
};
use super::marker_text;
use super::pools::Asked;
use super::site::Cred;
use super::tickets::{
    HistoryNode, Narrow, TicketNode, beside_fields, digest_fields, history_fields, narrow, number,
    order, takes, ticket_key,
};
use super::wire::Ask;
use crate::Method;

/// The open issues one page asks, as workshop-sync's queue read.
pub(crate) const OPEN_PAGE: usize = 50;

/// The closed issues one page asks: their bodies are the biggest part of
/// the answer, as workshop-sync's achievements read.
pub(crate) const CLOSED_PAGE: usize = 25;

/// The most pages a list reads, as workshop-sync's: past it, `Unread(Cut)`.
pub(crate) const LIST_PAGES_MAX: usize = 40;

/// The closing pull requests asked of each issue of a list read nested:
/// past it, that item is `Unread(Cut)`, never a short list.
pub(crate) const CLOSERS_IN_LIST: usize = 10;

/// The closing pull requests asked of one item read alone.
pub(crate) const CLOSERS_OF_ONE: usize = 100;

/// The open pull requests read apart, slice 4's ten pages of a hundred,
/// as workshop-sync's `PULLS_PAGES_MAX`.
pub(crate) const OPEN_PULLS: u32 = 1000;

/// The widest `Window::Last` of each change's activity one question gives
/// (`CodeHost::activity`).
const ACTIVITY_LAST_MAX: u32 = 100;

/// The files one REST page of a change gives.
pub(crate) const FILES_PAGE: u32 = 100;

/// The open changes one page of `open_changes` asks when it asks their
/// files or closing blueprints with them, as 1.x's reviews read: GitHub
/// prices the closing issues' labels by the page's size, so a page of 25
/// costs 4 points where one of 100 would cost 14.
pub(crate) const PARTS_PAGE: usize = 25;

/// The most files of each change the list's page asks: the most one
/// GitHub connection gives. It asks one past the ask's bound where that
/// is fewer, so a change past the bound is cut from the page alone; a
/// change with more files than the page holds has them read by REST.
pub(crate) const FILES_IN_LIST: u32 = 100;

/// The closing issues of each change the list's page asks, as 1.x's five.
/// A change that closes more has its blueprints read apart.
pub(crate) const CLOSING_IN_LIST: usize = 5;

/// The queue's history, workshop-sync's last hundred label events, asked
/// per kind so a burst of unmarks cuts no mark out (P3's per-kind windows).
/// The consumer asks it (slice 18); each kind costs half a point more a
/// page of the list, and no request more.
pub(crate) const QUEUE_HISTORY: [(HappenedKind, Window); 2] = [
    (
        HappenedKind::Marked,
        Window::Last(NonZeroU32::new(100).unwrap()),
    ),
    (
        HappenedKind::Unmarked,
        Window::Last(NonZeroU32::new(100).unwrap()),
    ),
];

/// A GitHub site's kept reads of the open work, for a consumer that
/// reuses a recent read rather than ask GitHub again (I4 slice 18): the
/// workshop's sync, so the milestones' pass can take the epics from the
/// same answer. Made by `Program::queue_site` beside the site it reads.
#[derive(Clone)]
pub struct KeptReads {
    site: Arc<super::site::GitHub>,
}

impl KeptReads {
    pub(crate) fn new(site: Arc<super::site::GitHub>) -> KeptReads {
        KeptReads { site }
    }

    /// The site it reads.
    #[cfg(test)]
    pub(crate) fn site(&self) -> &Arc<super::site::GitHub> {
        &self.site
    }

    /// `Board::open_work` as `by`, counted under `caller`, or the answer
    /// the site kept of the same ask by the same reader while younger than
    /// `max_age` seconds and nothing was written to the project through a
    /// site of the program since; with the wall time its read began when
    /// it was kept. A handle of its own, bound to the site's pass length:
    /// call it inside a pass of `ports::blocking`.
    pub fn open_work(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
        ask: &BoardAsk,
        bound: Bound,
        max_age: i64,
    ) -> Got<(Arc<OpenWork>, Option<i64>)> {
        let mut work = self.site.work_until(by, caller, self.site.deadline())?;
        Ok(match work.open_work_kept(ask, bound, max_age)? {
            Served::Fresh(w) => (Arc::new(w), None),
            Served::Kept { answer, at, .. } => (answer, Some(at)),
        })
    }
}

impl std::fmt::Debug for KeptReads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeptReads(..)")
    }
}

/// The board's handle: slice 5's `Items`, on slice 2's handle made for
/// `PortName::Board`, and the site's cache.
pub(crate) struct Work {
    pub(crate) items: Items,
    pub(crate) cache: Arc<BoardCache>,
}

impl Reports for Work {
    fn take_reports(&mut self) -> Vec<Report> {
        self.items.take_reports()
    }
}

/// The alias of the `i`th kind's history in an item's fields.
fn kind_alias(i: usize) -> String {
    format!("h{i}")
}

/// Each kind once, by its first window, as the port reads a kind named
/// twice.
pub(crate) fn kinds_of(asked: &[(HappenedKind, Window)]) -> Vec<(HappenedKind, Window)> {
    let mut out: Vec<(HappenedKind, Window)> = Vec::new();
    for (kind, window) in asked {
        if !out.iter().any(|(k, _)| k == kind) {
            out.push((*kind, *window));
        }
    }
    out
}

/// The window of the whole history an ask takes, when it names no kind.
fn history_window(ask: &BoardAsk) -> Option<Window> {
    ask.history.or(ask.depth.history())
}

/// The fields of one pull request, as slice 4's question of the changes
/// asks them, so a pull request nested here reads by slice 4's mapping:
/// the selection of its nodes, taken from that question's text.
pub(crate) fn pull_fields() -> String {
    let q = changes_query(false, false, false);
    let Some(start) = q.find("nodes { number title") else {
        return String::new();
    };
    let inner = start + "nodes { ".len();
    let mut depth = 1usize;
    for (i, c) in q[inner..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return q[inner..inner + i].trim().to_owned();
                }
            }
            _ => {}
        }
    }
    String::new()
}

/// How the changes that close an item are read with the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Closers {
    /// Not nested.
    None,
    /// Nested in the node: this many, open alone or of every state.
    Nested { first: usize, closed: bool },
}

/// The fields of an issue a Board read asks: the digest and what stands
/// beside it, the comments as the blueprint's, the history the ask takes,
/// and the closing pull requests when nested.
pub(crate) fn item_fields(ask: &BoardAsk, closers: Closers) -> String {
    let take = Take::of(ask.depth);
    let mut fields = format!(
        "{} {} lastEditedAt authorAssociation editor {{ {ACCOUNT} }} {}",
        digest_fields(),
        beside_fields(),
        comments_page(&take.first_page())
    );
    if ask.history_by_kind.is_empty() {
        if let Some(h) = history_window(ask).and_then(|w| history_fields(None, w)) {
            fields.push(' ');
            fields.push_str(&h);
        }
    } else {
        for (i, (kind, window)) in kinds_of(&ask.history_by_kind).iter().enumerate() {
            if let Some(h) = history_fields(Some(std::slice::from_ref(kind)), *window) {
                fields.push(' ');
                fields.push_str(&h.replacen(
                    "events: timelineItems",
                    &format!("{}: timelineItems", kind_alias(i)),
                    1,
                ));
            }
        }
    }
    if let Closers::Nested { first, closed } = closers {
        fields.push_str(&format!(
            " repository {{ databaseId }} closers: closedByPullRequestsReferences(first: {first}, includeClosedPrs: {closed}) {{ totalCount nodes {{ {} repository {{ databaseId }} }} }}",
            pull_fields()
        ));
    }
    fields
}

/// Which list a Board read pages.
pub(crate) enum Which {
    /// The open issues GitHub's filter narrows to.
    Open(Narrow),
    /// The issues updated since a time, closed: newest updated first.
    ClosedSince(String),
    /// The issues of a milestone, every state.
    Target(Narrow),
}

impl Which {
    fn page(&self) -> usize {
        match self {
            Which::ClosedSince(_) => CLOSED_PAGE,
            Which::Open(_) | Which::Target(_) => OPEN_PAGE,
        }
    }

    /// The arguments of the issues connection after its page and order,
    /// and the variables they declare.
    fn args(&self) -> (String, String) {
        match self {
            Which::Open(n) | Which::Target(n) => (
                format!("orderBy: {{field: CREATED_AT, direction: ASC}}{}", n.args),
                n.decls.clone(),
            ),
            Which::ClosedSince(_) => (
                "orderBy: {field: UPDATED_AT, direction: DESC}, filterBy: {states: [CLOSED], since: $since}".to_owned(),
                ", $since: DateTime!".to_owned(),
            ),
        }
    }

    fn vars(&self) -> Vec<(&'static str, Var)> {
        match self {
            Which::Open(n) | Which::Target(n) => n.vars(),
            Which::ClosedSince(since) => vec![("since", Var::Text(since.clone()))],
        }
    }
}

/// The question of a page of `which`, each node with `fields`, and the
/// same list again under `keys`, each node's number, filing and close
/// alone, with how many open pull requests close it when `counted`.
pub(crate) fn list_question(which: &Which, fields: &str, counted: bool) -> String {
    let (args, decls) = which.args();
    let cursor = if fields.contains("$cursor") {
        ", $cursor: String"
    } else {
        ""
    };
    let count = if counted {
        " closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }"
    } else {
        ""
    };
    let page = which.page();
    format!(
        "query($owner: String!, $name: String!, $after: String{cursor}{decls}) {{ repository(owner: $owner, name: $name) {{ list: issues(first: {page}, after: $after, {args}) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ __typename number repository {{ nameWithOwner }} {fields} }} }} keys: issues(first: {page}, after: $after, {args}) {{ nodes {{ number createdAt closedAt{count} }} }} }} }}"
    )
}

/// The question `work_item` asks of one issue.
pub(crate) fn item_question(ask: &BoardAsk, closers: Closers) -> String {
    let fields = item_fields(ask, closers);
    let vars = if fields.contains("$cursor") {
        ", $cursor: String"
    } else {
        ""
    };
    of_item(vars, &fields)
}

/// The question `open_changes` asks of the blueprints a change closes,
/// each with its ticket's digest, by number.
pub(crate) fn closing_question(count: usize) -> String {
    of_items(count, &closing_fields())
}

/// What is asked of a blueprint a change closes: its ticket's digest, its
/// edit and its last comment's page, read as `Depth::Cut { notes: 0 }`.
fn closing_fields() -> String {
    let take = Take::of(Depth::Cut { notes: 0 });
    format!(
        "{} lastEditedAt authorAssociation editor {{ {ACCOUNT} }} {}",
        digest_fields(),
        comments_page(&take.first_page())
    )
}

/// What the list's page of `open_changes` asks of each change beside its
/// digest: its first files when `files` bounds them (one past the bound,
/// at most `FILES_IN_LIST`), its first closing issues with what
/// `closing_question` asks of each when `closing`.
pub(crate) fn parts_fields(files: Option<Bound>, closing: bool) -> String {
    let mut parts = Vec::new();
    if let Some(each) = files {
        let first = each.get().saturating_add(1).min(FILES_IN_LIST);
        parts.push(format!(
            "files(first: {first}) {{ totalCount nodes {{ path additions deletions }} }}"
        ));
    }
    if closing {
        parts.push(format!(
            "closing: closingIssuesReferences(first: {CLOSING_IN_LIST}) {{ totalCount nodes {{ __typename number repository {{ databaseId nameWithOwner }} {} }} }}",
            closing_fields()
        ));
    }
    parts.join(" ")
}

/// The REST path of page `page` of a change's files.
pub(crate) fn files_path(owner: &str, name: &str, no: ChangeNo, page: u32) -> String {
    format!(
        "/repos/{owner}/{name}/pulls/{}/files?per_page={FILES_PAGE}&page={page}",
        no.get()
    )
}

#[derive(Deserialize)]
struct ListAnswer {
    #[serde(default)]
    data: Option<ListData>,
}

#[derive(Deserialize)]
struct ListData {
    repository: Option<ListRepo>,
}

#[derive(Deserialize)]
struct ListRepo {
    list: Page<Typed>,
    keys: KeyPage,
}

#[derive(Deserialize)]
struct KeyPage {
    nodes: Vec<Option<KeyNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyNode {
    number: u64,
    created_at: String,
    closed_at: Option<String>,
    #[serde(default, rename = "closedByPullRequestsReferences")]
    closers: Option<Counted>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counted {
    total_count: u64,
}

#[derive(Deserialize)]
struct Errors {
    #[serde(default)]
    errors: Vec<PathError>,
}

#[derive(Deserialize)]
struct PathError {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    path: Vec<PathPart>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PathPart {
    Index(u64),
    Key(String),
}

impl PathError {
    /// The index of the node of the `list` alias the error is under.
    fn node(&self) -> Option<usize> {
        match self.path.as_slice() {
            [
                PathPart::Key(r),
                PathPart::Key(l),
                PathPart::Key(n),
                PathPart::Index(i),
                ..,
            ] if r == "repository" && l == "list" && n == "nodes" => usize::try_from(*i).ok(),
            _ => None,
        }
    }
}

/// One node of a list's page, with its number from `keys`.
pub(crate) struct Listed {
    pub(crate) number: u64,
    pub(crate) created: At,
    pub(crate) closed: Option<At>,
    /// How many open pull requests close it, when counted; None when
    /// GitHub gave no count, which never reads as none.
    pub(crate) closers: Option<u64>,
    pub(crate) node: Got<Typed>,
}

#[derive(Deserialize)]
struct Head {
    number: u64,
    repository: issue_reads::Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HereNode {
    database_id: u64,
}

#[derive(Deserialize)]
struct WithRepo {
    repository: HereNode,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NestedClosers {
    closers: Page<PullNode>,
}

/// The repository of each nested closer, read beside slice 4's fields,
/// which name none.
#[derive(Deserialize)]
struct NestedRepos {
    closers: Page<WithRepo>,
}

/// The question of a change's head, read again after its files span
/// pages.
pub(crate) const HEAD_QUESTION: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { headRefOid } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadData {
    pull_request: Option<HeadNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadNode {
    head_ref_oid: String,
}

/// One file of a REST answer of a change's files.
#[derive(Deserialize)]
struct FileNode {
    filename: String,
    additions: u32,
    deletions: u32,
}

/// The blueprints a change closes, each with its ticket's digest.
type Closed = Vec<(Blueprint, Option<TicketDigest>)>;

/// A closing issue of the list's page: its number and its repository's id.
#[derive(Deserialize)]
struct ClosingHead {
    number: u64,
    repository: HereNode,
}

/// One file of a change as the list's page gives it.
#[derive(Deserialize)]
struct ListedFile {
    path: String,
    additions: u32,
    deletions: u32,
}

/// A change of the list's page of `open_changes`: slice 4's pull request
/// and the parts asked beside it.
#[derive(Deserialize)]
struct InList {
    #[serde(flatten)]
    node: PullNode,
    #[serde(default)]
    files: Option<Page<ListedFile>>,
    #[serde(default)]
    closing: Option<Page<Typed>>,
}

/// The parts of one change from the list's page, None where not asked.
struct Parts {
    files: Option<Page<ListedFile>>,
    closing: Option<Page<Typed>>,
}

impl Paged for InList {
    type Parts = Parts;
    fn split(self) -> (PullNode, Parts) {
        (
            self.node,
            Parts {
                files: self.files,
                closing: self.closing,
            },
        )
    }
}

/// Whether a failure of the pages with the parts is one the light list
/// may answer: a passing outage, an answer that does not read, or a list
/// that moved. A refusal of the credential, a spent pool or a cut answers
/// the light list alike, so it is the answer.
fn light_again(o: &Outcome) -> bool {
    matches!(o, Outcome::Unavailable { .. }) || *o == MALFORMED || *o == INCONSISTENT
}

/// A change's files from the list's page: whole when the page holds every
/// one; `Unread(Cut)` when it holds or counts more than `each`, as the
/// read apart answers; None when it holds less than the whole (a count
/// past what it holds, a node missing, no count), so they are read apart.
fn files_in_list(page: Option<Page<ListedFile>>, each: Bound) -> Got<Option<Whole<ChangedFile>>> {
    let Some(page) = page else {
        return Ok(None);
    };
    let mut files = Vec::with_capacity(page.nodes.len());
    let mut missing = false;
    for f in page.nodes {
        let Some(f) = f else {
            missing = true;
            continue;
        };
        let mut file = ChangedFile::new(RepoPath::new(f.path).map_err(|_| MALFORMED)?);
        file.added = f.additions;
        file.deleted = f.deletions;
        files.push(file);
    }
    if files.len() > each.get() as usize || page.total_count > Some(u64::from(each.get())) {
        return Err(CUT);
    }
    let held = u64::try_from(files.len()).unwrap_or(u64::MAX);
    if missing || page.total_count != Some(held) {
        return Ok(None);
    }
    Ok(Some(Whole::new(files)))
}

/// The changes in the board's order, as much as `window` takes: open first
/// in number order, then the rest newest first by when each was merged or
/// closed, ties broken by the higher number. Asked the last n, open ones
/// past n are `Unread(Cut)`; asked whole to a bound, more than it are.
pub(crate) fn ordered(changes: Vec<ChangeDigest>, window: Window) -> Got<Took<ChangeDigest>> {
    let ended = |c: &ChangeDigest| match c.state {
        ChangeState::Open => None,
        ChangeState::Merged { at, .. } | ChangeState::Closed { at } => Some(at),
    };
    let (mut open, mut rest): (Vec<_>, Vec<_>) =
        changes.into_iter().partition(|c| ended(c).is_none());
    open.sort_by_key(|c| c.no);
    rest.sort_by_key(|c| std::cmp::Reverse((ended(c), c.no)));
    let n = match window {
        Window::Whole(bound) => {
            if open.len() + rest.len() > bound.get() as usize {
                return Err(CUT);
            }
            usize::MAX
        }
        Window::Last(n) => n.get() as usize,
    };
    if open.len() > n {
        return Err(CUT);
    }
    let room = n - open.len();
    let more = rest.len() > room;
    rest.truncate(room);
    open.append(&mut rest);
    let mut took = Took::default();
    took.items = open;
    took.more = more;
    Ok(took)
}

/// Whether a change's state is among `states`.
fn of_states(states: ChangeStates, c: &ChangeDigest) -> bool {
    matches!(
        (states, &c.state),
        (ChangeStates::All, _)
            | (ChangeStates::Open, ChangeState::Open)
            | (ChangeStates::Merged, ChangeState::Merged { .. })
            | (ChangeStates::Closed, ChangeState::Closed { .. })
    )
}

/// An empty list the ask did not read: possibly cut.
fn not_read<T>() -> Took<T> {
    let mut t = Took::default();
    t.more = true;
    t
}

/// The changes that close an item, as the read gave them.
enum Joined<'a> {
    /// Not asked.
    None,
    /// The open pull requests read apart.
    Apart(&'a [ChangeDigest]),
    /// Nested in the item's node.
    Nested,
}

impl Items {
    /// One page of a list: each node with its number, filing and close
    /// from `keys`, an item GitHub answered null or with an error under it
    /// failing alone; the list's total and the cursor of the next page.
    /// Any other error fails the page, with the outcome slice 2's mapping
    /// gives it.
    fn list_page<S: AsRef<str>>(
        &mut self,
        doc: &str,
        vars: &[(S, Var)],
    ) -> Got<(u64, Option<String>, Vec<Listed>)> {
        let answer = self.send(doc, vars)?;
        let errors = match serde_json::from_slice::<Errors>(&answer.body) {
            Ok(e) if answer.status == 200 => e.errors,
            _ => Vec::new(),
        };
        let (on_nodes, other): (Vec<&PathError>, Vec<&PathError>) =
            errors.iter().partition(|e| e.node().is_some());
        // The answer judged with its first error that is under no node, or
        // with none: its status, a spent budget, or that error names the
        // outcome.
        let body = match other.first() {
            Some(e) => json!({"data": {}, "errors": [{"type": e.kind, "message": e.message}]}),
            None => json!({"data": {}}),
        };
        let judged = crate::Answer {
            status: answer.status,
            headers: answer.headers.clone(),
            body: bytes::Bytes::from(body.to_string()),
        };
        self.h.judged(&judged, Asked::Query)?;
        let read: ListAnswer = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let repo = read.data.and_then(|d| d.repository).ok_or(MALFORMED)?;
        let total = repo.list.total_count.ok_or(MALFORMED)?;
        let next = repo.list.next()?;
        if repo.keys.nodes.len() != repo.list.nodes.len() {
            return Err(INCONSISTENT);
        }
        let mut out = Vec::with_capacity(repo.list.nodes.len());
        for (i, (node, key)) in repo.list.nodes.into_iter().zip(repo.keys.nodes).enumerate() {
            let key = key.ok_or(INCONSISTENT)?;
            // `list` and `keys` are paired by place: a node that names
            // another number than its key means the two lists differ, and
            // the page is read again.
            if let Some(n) = node
                .as_ref()
                .and_then(|n| n.rest.get("number"))
                .map(|v| v.as_u64())
                && n != Some(key.number)
            {
                return Err(INCONSISTENT);
            }
            let error = on_nodes.iter().find(|e| e.node() == Some(i));
            let node = match (node, error) {
                (_, Some(e)) => {
                    let one = crate::Answer {
                        status: 200,
                        headers: crate::HeaderMap::new(),
                        body: bytes::Bytes::from(
                            json!({"data": {}, "errors": [{"type": e.kind, "message": e.message}]})
                                .to_string(),
                        ),
                    };
                    Err(self.h.judged(&one, Asked::Query).err().unwrap_or(MALFORMED))
                }
                (Some(node), None) => Ok(node),
                (None, None) => Err(MALFORMED),
            };
            out.push(Listed {
                number: key.number,
                created: at(&key.created_at)?,
                closed: key.closed_at.as_deref().map(at).transpose()?,
                closers: key.closers.map(|c| c.total_count),
                node,
            });
        }
        Ok((total, next, out))
    }

    /// Every page of `which`, each node with `fields`: whole to the end,
    /// held to the list's total and each number once, so a list that
    /// moved is `Unread(Inconsistent)`; a list read newest updated first
    /// reads its first page again after more than one, since an issue
    /// updated meanwhile moves there. Past `LIST_PAGES_MAX` pages,
    /// `Unread(Cut)`.
    fn work_pages(&mut self, which: &Which, fields: &str, counted: bool) -> Got<Vec<Listed>> {
        let question = list_question(which, fields, counted);
        let with_cursor = question.contains("$cursor: String");
        let vars_at = |me: &Items, after: Option<String>| {
            let mut vars = project_vars(me, None);
            vars.push(("after", after.map_or(Var::Null, Var::Text)));
            if with_cursor {
                vars.push(("cursor", Var::Null));
            }
            vars.extend(which.vars());
            vars
        };
        let mut all: Vec<Listed> = Vec::new();
        let mut seen: BTreeSet<u64> = BTreeSet::new();
        let mut first: Option<Vec<u64>> = None;
        let mut total = None;
        let mut after: Option<String> = None;
        for pages in 1..=LIST_PAGES_MAX {
            let vars = vars_at(self, after.take());
            let (count, next, listed) = self.list_page(&question, &vars)?;
            if *total.get_or_insert(count) != count {
                return Err(INCONSISTENT);
            }
            if first.is_none() {
                first = Some(listed.iter().map(|l| l.number).collect());
            }
            for l in listed {
                if !seen.insert(l.number) {
                    return Err(INCONSISTENT);
                }
                all.push(l);
            }
            match next {
                Some(c) => after = Some(c),
                None => {
                    if u64::try_from(seen.len()).ok() != total {
                        return Err(INCONSISTENT);
                    }
                    if pages > 1 && matches!(which, Which::ClosedSince(_)) {
                        let vars = vars_at(self, None);
                        let (_, _, again) = self.list_page(&question, &vars)?;
                        let again: Vec<u64> = again.iter().map(|l| l.number).collect();
                        if Some(again) != first {
                            return Err(INCONSISTENT);
                        }
                    }
                    return Ok(all);
                }
            }
        }
        Err(CUT)
    }

    /// The history of item `n` the ask takes, from its node's first pages:
    /// each kind's own window merged oldest first, or the whole history's
    /// window, or none (empty, possibly cut).
    fn history_from(
        &mut self,
        n: u64,
        ask: &BoardAsk,
        node: &Typed,
        events: Option<Page<super::tickets::EventNode>>,
    ) -> Got<Took<TicketEvent>> {
        let milestone = || node.rest.get("milestone").cloned();
        if !ask.history_by_kind.is_empty() {
            let mut items = Vec::new();
            let mut more = false;
            for (i, (kind, window)) in kinds_of(&ask.history_by_kind).iter().enumerate() {
                if history_fields(Some(std::slice::from_ref(kind)), *window).is_none() {
                    // GitHub keeps no event of this kind.
                    continue;
                }
                let page = node.rest.get(&kind_alias(i)).cloned().ok_or(MALFORMED)?;
                let mut kind_node = serde_json::Map::new();
                kind_node.insert("milestone".to_owned(), milestone().unwrap_or_default());
                kind_node.insert("events".to_owned(), page);
                let first: HistoryNode =
                    serde_json::from_value(kind_node.into()).map_err(|_| MALFORMED)?;
                let took =
                    self.history_of(n, Some(std::slice::from_ref(kind)), *window, Some(first))?;
                more |= took.more;
                items.extend(took.items);
            }
            order(&mut items);
            let mut took = Took::default();
            took.items = items;
            took.more = more;
            return Ok(took);
        }
        match history_window(ask) {
            None => Ok(not_read()),
            Some(w) => {
                let mut only = serde_json::Map::new();
                only.insert("milestone".to_owned(), milestone().unwrap_or_default());
                let first: HistoryNode =
                    serde_json::from_value(only.into()).map_err(|_| MALFORMED)?;
                let first = HistoryNode {
                    milestone: first.milestone,
                    events,
                };
                self.history_of(n, None, w, Some(first))
            }
        }
    }

    /// The ticket of item `n` from its node, as slice 5's `ticket` maps
    /// one, with the history the ask takes.
    fn ticket_from(
        &mut self,
        n: u64,
        ask: &BoardAsk,
        node: TicketNode,
        whole: &Typed,
    ) -> Got<Ticket> {
        let key = ticket_key(n)?;
        let digest = self.digest(&node.digest)?;
        let closer = match digest.state {
            TicketState::Open => None,
            _ => match node.closes.whole()?.last() {
                Some(e) => match self.event(e, None)?.what {
                    tehas_ports::Happened::Closed { closer, .. } => closer,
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
        let history = self.history_from(n, ask, whole, node.events)?;
        let read = marker_text::read(&node.digest.body, key.same_item());
        let mut ticket = Ticket::new(digest);
        ticket.text = match ask.depth {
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

    /// The blueprint of item `no` from its node, as slice 5's `blueprint`
    /// maps one, its comments as `depth` takes them.
    fn blueprint_from(
        &mut self,
        no: BlueprintNo,
        depth: Depth,
        node: BlueprintNode,
    ) -> Got<Blueprint> {
        let take = Take::of(depth);
        let link = WebLink::new(node.url.clone()).map_err(|_| MALFORMED)?;
        let open = super::tickets::open_of(&node.state)?;
        let bot = self.h.shared.bot();
        let (editor, edited_at) =
            edited(node.last_edited_at.as_deref(), node.editor.as_ref(), bot)?;
        let read = marker_text::read(&node.body, Some(no));
        let mut b = Blueprint::new(
            no,
            at(&node.created_at)?,
            revision(&[&node.title, &node.body]),
            link,
        );
        b.title = node.title;
        b.body = read.text;
        b.open = open;
        b.author = node.author.as_ref().map(|a| account(a, bot));
        b.author_relation = node
            .author_association
            .as_deref()
            .map(super::code_host::changes::relation);
        b.editor = editor;
        b.edited = edited_at;
        b.markers = read.markers;
        b.comments = self.comments_of(no, take, node.comments)?;
        Ok(b)
    }

    /// The changes nested in item `n`'s node, of `states`. A pull request
    /// of another repository that closes the issue is left out, as the
    /// read apart leaves it out: a `ChangeDigest` is this project's change,
    /// and its number names another one here.
    fn nested_closers(&self, node: &Typed, states: ChangeStates) -> Got<Vec<ChangeDigest>> {
        let here: WithRepo = from_node(node)?;
        let nested: NestedClosers = from_node(node)?;
        let repos: NestedRepos = from_node(node)?;
        let total = nested.closers.total_count.ok_or(MALFORMED)?;
        let nodes = nested.closers.whole()?;
        let repos = repos.closers.whole()?;
        if total > u64::try_from(nodes.len()).unwrap_or(u64::MAX) {
            return Err(CUT);
        }
        if repos.len() != nodes.len() {
            return Err(MALFORMED);
        }
        let bot = self.h.shared.bot();
        let project = format!("{}/{}", self.h.shared.owner, self.h.shared.name);
        let mut out = Vec::new();
        for (node, repo) in nodes.into_iter().zip(repos) {
            if repo.repository.database_id != here.repository.database_id {
                continue;
            }
            let read = read_whole(node, here.repository.database_id, &project, bot)?;
            if of_states(states, &read.digest) {
                out.push(read.digest);
            }
        }
        Ok(out)
    }

    /// One work item from its node: an issue of this project numbered `n`,
    /// its ticket, its blueprint (the same issue), and the changes that
    /// close it as `joined` gives them.
    fn work_of(
        &mut self,
        n: u64,
        node: Typed,
        ask: &BoardAsk,
        joined: &Joined<'_>,
    ) -> Got<WorkItem> {
        match node.kind.as_str() {
            "Issue" => {}
            "PullRequest" => return Err(Outcome::NotFound),
            _ => return Err(MALFORMED),
        }
        let head: Head = from_node(&node)?;
        if head.number != n || !self.mine(&head.repository) {
            return Err(INCONSISTENT);
        }
        let no = BlueprintNo::new(n).ok_or(MALFORMED)?;
        let ticket_node: TicketNode = from_node(&node)?;
        let blueprint_node: BlueprintNode = from_node(&node)?;
        let ticket = self.ticket_from(n, ask, ticket_node, &node)?;
        let blueprint = self.blueprint_from(no, ask.depth, blueprint_node)?;
        let notes = match ask.depth.notes() {
            // Ticket and blueprint are one item: the notes are the
            // blueprint's comments, none of the ticket's own.
            Some(_) => Took::default(),
            None => not_read(),
        };
        let changes = match (ask.changes, joined) {
            (None, _) | (_, Joined::None) => not_read(),
            (Some((states, window)), Joined::Apart(open)) => ordered(
                open.iter()
                    .filter(|c| of_states(states, c) && c.closes.contains(&Ref::Here(no)))
                    .cloned()
                    .collect(),
                window,
            )?,
            (Some((states, window)), Joined::Nested) => {
                ordered(self.nested_closers(&node, states)?, window)?
            }
        };
        let mut item = WorkItem::new(ticket);
        item.notes = notes;
        item.blueprints = vec![blueprint];
        item.changes = changes;
        Ok(item)
    }

    /// Each listed node as its own work item, in list order: oldest filed
    /// first, ties broken by number. A node that is not found or does not
    /// map fails alone and is counted for the pass's report; an item's
    /// extra page that GitHub could not answer (`fails_the_read`) fails the
    /// read, so a passing outage is never one item's answer.
    fn items_of(
        &mut self,
        listed: Vec<Listed>,
        ask: &BoardAsk,
        joined: &Joined<'_>,
    ) -> Got<Vec<(TicketKey, At, Got<WorkItem>)>> {
        let mut out = Vec::with_capacity(listed.len());
        for l in listed {
            let Ok(key) = ticket_key(l.number) else {
                continue;
            };
            let got = match l.node {
                Ok(node) => self.work_of(l.number, node, ask, joined),
                Err(o) => Err(o),
            };
            if let Err(o) = &got {
                if fails_the_read(o) {
                    return Err(o.clone());
                }
                self.h.report(o);
            }
            out.push((key, l.created, got));
        }
        out.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| number(&a.0).unwrap_or(0).cmp(&number(&b.0).unwrap_or(0)))
        });
        Ok(out)
    }

    /// The work items of `which` as the ask names them, the changes that
    /// close each read apart for the open ones where the ask allows, else
    /// nested. Past `bound` items, `Unread(Cut)`.
    fn work_list(
        &mut self,
        which: &Which,
        ask: &BoardAsk,
        bound: Bound,
        keep: impl Fn(&Listed) -> bool,
    ) -> Got<Vec<(TicketKey, Got<WorkItem>)>> {
        let apart = matches!(ask.changes, Some((ChangeStates::Open, _)));
        let mut joined_open: Option<Vec<ChangeDigest>> = None;
        let listed = match ask.changes {
            None => {
                self.settled(|me| me.work_pages(which, &item_fields(ask, Closers::None), false))?
            }
            Some(_) if apart => {
                let fields = item_fields(ask, Closers::None);
                let listed = self.settled(|me| me.work_pages(which, &fields, true))?;
                if listed.iter().all(|l| l.closers == Some(0)) {
                    // No open issue is closed by an open pull request:
                    // nothing more is read.
                    joined_open = Some(Vec::new());
                    listed
                } else {
                    let filter = ChangeFilter::default();
                    let open_pulls = Bound::new(OPEN_PULLS).ok_or(MALFORMED)?;
                    match self.h.changes_of(&filter, open_pulls) {
                        Ok(open) => {
                            joined_open = Some(open.into_items());
                            listed
                        }
                        // The pull requests cannot all be read apart: the
                        // list again, with each issue's nested.
                        Err(Outcome::Unread(_)) => {
                            let fields = item_fields(
                                ask,
                                Closers::Nested {
                                    first: CLOSERS_IN_LIST,
                                    closed: false,
                                },
                            );
                            self.settled(|me| me.work_pages(which, &fields, false))?
                        }
                        Err(o) => return Err(o),
                    }
                }
            }
            Some(_) => {
                let fields = item_fields(
                    ask,
                    Closers::Nested {
                        first: CLOSERS_IN_LIST,
                        closed: true,
                    },
                );
                self.settled(|me| me.work_pages(which, &fields, false))?
            }
        };
        let listed: Vec<Listed> = listed.into_iter().filter(|l| keep(l)).collect();
        if listed.len() > bound.get() as usize {
            return Err(CUT);
        }
        let joined = match (&ask.changes, &joined_open) {
            (None, _) => Joined::None,
            (Some(_), Some(open)) => Joined::Apart(open),
            (Some(_), None) => Joined::Nested,
        };
        Ok(self
            .items_of(listed, ask, &joined)?
            .into_iter()
            .map(|(k, _, g)| (k, g))
            .collect())
    }

    /// `Board::work_item`: one question of the issue, its closing pull
    /// requests nested when asked, and one more for each page of history,
    /// comments or mentions past the first.
    fn work_item_of(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        let n = number(key)?;
        let closers = match ask.changes {
            None => Closers::None,
            Some(_) => Closers::Nested {
                first: CLOSERS_OF_ONE,
                closed: true,
            },
        };
        let question = item_question(ask, closers);
        let mut vars = project_vars(self, Some(n));
        if question.contains("$cursor: String") {
            vars.push(("cursor", Var::Null));
        }
        let item: ByNumber = self.query(&question, &vars)?;
        let node = item.item.ok_or(Outcome::NotFound)?;
        let joined = match ask.changes {
            None => Joined::None,
            Some(_) => Joined::Nested,
        };
        self.work_of(n, node, ask, &joined)
    }
}

/// Whether an item's failure fails the whole read: GitHub, the budget or
/// the deadline did not answer (the lead's ruling on slice 9), or the
/// credential is no longer taken, which no other item would read past.
/// A node not found, malformed or past a bound fails alone.
pub(crate) fn fails_the_read(o: &Outcome) -> bool {
    matches!(
        o,
        Outcome::Unavailable { .. } | Outcome::Spent { .. } | Outcome::SignedOut
    )
}

/// Whether an answer may be kept: every item, and the control ticket,
/// answered or failing by what the item is (not found, past a bound),
/// never by how one read of it went.
pub(crate) fn keepable(work: &OpenWork) -> bool {
    let of_item = |g: Result<(), &Outcome>| {
        matches!(
            g,
            Ok(()) | Err(Outcome::NotFound | Outcome::Unread(tehas_ports::Unread::Cut))
        )
    };
    work.items
        .items()
        .iter()
        .all(|(_, g)| of_item(g.as_ref().map(|_| ())))
        && work
            .control
            .as_ref()
            .is_none_or(|g| of_item(g.as_ref().map(|_| ())))
}

/// A node's fields read as `T`.
fn from_node<T: serde::de::DeserializeOwned>(node: &Typed) -> Got<T> {
    serde_json::to_value(&node.rest)
        .and_then(serde_json::from_value)
        .map_err(|_| MALFORMED)
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, of seconds since the epoch.
pub(crate) fn stamp(at: At) -> Option<String> {
    let secs = u64::try_from(at.secs()).ok()?;
    let days = secs / 86_400;
    let rest = secs % 86_400;
    // Days since the epoch as a civil date (Howard Hinnant's algorithm).
    let z = i64::try_from(days).ok()? + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    ))
}

impl Work {
    pub(crate) fn new(items: Items, cache: Arc<BoardCache>) -> Work {
        Work { items, cache }
    }

    /// Who reads, for the cache's key: None for a person or a given token
    /// whose login the keyring does not hold, and for the operator, whose
    /// answers are never kept or served from what is kept.
    fn who(&self) -> Option<String> {
        let login = match &self.items.h.cred {
            Cred::Person(key, _) | Cred::Given(key, _, _) => {
                Some(self.items.h.shared.keyring.login(key)?)
            }
            // The operator's login is not known here: never kept.
            Cred::Operator(_) => return None,
            _ => None,
        };
        Some(board_cache::who(&self.items.h.cred, login.as_deref()))
    }

    /// `open_work`, or the answer kept of the same ask by the same reader
    /// when it is younger than `max_age` seconds and nothing was written
    /// to the project since it was read: workshop-sync's reuse of the
    /// queue's read (`EPICS_REUSE` for the milestones' pass). Plain about
    /// which it is.
    ///
    /// Every write handle of the site tells the site's cache before and
    /// after its send, so no kept answer outlives the site's own write. A
    /// write through another site, or another process, is not seen: it
    /// outlives that for up to `max_age`, as workshop-sync's reuse does.
    pub(crate) fn open_work_kept(
        &mut self,
        ask: &BoardAsk,
        bound: Bound,
        max_age: i64,
    ) -> Got<Served<OpenWork>> {
        if let Some(who) = self.who() {
            let key = board_cache::key_of(&self.items.project(), &who, ask, bound);
            if let Some(kept) = self.cache.kept(&key, max_age) {
                return Ok(kept);
            }
        }
        self.open_work(ask, bound).map(Served::Fresh)
    }

    /// The fields the last read of every open ticket vouches for, and when
    /// that read began, while it is younger than `SYNC_MAX_AGE` and nothing
    /// was written since.
    pub(crate) fn vouching(&self) -> Option<(Vec<board_cache::Vouch>, i64)> {
        self.cache.vouching(&self.items.project(), &self.who()?)
    }

    /// A REST read of `path` as the handle's actor, asked again with the
    /// ETag of its last answer: a 304 serves the body kept with that tag,
    /// and a 304 with nothing kept is `Unread(Inconsistent)`. A failure
    /// leaves what is kept as it was.
    fn rest_tagged(&mut self, path: String, key: &str) -> Got<bytes::Bytes> {
        let who = self.who();
        let kept = who.as_ref().and_then(|w| self.cache.tag(w, key));
        let mut ask = Ask::new(Method::GET, path.clone());
        ask.tag = kept.as_ref().map(|(t, _)| t.clone());
        let answer = self.items.h.send_as_actor(Asked::Read, ask)?;
        self.items.h.judged(&answer, Asked::Read)?;
        match (answer.status, kept) {
            (304, Some((_, body))) => {
                self.cache.served_tag();
                Ok(body)
            }
            (304, None) => Err(INCONSISTENT),
            _ => {
                match answer
                    .headers
                    .get(crate::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                {
                    Some(tag) if let Some(w) = &who => {
                        self.cache.put_tag(w, key, tag, answer.body.clone())
                    }
                    _ => {
                        if let Some(w) = &who {
                            self.cache.drop_tag(w, key);
                        }
                    }
                }
                Ok(answer.body)
            }
        }
    }

    /// A change's files at its head `head`, whole up to `each`: one REST
    /// page of a hundred each, asked again with its ETag, kept by the head
    /// so another head's list is never served. After more than one page
    /// the change's head is read again: one that moved is
    /// `Unread(Inconsistent)`, never a list of two heads. More than `each`
    /// is `Unread(Cut)`.
    fn files_of(
        &mut self,
        no: ChangeNo,
        head: &tehas_ports::CommitId,
        each: Bound,
    ) -> Got<Whole<ChangedFile>> {
        let (owner, name) = (
            self.items.h.shared.owner.clone(),
            self.items.h.shared.name.clone(),
        );
        let mut files = Vec::new();
        let pages = each.get() / FILES_PAGE + 1;
        for page in 1..=pages {
            let path = files_path(&owner, &name, no, page);
            let key = format!("{path} at {}", head.as_str());
            let body = self.rest_tagged(path, &key)?;
            let nodes: Vec<FileNode> = serde_json::from_slice(&body).map_err(|_| MALFORMED)?;
            let last = (nodes.len() as u32) < FILES_PAGE;
            for f in nodes {
                let mut file = ChangedFile::new(RepoPath::new(f.filename).map_err(|_| MALFORMED)?);
                file.added = f.additions;
                file.deleted = f.deletions;
                files.push(file);
            }
            if files.len() > each.get() as usize {
                return Err(CUT);
            }
            if last {
                if page > 1 {
                    let vars = project_vars(&self.items, Some(no.get()));
                    let now: HeadData = self.items.query(HEAD_QUESTION, &vars)?;
                    let now = now.pull_request.ok_or(INCONSISTENT)?;
                    if now.head_ref_oid != head.as_str() {
                        return Err(INCONSISTENT);
                    }
                }
                return Ok(Whole::new(files));
            }
        }
        Err(CUT)
    }

    /// The blueprints `nos` of this project, each with its ticket's digest,
    /// in one question by slice 5's `query_each`: one not found is left
    /// out; any other failure of one fails the read.
    fn closing_of(&mut self, nos: &[BlueprintNo]) -> Got<Vec<(Blueprint, Option<TicketDigest>)>> {
        if nos.is_empty() {
            return Ok(Vec::new());
        }
        let numbers: Vec<u64> = nos.iter().map(|n| n.get()).collect();
        let aliases: Vec<String> = (0..numbers.len()).map(alias).collect();
        let vars = issue_reads::several_vars(
            &self.items.h.shared.owner,
            &self.items.h.shared.name,
            &numbers,
        );
        let mut answers =
            self.items
                .query_each(&closing_question(numbers.len()), &vars, &aliases)?;
        let mut out = Vec::new();
        for (no, a) in nos.iter().zip(&aliases) {
            let node = match answers.remove(a).unwrap_or(Err(MALFORMED)) {
                Ok(node) => node,
                Err(Outcome::NotFound) => continue,
                Err(o) => return Err(o),
            };
            if let Some(one) = self.closing_one(*no, node)? {
                out.push(one);
            }
        }
        Ok(out)
    }

    /// Blueprint `no` with its ticket's digest, from its issue's node,
    /// None when the node is no issue of this project's.
    fn closing_one(
        &mut self,
        no: BlueprintNo,
        node: Typed,
    ) -> Got<Option<(Blueprint, Option<TicketDigest>)>> {
        match self
            .items
            .issue::<serde::de::IgnoredAny>(Some(node.clone_typed()), no.get())
        {
            Ok(_) => {}
            Err(Outcome::NotFound) => return Ok(None),
            Err(o) => return Err(o),
        }
        let digest_node: super::tickets::DigestNode = from_node(&node)?;
        let blueprint_node: BlueprintNode = from_node(&node)?;
        let digest = self.items.digest(&digest_node)?;
        let blueprint = self
            .items
            .blueprint_from(no, Depth::Cut { notes: 0 }, blueprint_node)?;
        Ok(Some((blueprint, Some(digest))))
    }

    /// The blueprints `here` a change closes, from the closing issues of
    /// its node in the list's page, each read as `closing_of` reads it.
    /// None when the page holds less than every closing issue (a count
    /// past what it holds, a node missing, no count), or when this
    /// project's issues among them are not `here`: then they are read
    /// apart. An issue of another repository than `repo` (by its id, as
    /// `nested_closers` tells them) is left out, as `here` leaves it.
    fn closing_in_list(
        &mut self,
        here: &[BlueprintNo],
        repo: u64,
        page: Option<Page<Typed>>,
    ) -> Got<Option<Closed>> {
        let Some(page) = page else {
            return Ok(None);
        };
        let held = u64::try_from(page.nodes.len()).unwrap_or(u64::MAX);
        if page.total_count != Some(held) {
            return Ok(None);
        }
        let mut mine: Vec<(u64, Typed)> = Vec::new();
        for node in page.nodes {
            let Some(node) = node else {
                return Ok(None);
            };
            let Ok(head) = from_node::<ClosingHead>(&node) else {
                return Ok(None);
            };
            if head.repository.database_id == repo {
                mine.push((head.number, node));
            }
        }
        let mut numbers: Vec<u64> = mine.iter().map(|(n, _)| *n).collect();
        let mut asked: Vec<u64> = here.iter().map(|n| n.get()).collect();
        numbers.sort_unstable();
        asked.sort_unstable();
        if numbers != asked {
            return Ok(None);
        }
        let mut out = Vec::new();
        for no in here {
            let Some(at) = mine.iter().position(|(n, _)| *n == no.get()) else {
                return Ok(None);
            };
            let (_, node) = mine.swap_remove(at);
            if let Some(one) = self.closing_one(*no, node)? {
                out.push(one);
            }
        }
        Ok(Some(out))
    }

    /// The changes `ask` names with what it asks of each: the files and
    /// closing blueprints in the list's pages, a change whose page holds
    /// less (or a filter of numbers) read apart. Pages with the parts that
    /// fail as a passing outage, an answer that does not read (GitHub's
    /// resource limits, a part null with its error) or a list that moved
    /// are read again as slice 9 read them: the list alone, every part
    /// apart.
    fn open_changes_of(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        // A window `activity` does not answer is refused before any
        // request, not after the list was read.
        if let Some(Window::Last(n)) = ask.activity
            && n.get() > ACTIVITY_LAST_MAX
        {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        if let Some(Window::Whole(_)) = ask.activity {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let in_list = match ask.files.is_some() || ask.closing {
            true => {
                let parts = parts_fields(ask.files, ask.closing);
                let got = self.items.settled(|me| {
                    me.h.changes_with::<InList>(&ask.filter, bound, PARTS_PAGE, &parts)
                });
                match got {
                    Err(o) if light_again(&o) => {
                        self.items.h.within()?;
                        None
                    }
                    got => got?,
                }
            }
            false => None,
        };
        let (changes, parts, repo): (Vec<ChangeDigest>, Vec<Option<Parts>>, u64) = match in_list {
            Some(read) => {
                let (changes, parts) = read.taken.into_iter().map(|(c, p)| (c, Some(p))).unzip();
                (changes, parts, read.repo)
            }
            None => {
                let changes = self
                    .items
                    .settled(|me| me.h.changes_of(&ask.filter, bound))?
                    .into_items();
                let parts = changes.iter().map(|_| None).collect();
                // No page holds a part, so no closer is told by its id.
                (changes, parts, 0)
            }
        };
        let open: Option<Vec<ChangeDigest>> = match ask.siblings {
            None => None,
            Some(_) if ask.filter == ChangeFilter::default() => Some(changes.clone()),
            Some(_) => {
                let open_pulls = Bound::new(OPEN_PULLS).ok_or(MALFORMED)?;
                Some(
                    self.items
                        .settled(|me| me.h.changes_of(&ChangeFilter::default(), open_pulls))?
                        .into_items(),
                )
            }
        };
        let mut items = Vec::with_capacity(changes.len());
        for (change, parts) in changes.into_iter().zip(parts) {
            let (files_page, closing_page) = match parts {
                Some(p) => (p.files, p.closing),
                None => (None, None),
            };
            let here: Vec<BlueprintNo> = change
                .closes
                .iter()
                .filter_map(|r| match r {
                    Ref::Here(no) => Some(*no),
                    Ref::Elsewhere { .. } => None,
                })
                .collect();
            let files = match ask.files {
                Some(each) => Some(match files_in_list(files_page, each)? {
                    Some(files) => files,
                    None => self.files_of(change.no, &change.head_commit, each)?,
                }),
                None => None,
            };
            let closing = match ask.closing {
                true => match self.closing_in_list(&here, repo, closing_page)? {
                    Some(closing) => closing,
                    None => self.closing_of(&here)?,
                },
                false => Vec::new(),
            };
            let siblings = match (ask.siblings, &open) {
                (Some(each), Some(open)) if !here.is_empty() => {
                    let same: Vec<&ChangeDigest> = open
                        .iter()
                        .filter(|c| {
                            c.closes
                                .iter()
                                .any(|r| matches!(r, Ref::Here(n) if here.contains(n)))
                        })
                        .collect();
                    if same.len() > each.get() as usize {
                        return Err(CUT);
                    }
                    same.into_iter()
                        .filter(|c| c.no != change.no)
                        .cloned()
                        .collect()
                }
                _ => Vec::new(),
            };
            let activity = match ask.activity {
                // A change closed and gone between the list and its
                // activity's read is no open change: left out, as the
                // list would leave it out read a moment later.
                Some(window) => match self.items.h.activity_of(change.no, window) {
                    Err(Outcome::NotFound) => continue,
                    got => Some(got?),
                },
                None => None,
            };
            let mut item = ChangeItem::new(change);
            item.files = files;
            item.closing = closing;
            item.siblings = siblings;
            item.activity = activity;
            items.push(item);
        }
        Ok(Whole::new(items))
    }
}

impl Typed {
    /// A copy of the node, to read it more than once.
    fn clone_typed(&self) -> Typed {
        Typed {
            kind: self.kind.clone(),
            rest: self.rest.clone(),
        }
    }
}

impl Board for Work {
    /// The open issues the filter takes, whatever its `open` says, each
    /// with its own answer; the control ticket read whole beside them. The
    /// answer is kept for `open_work_kept`, under the generation read
    /// before the read began, only when every item answered or failed by
    /// what it is (`keepable`), and only for a reader the key can name; a
    /// failure keeps nothing. A read of every
    /// open issue keeps what it vouches for too.
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        let repo = self.items.project();
        let who = self.who();
        let generation = self.cache.generation(&repo);
        let began = self.cache.stamp();
        let mut filter = ask.filter.clone();
        filter.open = Some(true);
        let got = self.items.answer(|me| {
            let which = Which::Open(narrow(&filter)?);
            let listed = me.work_list(&which, ask, bound, |_| true)?;
            // GitHub's filter only narrows: each item is held to the
            // filter again; one that did not read is kept, failing.
            let items: Vec<(TicketKey, Got<WorkItem>)> = listed
                .into_iter()
                .filter(|(_, g)| match g {
                    Ok(w) => takes(&filter, &w.ticket.digest),
                    Err(_) => true,
                })
                .collect();
            let control = ask
                .control
                .as_ref()
                .map(|key| <Items as Tickets>::ticket(me, key, Depth::All, None));
            let mut work = OpenWork::default();
            work.items = Whole::new(items);
            work.control = control;
            Ok(work)
        });
        if let (Ok(work), Some(who)) = (&got, who)
            && keepable(work)
        {
            let every = Filter {
                open: Some(true),
                ..Filter::default()
            };
            if filter == every
                && let Some(v) = board_cache::vouch(work)
            {
                self.cache.keep_vouch(&repo, &who, began, generation, v);
            }
            self.cache.keep(
                board_cache::key_of(&repo, &who, ask, bound),
                began,
                generation,
                work.clone(),
            );
        }
        got
    }

    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        self.items.answer(|me| me.work_item_of(key, ask))
    }

    /// Every issue closed since `since`, newest updated first as GitHub
    /// can read them (a close is an update), those closed before `since`
    /// left out; in list order.
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.items.answer(|me| {
            let stamp = stamp(since).ok_or(Outcome::Refused(Refusal::Invalid))?;
            let which = Which::ClosedSince(stamp);
            let listed =
                me.work_list(&which, ask, bound, |l| l.closed.is_some_and(|c| c >= since))?;
            Ok(Whole::new(listed))
        })
    }

    /// Every issue of the milestone `target` names, every state.
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.items.answer(|me| {
            let filter = Filter {
                target: Some(target.clone()),
                ..Filter::default()
            };
            let which = Which::Target(narrow(&filter)?);
            let listed = me.work_list(&which, ask, bound, |_| true)?;
            Ok(Whole::new(listed))
        })
    }

    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        let got = self
            .items
            .h
            .within()
            .and_then(|()| self.open_changes_of(ask, bound));
        if let Err(o) = &got {
            self.items.h.report(o);
        }
        got
    }
}
