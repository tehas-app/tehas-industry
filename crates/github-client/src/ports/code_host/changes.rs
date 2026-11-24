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

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tehas_ports::{
    Account, AccountId, At, Author, BlueprintNo, Bound, Branch, ChangeDigest, ChangeFilter,
    ChangeNo, ChangeState, ChangeStates, CommitId, ItemName, Mark, Mergeable, NotMergeable,
    Outcome, ProjectName, Ref, Refusal, Relation, Size, Unread, WebLink, Whole,
};

use super::super::identity::account_of;
use super::super::site::Handle;
use super::super::words;

/// The most pages one `changes` reads: a thousand pull requests. A list
/// longer than that is `Unread(Cut)`, as a bound is.
pub(crate) const PAGES_MAX: u32 = 10;

/// The question of one page of pull requests, with the account asking
/// when `me`, newest updated first when `newest`, else oldest made first.
pub(crate) fn changes_query(me: bool, newest: bool) -> String {
    let viewer = if me { "viewer { databaseId } " } else { "" };
    let order = if newest {
        "{field: UPDATED_AT, direction: DESC}"
    } else {
        "{field: CREATED_AT, direction: ASC}"
    };
    let account = "{ __typename login ... on User { databaseId } ... on Bot { databaseId } }";
    format!(
        "query($owner: String!, $name: String!, $states: [PullRequestState!], $head: String, $labels: [String!], $after: String) {{ {viewer}repository(owner: $owner, name: $name) {{ databaseId pullRequests(first: 100, after: $after, headRefName: $head, labels: $labels, states: $states, orderBy: {order}) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ number title state isDraft isCrossRepository headRefName headRefOid baseRefName baseRefOid createdAt updatedAt mergedAt closedAt lastEditedAt additions deletions changedFiles mergeable mergeStateStatus url authorAssociation author {account} editor {account} mergedBy {account} mergeCommit {{ oid }} labels(first: 100) {{ totalCount nodes {{ name }} }} closingIssuesReferences(first: 100) {{ totalCount nodes {{ number repository {{ databaseId nameWithOwner }} }} }} }} }} }} }}"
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
        changes_query(
            matches!(filter.author, Some(Author::Me)),
            since(filter).is_some(),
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
struct Data {
    #[serde(default)]
    viewer: Option<Viewer>,
    repository: Option<Repo>,
}

#[derive(Deserialize)]
struct Viewer {
    #[serde(rename = "databaseId")]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Repo {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(rename = "pullRequests")]
    pulls: Connection<Node>,
}

#[derive(Deserialize)]
struct Connection<T> {
    #[serde(rename = "totalCount")]
    total: u64,
    #[serde(rename = "pageInfo", default)]
    page: Option<PageInfo>,
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct PageInfo {
    #[serde(rename = "hasNextPage")]
    more: bool,
    #[serde(rename = "endCursor")]
    cursor: Option<String>,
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
    number: u64,
    title: String,
    state: String,
    is_draft: bool,
    is_cross_repository: bool,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    base_ref_oid: String,
    created_at: String,
    updated_at: String,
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
    merge_commit: Option<Oid>,
    labels: Connection<Label>,
    closing_issues_references: Connection<Closing>,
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

/// What `changes` reads of a pull request to filter it, beside its digest.
pub(crate) struct Read {
    pub(crate) digest: ChangeDigest,
    author: Option<AccountId>,
    merged: Option<At>,
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

fn at(text: &str) -> Result<At, Outcome> {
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
fn account(a: Option<Who>, bot: Option<u64>) -> Option<Account> {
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
/// `bot` the user id of the App's bot account, if the site knows it.
pub(crate) fn read_node(n: Node, here: u64, bot: Option<u64>) -> Result<Read, Outcome> {
    let no = ChangeNo::new(n.number).ok_or_else(malformed)?;
    let merged = at_maybe(n.merged_at.as_deref())?;
    let state = match n.state.as_str() {
        "OPEN" => ChangeState::Open,
        "MERGED" => ChangeState::Merged {
            at: merged.ok_or_else(malformed)?,
            by: account(n.merged_by, bot),
            commit: n
                .merge_commit
                .and_then(|c| CommitId::new(c.oid).ok())
                .ok_or_else(malformed)?,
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

impl Handle {
    /// Read to the end, to one past the bound, or `PAGES_MAX` pages: past
    /// the bound or those pages, `Unread(Cut)`. In the order of their
    /// numbers. A filter that asks for bodies is not answered yet.
    pub(crate) fn changes_of(
        &mut self,
        filter: &ChangeFilter,
        bound: Bound,
    ) -> Result<Whole<ChangeDigest>, Outcome> {
        if filter.bodies {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let (query, mut ask) = changes_ask(&owner, &name, filter)?;
        let mut taken = Vec::new();
        let mut numbers = BTreeSet::new();
        let mut cursors = BTreeSet::new();
        let mut total = None;
        let since = since(filter);
        for pages in 1.. {
            let data: Data = self.graphql_read(&query, &ask)?;
            let me = match (&filter.author, data.viewer) {
                (Some(Author::Me), Some(v)) => {
                    Some(AccountId::new(v.id.ok_or_else(malformed)?.to_string()))
                }
                (Some(Author::Me), None) => return Err(malformed()),
                _ => None,
            };
            let repo = data.repository.ok_or_else(malformed)?;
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
                if !numbers.insert(node.number) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let read = read_node(node, repo.id, self.shared.bot())?;
                if since.is_some_and(|t| read.digest.updated < t) {
                    older = true;
                    break;
                }
                if takes(filter, me.as_ref(), &read) {
                    taken.push(read.digest);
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
                (true, Some(_)) if pages >= PAGES_MAX => {
                    return Err(Outcome::Unread(Unread::Cut));
                }
                (true, Some(c)) => ask.after(&c),
            }
        }
        taken.sort_by_key(|d| d.no);
        Ok(Whole::new(taken))
    }
}
