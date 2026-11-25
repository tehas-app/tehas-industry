//! `CodeHost::changes` on GitHub: the pull requests a filter takes, read
//! whole in pages of GraphQL, and `mergeable`, the one reading of GitHub's
//! two words for whether a pull request can merge.
//!
//! The pages run oldest first, so a pull request opened while they are
//! read lands on a later page and none moves past the cursor. A filter
//! with a time (`merged_since`, `updated_since`) reads newest updated
//! first instead, and stops at the first pull request updated before it:
//! a merge or any change updates a pull request, so none older is taken,
//! and a long history costs the pages of what changed since, not all of
//! it. A pull request updated while those pages are read moves to the
//! front and shifts the rest, which reads one twice: `Inconsistent`. The
//! answer is in the order of the numbers either way. The states,
//! the branch and the labels of the marks carried narrow the question; the
//! author, the blueprints closed, the numbers, the times and every mark
//! carried narrow what it answers. Every page must say the same total and
//! no pull request twice, and the pages must end on that total: otherwise
//! the list moved while it was read, `Unread(Inconsistent)`, never a list
//! of two moments.
//!
//! A filter of numbers asks for those pull requests alone, a hundred
//! numbers a question (`by_numbers`). A filter of bodies asks each pull
//! request's body, read without our markers, and gives what the text says
//! it closes by GitHub's closing words (`says_closes`).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tehas_ports::{
    Account, AccountId, At, Author, BlueprintNo, Bound, Branch, ChangeDigest, ChangeFilter,
    ChangeNo, ChangeState, ChangeStates, CommitId, ItemName, Mark, Mergeable, NotMergeable,
    Outcome, ProjectName, Ref, Refusal, Relation, Size, Unread, WebLink, Whole,
};

use super::super::identity::account_of;
use super::super::issue_reads::{Var, body};
use super::super::marker_text;
use super::super::pools::{Asked, GRAPHQL};
use super::super::site::Handle;
use super::super::wire::Ask;
use super::super::words;
use crate::Method;

/// The most pages one `changes` reads: a thousand pull requests. A list
/// longer than that is `Unread(Cut)`, as a bound is.
pub(crate) const PAGES_MAX: u32 = 10;

/// What every question of a pull request asks of it: its digest's fields,
/// and its body when `bodies`.
pub(crate) fn node_fields(bodies: bool) -> String {
    let account = "{ __typename login ... on User { databaseId } ... on Bot { databaseId } }";
    let body = if bodies { "body " } else { "" };
    format!(
        "number title {body}state isDraft isCrossRepository headRefName headRefOid baseRefName baseRefOid createdAt updatedAt mergedAt closedAt lastEditedAt additions deletions changedFiles mergeable mergeStateStatus url authorAssociation author {account} editor {account} mergedBy {account} mergeCommit {{ oid }} labels(first: 100) {{ totalCount nodes {{ name }} }} closingIssuesReferences(first: 100) {{ totalCount nodes {{ number repository {{ databaseId nameWithOwner }} }} }}"
    )
}

/// The question of one page of pull requests, with the account asking
/// when `me`, newest updated first when `newest`, else oldest made first,
/// and each body when `bodies`.
pub(crate) fn changes_query(me: bool, newest: bool, bodies: bool) -> String {
    pulls_query(me, newest, bodies, PAGE, "")
}

/// The pull requests one page of `changes_query` asks.
pub(crate) const PAGE: usize = 100;

/// `changes_query` with `page` pull requests a page, and `parts` asked of
/// each beside its digest's fields.
pub(crate) fn pulls_query(
    me: bool,
    newest: bool,
    bodies: bool,
    page: usize,
    parts: &str,
) -> String {
    let viewer = if me { "viewer { databaseId } " } else { "" };
    let parts = if parts.is_empty() {
        String::new()
    } else {
        format!(" {parts}")
    };
    let order = if newest {
        "{field: UPDATED_AT, direction: DESC}"
    } else {
        "{field: CREATED_AT, direction: ASC}"
    };
    format!(
        "query($owner: String!, $name: String!, $states: [PullRequestState!], $head: String, $labels: [String!], $after: String) {{ {viewer}repository(owner: $owner, name: $name) {{ databaseId pullRequests(first: {page}, after: $after, headRefName: $head, labels: $labels, states: $states, orderBy: {order}) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ {}{parts} }} }} }} }}",
        node_fields(bodies)
    )
}

/// The variables of one page's question.
#[derive(Serialize)]
pub(crate) struct ChangesAsk {
    owner: String,
    name: String,
    states: Vec<&'static str>,
    head: Option<String>,
    labels: Option<Vec<String>>,
    after: Option<String>,
}

/// The question and variables of the first page of `filter` on
/// `owner/name`, as `changes` sends them: `Refused(Invalid)` for a mark
/// carried that no label can be.
pub(crate) fn changes_ask(
    owner: &str,
    name: &str,
    filter: &ChangeFilter,
) -> Result<(String, ChangesAsk), Outcome> {
    pulls_ask(owner, name, filter, PAGE, "")
}

/// `changes_ask` with `page` pull requests a page and `parts` asked of
/// each, as `pulls_query` asks them.
pub(crate) fn pulls_ask(
    owner: &str,
    name: &str,
    filter: &ChangeFilter,
    page: usize,
    parts: &str,
) -> Result<(String, ChangesAsk), Outcome> {
    let mut labels = Vec::new();
    for mark in &filter.carrying {
        let label = words::mark_name(mark);
        if label.is_empty() {
            return Err(Outcome::Refused(Refusal::Invalid));
        }
        labels.push(label);
    }
    let states = match filter.states {
        ChangeStates::Open => vec!["OPEN"],
        ChangeStates::Merged => vec!["MERGED"],
        ChangeStates::Closed => vec!["CLOSED"],
        ChangeStates::All => vec!["OPEN", "CLOSED", "MERGED"],
    };
    let ask = ChangesAsk {
        owner: owner.to_owned(),
        name: name.to_owned(),
        states,
        head: filter.head.as_ref().map(|h| h.as_str().to_owned()),
        labels: (!labels.is_empty()).then_some(labels),
        after: None,
    };
    Ok((
        pulls_query(
            matches!(filter.author, Some(Author::Me)),
            since(filter).is_some(),
            filter.bodies,
            page,
            parts,
        ),
        ask,
    ))
}

/// The time a filter's pull requests are all updated at or after: the
/// later of its two times, None without one.
fn since(filter: &ChangeFilter) -> Option<At> {
    filter.merged_since.max(filter.updated_since)
}

impl ChangesAsk {
    /// The same question, from after `cursor`.
    pub(crate) fn after(&mut self, cursor: &str) {
        self.after = Some(cursor.to_owned());
    }
}

/// Whether a pull request can merge, from GitHub's `mergeable` and
/// `mergeStateStatus`. A conflict wins, whatever the other word says.
/// While GitHub has not worked out whether the branch conflicts
/// (`UNKNOWN`, or a `mergeable` word this adapter does not know), the
/// answer is `Unknown`, never another reason, so a conflicting draft is
/// asked again rather than read as a draft. A mergeable branch is held by
/// being behind, a rule or a draft; checks that fail but do not hold the
/// merge leave it mergeable. A state word this adapter does not know, on a
/// branch GitHub says does not conflict, is `No(Unknown)`.
pub(crate) fn mergeable(mergeable: &str, status: &str) -> Mergeable {
    match (mergeable, status) {
        ("CONFLICTING", _) | (_, "DIRTY") => Mergeable::No(NotMergeable::Conflict),
        ("MERGEABLE", "UNKNOWN") => Mergeable::Unknown,
        ("MERGEABLE", "CLEAN" | "HAS_HOOKS" | "UNSTABLE") => Mergeable::Yes,
        ("MERGEABLE", "BEHIND") => Mergeable::No(NotMergeable::Behind),
        ("MERGEABLE", "BLOCKED") => Mergeable::No(NotMergeable::Blocked),
        ("MERGEABLE", "DRAFT") => Mergeable::No(NotMergeable::Draft),
        ("MERGEABLE", _) => Mergeable::No(NotMergeable::Unknown),
        _ => Mergeable::Unknown,
    }
}

#[derive(Deserialize)]
struct Data<N> {
    #[serde(default)]
    viewer: Option<Viewer>,
    repository: Option<Repo<N>>,
}

#[derive(Deserialize)]
struct Viewer {
    #[serde(rename = "databaseId")]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Repo<N> {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(rename = "pullRequests")]
    pulls: Connection<N>,
}

/// A node of a page of pull requests: slice 4's pull request, and what
/// else the question asked of it.
pub(crate) trait Paged: serde::de::DeserializeOwned {
    /// What the node holds beside the pull request.
    type Parts;
    fn split(self) -> (Node, Self::Parts);
}

/// The pull requests a page read took, each with its parts.
pub(crate) type Taken<P> = Vec<(ChangeDigest, P)>;

/// What `changes_with` read: the repository's id its pages gave, and the
/// pull requests it took.
pub(crate) struct Listed<P> {
    pub(crate) repo: u64,
    pub(crate) taken: Taken<P>,
}

impl Paged for Node {
    type Parts = ();
    fn split(self) -> (Node, ()) {
        (self, ())
    }
}

#[derive(Deserialize)]
pub(super) struct Connection<T> {
    #[serde(rename = "totalCount")]
    pub(super) total: u64,
    #[serde(rename = "pageInfo", default)]
    pub(super) page: Option<PageInfo>,
    pub(super) nodes: Vec<T>,
}

#[derive(Deserialize)]
pub(super) struct PageInfo {
    #[serde(rename = "hasNextPage")]
    pub(super) more: bool,
    #[serde(rename = "endCursor")]
    pub(super) cursor: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Who {
    #[serde(rename = "__typename")]
    kind: String,
    login: String,
    #[serde(rename = "databaseId", default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Closing {
    number: u64,
    repository: ClosingRepo,
}

#[derive(Deserialize)]
struct ClosingRepo {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(rename = "nameWithOwner")]
    name: String,
}

/// One pull request as GitHub's question gives it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Node {
    pub(crate) number: u64,
    title: String,
    /// Asked only with bodies.
    #[serde(default)]
    body: Option<String>,
    state: String,
    is_draft: bool,
    is_cross_repository: bool,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    base_ref_oid: String,
    created_at: String,
    pub(super) updated_at: String,
    merged_at: Option<String>,
    closed_at: Option<String>,
    last_edited_at: Option<String>,
    additions: u32,
    deletions: u32,
    changed_files: u32,
    mergeable: String,
    merge_state_status: String,
    url: String,
    author_association: String,
    author: Option<Who>,
    editor: Option<Who>,
    merged_by: Option<Who>,
    /// None when the answer has no `mergeCommit`, `Some(None)` when it is
    /// null: GitHub may hold no merge commit for a merged pull request.
    #[serde(default, deserialize_with = "present")]
    merge_commit: Option<Option<Oid>>,
    labels: Connection<Label>,
    closing_issues_references: Connection<Closing>,
}

/// A field the answer holds, null or not, as `Some`; serde's default
/// leaves a missing one None.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// How GitHub's `authorAssociation` stands the author to the project: an
/// owner, a member of the owning organisation, a collaborator, or an
/// account with none of these (a contributor, a first-timer, a mannequin,
/// none). A word GitHub adds is `Unknown`, never one of these.
pub(crate) fn relation(word: &str) -> Relation {
    match word {
        "OWNER" => Relation::Owner,
        "MEMBER" => Relation::Member,
        "COLLABORATOR" => Relation::Collaborator,
        "CONTRIBUTOR" | "FIRST_TIME_CONTRIBUTOR" | "FIRST_TIMER" | "MANNEQUIN" | "NONE" => {
            Relation::Outside
        }
        _ => Relation::Unknown,
    }
}

/// GitHub's closing words: one of them, then an issue, links a pull
/// request to the issue it closes.
const CLOSING: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// The blueprints a pull request's text names with GitHub's closing
/// syntax, in the order it names them, each once: a closing word, a colon
/// or not, then `#n`, `owner/name#n` or the issue's link. `project` is this
/// project's `owner/name`, which is `Ref::Here` in any case. GitHub's
/// rule that a word in code closes nothing is not read here: a text that
/// quotes its closing words in code says it closes them.
pub(crate) fn says_closes(text: &str, project: &str) -> Vec<Ref<BlueprintNo>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<Ref<BlueprintNo>> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let word = word.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        // `fixes:#3` holds the issue in the same word as the closing word.
        let (keyword, rest) = match word.split_once(':') {
            Some((k, r)) => (k, Some(r).filter(|r| !r.is_empty())),
            None => (word, None),
        };
        if !CLOSING.iter().any(|c| c.eq_ignore_ascii_case(keyword)) {
            continue;
        }
        let Some(target) = rest.or_else(|| words.get(i + 1).copied()) else {
            continue;
        };
        let target = target.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
        if let Some(r) = issue_ref(target, project)
            && !out.contains(&r)
        {
            out.push(r);
        }
    }
    out
}

/// An issue as a closing word names it: `#n`, `owner/name#n`, or
/// `https://github.com/owner/name/issues/n`.
fn issue_ref(target: &str, project: &str) -> Option<Ref<BlueprintNo>> {
    let (repo, number) = match target.strip_prefix("https://github.com/") {
        Some(path) => {
            let mut parts = path.split('/');
            let (owner, name, issues, n) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            if issues != "issues" || parts.next().is_some() {
                return None;
            }
            (Some(format!("{owner}/{name}")), n)
        }
        None => {
            let (repo, n) = target.split_once('#')?;
            let repo = (!repo.is_empty()).then(|| repo.to_owned());
            if repo
                .as_deref()
                .is_some_and(|r| r.split('/').count() != 2 || r.split('/').any(str::is_empty))
            {
                return None;
            }
            (repo, n)
        }
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) || number.starts_with('0') {
        return None;
    }
    let no = BlueprintNo::new(number.parse().ok()?)?;
    Some(match repo {
        Some(r) if !r.eq_ignore_ascii_case(project) => Ref::Elsewhere {
            project: ProjectName::new(r),
            item: ItemName::new(no.get().to_string()),
        },
        _ => Ref::Here(no),
    })
}

/// What `changes` reads of a pull request to filter it, beside its digest.
pub(crate) struct Read {
    pub(crate) digest: ChangeDigest,
    author: Option<AccountId>,
    merged: Option<At>,
}

pub(super) fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

pub(super) fn at(text: &str) -> Result<At, Outcome> {
    crate::app::epoch_of(text)
        .and_then(|t| i64::try_from(t).ok())
        .map(At::new)
        .ok_or_else(malformed)
}

fn at_maybe(text: Option<&str>) -> Result<Option<At>, Outcome> {
    text.map(at).transpose()
}

/// An account of GraphQL's answer, by `account_of`: its `__typename` and
/// `databaseId` decide whether it is the factory's bot account, `bot`.
pub(super) fn account(a: Option<Who>, bot: Option<u64>) -> Option<Account> {
    a.map(|a| account_of(&a.login, Some(&a.kind), a.id, bot))
}

/// A part of a pull request read whole: more than one page of it is
/// `Unread(Cut)`, a total under what it holds `Unread(Inconsistent)`.
fn whole<T>(part: Connection<T>) -> Result<Vec<T>, Outcome> {
    let held = part.nodes.len() as u64;
    match part.total {
        t if t == held => Ok(part.nodes),
        t if t > held => Err(Outcome::Unread(Unread::Cut)),
        _ => Err(Outcome::Unread(Unread::Inconsistent)),
    }
}

/// One pull request read whole, in the port's words. `here` is the
/// repository's id, so a closed issue of this project is `Ref::Here`;
/// `project` its `owner/name`, which a body's closing words name it by;
/// `bot` the user id of the App's bot account, if the site knows it. A
/// body asked is read without our markers, and what it says it closes is
/// read from what is left.
pub(crate) fn read_node(
    n: Node,
    here: u64,
    project: &str,
    bot: Option<u64>,
) -> Result<ChangeDigest, Outcome> {
    read_whole(n, here, project, bot).map(|r| r.digest)
}

pub(crate) fn read_whole(
    n: Node,
    here: u64,
    project: &str,
    bot: Option<u64>,
) -> Result<Read, Outcome> {
    let no = ChangeNo::new(n.number).ok_or_else(malformed)?;
    let merged = at_maybe(n.merged_at.as_deref())?;
    let state = match n.state.as_str() {
        "OPEN" => ChangeState::Open,
        "MERGED" => ChangeState::Merged {
            at: merged.ok_or_else(malformed)?,
            by: account(n.merged_by, bot),
            // A null merge commit is None; a missing one does not read.
            commit: n
                .merge_commit
                .ok_or_else(malformed)?
                .map(|c| CommitId::new(c.oid).map_err(|_| malformed()))
                .transpose()?,
        },
        "CLOSED" => ChangeState::Closed {
            at: at_maybe(n.closed_at.as_deref())?.ok_or_else(malformed)?,
        },
        _ => return Err(malformed()),
    };
    let mut digest = ChangeDigest::new(
        no,
        state,
        Branch::new(n.head_ref_name).map_err(|_| malformed())?,
        CommitId::new(n.head_ref_oid).map_err(|_| malformed())?,
        Branch::new(n.base_ref_name).map_err(|_| malformed())?,
        CommitId::new(n.base_ref_oid).map_err(|_| malformed())?,
        at(&n.created_at)?,
        at(&n.updated_at)?,
        WebLink::new(n.url).map_err(|_| malformed())?,
    );
    let author = account(n.author, bot);
    let author_id = author.as_ref().and_then(|a| a.id.clone());
    digest.title = n.title;
    digest.author = author;
    digest.author_relation = Some(relation(&n.author_association));
    digest.from_fork = n.is_cross_repository;
    digest.draft = n.is_draft;
    digest.merge_state = mergeable(&n.mergeable, &n.merge_state_status);
    // A label no mark can have is no mark: it is left out.
    digest.marks = whole(n.labels)?
        .into_iter()
        .filter_map(|l| words::mark_of(&l.name))
        .collect();
    let mut closes = Vec::new();
    for c in whole(n.closing_issues_references)? {
        let number = BlueprintNo::new(c.number).ok_or_else(malformed)?;
        closes.push(if c.repository.id == here {
            Ref::Here(number)
        } else {
            Ref::Elsewhere {
                project: ProjectName::new(c.repository.name),
                item: ItemName::new(number.get().to_string()),
            }
        });
    }
    digest.closes = closes;
    let mut size = Size::default();
    size.files = n.changed_files;
    size.added = n.additions;
    size.deleted = n.deletions;
    digest.size = Some(size);
    digest.edited = at_maybe(n.last_edited_at.as_deref())?;
    digest.editor = digest.edited.and_then(|_| account(n.editor, bot));
    if let Some(body) = n.body {
        let text = marker_text::read(&body, None).text;
        digest.says_closes = says_closes(&text, project);
        digest.body = Some(text);
    }
    Ok(Read {
        digest,
        author: author_id,
        merged,
    })
}

/// Whether the filter takes a pull request. The states, the branch and
/// the labels were asked of GitHub, and are held again here.
fn takes(f: &ChangeFilter, me: Option<&AccountId>, r: &Read) -> bool {
    let d = &r.digest;
    let state = matches!(
        (f.states, &d.state),
        (ChangeStates::All, _)
            | (ChangeStates::Open, ChangeState::Open)
            | (ChangeStates::Merged, ChangeState::Merged { .. })
            | (ChangeStates::Closed, ChangeState::Closed { .. })
    );
    let author = match &f.author {
        None => true,
        Some(Author::Me) => me.is_some() && r.author.as_ref() == me,
        Some(Author::Account(id)) => r.author.as_ref() == Some(id),
    };
    let carries = |m: &Mark| d.marks.contains(m);
    state
        && author
        && f.carrying.iter().all(carries)
        && f.head.as_ref().is_none_or(|h| d.head == *h)
        && (f.closing.is_empty()
            || d.closes
                .iter()
                .any(|c| matches!(c, Ref::Here(n) if f.closing.contains(n))))
        && f.merged_since
            .is_none_or(|since| r.merged.is_some_and(|m| m >= since))
        && f.updated_since.is_none_or(|since| d.updated >= since)
        && (f.numbers.is_empty() || f.numbers.contains(&d.no))
}

/// The most numbers one question asks for: a page.
const NUMBERS_PER_QUESTION: usize = 100;

/// The question of the pull requests numbered by `$n0`.. `$n<count-1>`,
/// each under its alias `k<i>`, with their bodies when `bodies`: no number
/// is written into the question's text.
pub(crate) fn numbers_query(count: usize, bodies: bool) -> String {
    let decls: String = (0..count).map(|i| format!(", $n{i}: Int!")).collect();
    let fields = node_fields(bodies);
    let each: Vec<String> = (0..count)
        .map(|i| format!("{}: pullRequest(number: $n{i}) {{ {fields} }}", alias(i)))
        .collect();
    format!(
        "query($owner: String!, $name: String!{decls}) {{ repository(owner: $owner, name: $name) {{ databaseId {} }} }}",
        each.join(" ")
    )
}

/// The variables of the question of `numbers` on `owner/name`.
pub(crate) fn numbers_vars(owner: &str, name: &str, numbers: &[ChangeNo]) -> Vec<(String, Var)> {
    let mut vars = vec![
        ("owner".to_owned(), Var::Text(owner.to_owned())),
        ("name".to_owned(), Var::Text(name.to_owned())),
    ];
    vars.extend(
        numbers
            .iter()
            .enumerate()
            .map(|(i, n)| (format!("n{i}"), Var::Int(n.get()))),
    );
    vars
}

/// The alias of the `i`th number asked.
fn alias(i: usize) -> String {
    format!("k{i}")
}

#[derive(Deserialize)]
struct NumbersAnswer {
    data: Option<NumbersData>,
    #[serde(default)]
    errors: Vec<PathError>,
}

#[derive(Deserialize)]
struct NumbersData {
    repository: Option<NumbersRepo>,
}

#[derive(Deserialize)]
struct NumbersRepo {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(flatten)]
    pulls: std::collections::HashMap<String, Option<Node>>,
}

#[derive(Deserialize)]
struct PathError {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    path: Vec<serde_json::Value>,
}

impl Handle {
    /// Read to the end, to one past the bound, or `PAGES_MAX` pages: past
    /// the bound or those pages, `Unread(Cut)`. In the order of their
    /// numbers. A filter that asks for bodies asks each page for them.
    pub(crate) fn changes_of(
        &mut self,
        filter: &ChangeFilter,
        bound: Bound,
    ) -> Result<Whole<ChangeDigest>, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let project = format!("{owner}/{name}");
        if !filter.numbers.is_empty() && !matches!(filter.author, Some(Author::Me)) {
            return self.by_numbers(filter, bound, &project);
        }
        let (query, ask) = changes_ask(&owner, &name, filter)?;
        let (_, taken) = self.pulls_paged::<Node>(filter, bound, &query, ask, PAGES_MAX)?;
        Ok(Whole::new(taken.into_iter().map(|(d, ())| d).collect()))
    }

    /// `changes_of` with `parts` asked of each pull request in the same
    /// question, `page` a page, each pull request with its parts as `N`
    /// reads them. The pages stop at the same thousand pull requests as
    /// `changes_of`'s. None for a filter of numbers, which `changes_of`
    /// asks by number and not in pages.
    pub(crate) fn changes_with<N: Paged>(
        &mut self,
        filter: &ChangeFilter,
        bound: Bound,
        page: usize,
        parts: &str,
    ) -> Result<Option<Listed<N::Parts>>, Outcome> {
        if !filter.numbers.is_empty() && !matches!(filter.author, Some(Author::Me)) {
            return Ok(None);
        }
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let (query, ask) = pulls_ask(&owner, &name, filter, page, parts)?;
        let pages = u32::try_from((PAGES_MAX as usize * PAGE).div_ceil(page.max(1)))
            .map_err(|_| malformed())?;
        self.pulls_paged::<N>(filter, bound, &query, ask, pages)
            .map(|(repo, taken)| Some(Listed { repo, taken }))
    }

    /// The pages of `query`, as `changes_of` reads them, at most
    /// `pages_max`, and the repository's id they give.
    fn pulls_paged<N: Paged>(
        &mut self,
        filter: &ChangeFilter,
        bound: Bound,
        query: &str,
        mut ask: ChangesAsk,
        pages_max: u32,
    ) -> Result<(u64, Taken<N::Parts>), Outcome> {
        let project = format!("{}/{}", self.shared.owner, self.shared.name);
        let mut taken = Vec::new();
        let mut numbers = BTreeSet::new();
        let mut cursors = BTreeSet::new();
        let mut total = None;
        let mut repo_id = None;
        let since = since(filter);
        for pages in 1.. {
            let data: Data<N> = self.graphql_read(query, &ask)?;
            let me = match (&filter.author, data.viewer) {
                (Some(Author::Me), Some(v)) => {
                    Some(AccountId::new(v.id.ok_or_else(malformed)?.to_string()))
                }
                (Some(Author::Me), None) => return Err(malformed()),
                _ => None,
            };
            let repo = data.repository.ok_or_else(malformed)?;
            if *repo_id.get_or_insert(repo.id) != repo.id {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let list = repo.pulls;
            if *total.get_or_insert(list.total) != list.total {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let page = list.page.ok_or_else(malformed)?;
            if page.more && list.nodes.is_empty() {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let mut older = false;
            for node in list.nodes {
                let (node, parts) = node.split();
                if !numbers.insert(node.number) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let read = read_whole(node, repo.id, &project, self.shared.bot())?;
                if since.is_some_and(|t| read.digest.updated < t) {
                    older = true;
                    break;
                }
                if takes(filter, me.as_ref(), &read) {
                    taken.push((read.digest, parts));
                    if taken.len() > bound.get() as usize {
                        return Err(Outcome::Unread(Unread::Cut));
                    }
                }
            }
            if older {
                break;
            }
            match (page.more, page.cursor) {
                (false, _) if numbers.len() as u64 == list.total => break,
                (false, _) => return Err(Outcome::Unread(Unread::Inconsistent)),
                (true, None) => return Err(malformed()),
                (true, Some(c)) if !cursors.insert(c.clone()) => {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                (true, Some(_)) if pages >= pages_max => {
                    return Err(Outcome::Unread(Unread::Cut));
                }
                (true, Some(c)) => ask.after(&c),
            }
        }
        taken.sort_by_key(|(d, _)| d.no);
        Ok((repo_id.unwrap_or_default(), taken))
    }
}

/// One page of the code host's delta: the pull requests in it, and where
/// the next page starts when there is one.
pub(crate) struct DeltaPage {
    pub(crate) changes: Vec<ChangeDigest>,
    pub(crate) next: Option<String>,
}

/// The question of one page of the code host's delta: every pull request,
/// oldest updated first. A pull request that changes while the pages are
/// read moves to the end, past where they are, so none is lost; one read
/// twice is the delta's to skip. No total is asked: the list may grow
/// while it is read.
pub(crate) fn delta_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $after: String) {{ repository(owner: $owner, name: $name) {{ databaseId pullRequests(first: {PAGE}, after: $after, states: [OPEN, CLOSED, MERGED], orderBy: {{field: UPDATED_AT, direction: ASC}}) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ {} }} }} }} }}",
        node_fields(false)
    )
}

/// The variables of one page of the delta's question.
#[derive(Serialize)]
pub(crate) struct DeltaAsk<'a> {
    pub(crate) owner: &'a str,
    pub(crate) name: &'a str,
    pub(crate) after: Option<&'a str>,
}

#[derive(Deserialize)]
struct DeltaData {
    repository: Option<DeltaRepo>,
}

#[derive(Deserialize)]
struct DeltaRepo {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(rename = "pullRequests")]
    pulls: DeltaList,
}

#[derive(Deserialize)]
struct DeltaList {
    #[serde(rename = "pageInfo")]
    page: PageInfo,
    nodes: Vec<Node>,
}

impl Handle {
    /// The page of the code host's delta after `after`, the first with
    /// none, through slice 4's mapping of a pull request.
    pub(crate) fn delta_page(&mut self, after: Option<&str>) -> Result<DeltaPage, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let project = format!("{owner}/{name}");
        let ask = DeltaAsk {
            owner: &owner,
            name: &name,
            after,
        };
        let data: DeltaData = self.graphql_read(&delta_query(), &ask)?;
        let repo = data.repository.ok_or_else(malformed)?;
        let changes = repo
            .pulls
            .nodes
            .into_iter()
            .map(|n| read_whole(n, repo.id, &project, self.shared.bot()).map(|r| r.digest))
            .collect::<Result<Vec<_>, _>>()?;
        let next = match (repo.pulls.page.more, repo.pulls.page.cursor) {
            (false, _) => None,
            (true, Some(c)) => Some(c),
            (true, None) => return Err(malformed()),
        };
        Ok(DeltaPage { changes, next })
    }
}

impl Handle {
    /// A filter of numbers asks for those pull requests alone, a page of
    /// numbers a question, rather than reading every pull request to find
    /// them: the ports' "in one question where the site allows". A number
    /// GitHub holds no pull request of narrows, as a filter does: GitHub
    /// names it in a `NOT_FOUND` error of its alias, and it is not taken.
    /// Any other error fails the read, and so does a null no error names.
    fn by_numbers(
        &mut self,
        filter: &ChangeFilter,
        bound: Bound,
        project: &str,
    ) -> Result<Whole<ChangeDigest>, Outcome> {
        self.graphql_allowed()?;
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut numbers = filter.numbers.clone();
        numbers.sort();
        numbers.dedup();
        let mut taken = Vec::new();
        for chunk in numbers.chunks(NUMBERS_PER_QUESTION) {
            self.within()?;
            let doc = numbers_query(chunk.len(), filter.bodies);
            let mut ask = Ask::new(Method::POST, GRAPHQL);
            ask.body = Some(body(&doc, &numbers_vars(&owner, &name, chunk)));
            let answer = self.send_as_actor(Asked::Query, ask)?;
            let read: NumbersAnswer =
                serde_json::from_slice(&answer.body).unwrap_or(NumbersAnswer {
                    data: None,
                    errors: Vec::new(),
                });
            let aliases: Vec<String> = (0..chunk.len()).map(alias).collect();
            let absent: Option<Vec<&str>> = read
                .errors
                .iter()
                .map(|e| match (e.kind.as_deref(), e.path.as_slice()) {
                    (Some("NOT_FOUND"), [_, a]) => {
                        a.as_str().filter(|a| aliases.iter().any(|x| x == a))
                    }
                    _ => None,
                })
                .collect();
            match &absent {
                // Every error names a number asked that GitHub holds no
                // pull request of: the rest of the answer is judged whole.
                Some(names) if !names.is_empty() && answer.status == 200 => {
                    let whole = crate::Answer {
                        status: answer.status,
                        headers: answer.headers.clone(),
                        body: bytes::Bytes::from_static(br#"{"data":{}}"#),
                    };
                    self.judged(&whole, Asked::Query)?;
                }
                _ => self.judged(&answer, Asked::Query)?,
            }
            let absent = absent.unwrap_or_default();
            let mut repo = read.data.and_then(|d| d.repository).ok_or_else(malformed)?;
            for (i, no) in chunk.iter().enumerate() {
                let a = alias(i);
                let named = absent.contains(&a.as_str());
                match (repo.pulls.remove(&a).ok_or_else(malformed)?, named) {
                    (None, true) => {}
                    (Some(node), false) => {
                        if node.number != no.get() {
                            return Err(Outcome::Unread(Unread::Inconsistent));
                        }
                        let read = read_whole(node, repo.id, project, self.shared.bot())?;
                        if takes(filter, None, &read) {
                            taken.push(read.digest);
                        }
                    }
                    (Some(_), true) | (None, false) => return Err(malformed()),
                }
            }
            if taken.len() > bound.get() as usize {
                return Err(Outcome::Unread(Unread::Cut));
            }
        }
        taken.sort_by_key(|d| d.no);
        Ok(Whole::new(taken))
    }
}
