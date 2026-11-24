//! The three deltas on GitHub (slice 14): `Tickets::delta`,
//! `Blueprints::delta` and `CodeHost::delta`. Each reads what GitHub last
//! saw change since a cursor, oldest first, and takes a page of at most the
//! bound across its two lists, so a long history spreads over passes.
//!
//! - Tickets: the project's issues, by GraphQL's `issues` filtered by
//!   `since`. Their notes are none: on GitHub a ticket and its blueprint
//!   are one item, and its comments are the blueprint's.
//! - Blueprints: the same issues, and the comments on issues from REST's
//!   list of the project's issue comments.
//! - Changes: the pull requests, through `changes`' pages and mapping, and
//!   the comments on pull requests from the same REST list (tehas's N8).
//!
//! GitHub's `since` takes what changed at that second too, so the cursor
//! keeps, for each list, the second it got to and the items it took in
//! that second: the next delta skips those alone. Many items changed in
//! one second never stall it, and none is given twice. The cursor is the
//! adapter's text: one it did not write is `Refused(Invalid)` before any
//! request.

use serde::Deserialize;
use tehas_ports::{
    At, BlueprintChange, BlueprintDelta, BlueprintNo, Bound, ChangeDelta, ChangeDigest, ChangeNo,
    Comment, CommentId, Cursor, Got, Outcome, Refusal, TicketChange, TicketDelta, TicketDigest,
    TicketState, WebLink,
};

use super::board::stamp;
use super::identity::{account_of, read};
use super::issue_reads::{INCONSISTENT, Items, MALFORMED, Page, Var, at, project_vars, revision};
use super::marker_text;
use super::site::Handle;
use super::tickets::{DigestNode, digest_fields};

/// The version of the cursor's text.
const VERSION: &str = "v1";

/// The most pages one list of a delta reads before it says it cannot.
const PAGES_MAX: usize = 100;

/// Which delta a cursor is of, so one delta's cursor is never read as
/// another's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Of {
    Tickets,
    Blueprints,
    Changes,
}

impl Of {
    fn word(self) -> &'static str {
        match self {
            Of::Tickets => "tickets",
            Of::Blueprints => "blueprints",
            Of::Changes => "changes",
        }
    }
}

/// How far one list got: the second of the last change taken, and the
/// items taken in that second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    at: i64,
    seen: Vec<u64>,
}

/// How far a delta got, each of its two lists: the items (issues or pull
/// requests) and the comments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    of: Of,
    items: Option<Mark>,
    comments: Option<Mark>,
}

impl Place {
    /// The place a cursor names, the start with none. A text the adapter
    /// did not write for this delta is `Refused(Invalid)`.
    pub(crate) fn of(of: Of, from: Option<&Cursor>) -> Got<Place> {
        let Some(from) = from else {
            return Ok(Place {
                of,
                items: None,
                comments: None,
            });
        };
        let invalid = Outcome::Refused(Refusal::Invalid);
        let parts: Vec<&str> = from.as_str().split(' ').collect();
        let [version, word, items, comments] = parts.as_slice() else {
            return Err(invalid);
        };
        if *version != VERSION || *word != of.word() {
            return Err(invalid);
        }
        let items = items.strip_prefix("i=").ok_or(invalid.clone())?;
        let comments = comments.strip_prefix("c=").ok_or(invalid.clone())?;
        Ok(Place {
            of,
            items: mark_of(items).ok_or(invalid.clone())?,
            comments: mark_of(comments).ok_or(invalid)?,
        })
    }

    /// The cursor of this place.
    pub(crate) fn cursor(&self) -> Cursor {
        Cursor::new(format!(
            "{VERSION} {} i={} c={}",
            self.of.word(),
            mark_text(self.items.as_ref()),
            mark_text(self.comments.as_ref())
        ))
    }
}

/// A list's mark from its text: `-` for none, else `<second>:<ids>`, the
/// ids decimal with commas between, none of them twice.
fn mark_of(text: &str) -> Option<Option<Mark>> {
    if text == "-" {
        return Some(None);
    }
    let (at, ids) = text.split_once(':')?;
    let at = decimal(at)?;
    let mut seen = Vec::new();
    for id in ids.split(',') {
        let id = decimal(id)?;
        if seen.contains(&id) {
            return None;
        }
        seen.push(id);
    }
    Some(Some(Mark {
        at: i64::try_from(at).ok()?,
        seen,
    }))
}

/// Digits alone, no leading zero but `0` itself.
fn decimal(text: &str) -> Option<u64> {
    let ok = !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    ok.then(|| text.parse().ok()).flatten()
}

fn mark_text(mark: Option<&Mark>) -> String {
    match mark {
        None => "-".to_owned(),
        Some(m) => {
            let ids: Vec<String> = m.seen.iter().map(u64::to_string).collect();
            format!("{}:{}", m.at, ids.join(","))
        }
    }
}

/// Whether a change at `at` of item `id` is past `mark`: later, or in its
/// second and not taken then.
fn fresh(mark: Option<&Mark>, at: i64, id: u64) -> bool {
    mark.is_none_or(|m| at > m.at || (at == m.at && !m.seen.contains(&id)))
}

/// `mark` moved past a change taken at `at` of item `id`, taken in order.
fn advance(mark: &mut Option<Mark>, at: i64, id: u64) {
    match mark {
        Some(m) if m.at == at => m.seen.push(id),
        _ => {
            *mark = Some(Mark { at, seen: vec![id] });
        }
    }
}

/// The time a list is read from: its mark's second, as GitHub writes it.
fn since(mark: Option<&Mark>) -> Got<Option<String>> {
    mark.map(|m| stamp(At::new(m.at)).ok_or(MALFORMED))
        .transpose()
}

/// One change of a list, by when GitHub last saw it change.
struct Entry<T> {
    at: i64,
    id: u64,
    value: T,
}

/// Up to `bound` of the two lists, oldest first, an item before a comment
/// of the same second, each mark moved past what it took, and whether
/// more wait. Each list holds only changes past its mark, oldest first.
fn take<A, B>(
    place: &mut Place,
    items: Vec<Entry<A>>,
    comments: Vec<Entry<B>>,
    bound: Bound,
) -> (Vec<A>, Vec<B>, bool) {
    let mut items = items.into_iter().peekable();
    let mut comments = comments.into_iter().peekable();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let max = bound.get() as usize;
    while a.len() + b.len() < max {
        let item_first = match (items.peek(), comments.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(i), Some(c)) => i.at <= c.at,
        };
        if item_first {
            let Some(e) = items.next() else { break };
            advance(&mut place.items, e.at, e.id);
            a.push(e.value);
        } else {
            let Some(e) = comments.next() else { break };
            advance(&mut place.comments, e.at, e.id);
            b.push(e.value);
        }
    }
    let more = items.peek().is_some() || comments.peek().is_some();
    (a, b, more)
}

/// Sorted oldest first, the lower id first in one second.
fn oldest_first<T>(entries: &mut [Entry<T>]) {
    entries.sort_by(|x, y| x.at.cmp(&y.at).then(x.id.cmp(&y.id)));
}

/// The question of a page of the project's issues GitHub last saw change
/// at or after `$since`, oldest first.
pub(crate) fn issues_question() -> String {
    format!(
        "query($owner: String!, $name: String!, $since: DateTime, $cursor: String) {{ repository(owner: $owner, name: $name) {{ issues(first: 100, after: $cursor, orderBy: {{field: UPDATED_AT, direction: ASC}}, filterBy: {{since: $since}}) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ number {} }} }} }} }}",
        digest_fields()
    )
}

#[derive(Deserialize)]
struct Issues {
    issues: Page<DigestNode>,
}

/// An issue as a delta reads it: its digest and its text as GitHub holds
/// it, markers included.
struct IssueRead {
    digest: TicketDigest,
    body: String,
    closed: Option<At>,
}

/// Where a comment of the REST list sits, read from its page's address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum On {
    Issue(u64),
    Change(u64),
}

/// A comment of REST's list of the project's issue comments.
#[derive(Deserialize)]
struct RestComment {
    id: u64,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    user: Option<RestUser>,
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize)]
struct RestUser {
    login: String,
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

/// What a comment's page address says it is on: this project's issue or
/// pull request, `.../<owner>/<name>/issues/<n>#issuecomment-<id>` or
/// `.../pull/<n>#...`. Anything else does not read.
pub(crate) fn on_of(url: &str, owner: &str, name: &str, id: u64) -> Option<On> {
    let (path, anchor) = url.split_once('#')?;
    if anchor != format!("issuecomment-{id}") {
        return None;
    }
    let mut back = path.rsplit('/');
    let n = decimal(back.next()?)?;
    let kind = back.next()?;
    let repo = back.next()?;
    let who = back.next()?;
    if !repo.eq_ignore_ascii_case(name) || !who.eq_ignore_ascii_case(owner) || n == 0 {
        return None;
    }
    match kind {
        "issues" => Some(On::Issue(n)),
        "pull" => Some(On::Change(n)),
        _ => None,
    }
}

/// The address of the next page a `Link` header names, as a path under
/// `root`; None after the last. A next page on another host does not read.
fn next_page(answer: &crate::Answer, root: &str) -> Got<Option<String>> {
    let Some(link) = answer.headers.get("link") else {
        return Ok(None);
    };
    let link = link.to_str().map_err(|_| MALFORMED)?;
    let next = link.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| {
            url.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        })
    });
    match next {
        None => Ok(None),
        Some(url) => url
            .strip_prefix(root.trim_end_matches('/'))
            .filter(|p| p.starts_with('/'))
            .map(|p| Some(p.to_owned()))
            .ok_or(MALFORMED),
    }
}

impl Handle {
    /// The comments of the REST list past `mark` that are `want`'s
    /// (`On::Issue` or `On::Change`, by kind), oldest first, read until
    /// more than `enough` are held or the list ends.
    fn comments_since(
        &mut self,
        mark: Option<&Mark>,
        issues: bool,
        enough: usize,
    ) -> Got<Vec<Entry<(On, Comment)>>> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut path = format!(
            "/repos/{owner}/{name}/issues/comments?sort=updated&direction=asc&per_page=100"
        );
        if let Some(t) = since(mark)? {
            path.push_str(&format!("&since={t}"));
        }
        let root = self.api_root();
        let mut out: Vec<Entry<(On, Comment)>> = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for _ in 0..PAGES_MAX {
            let answer = self.rest_get(path.clone())?;
            let page: Vec<RestComment> = read(&answer.body)?;
            for c in page {
                // A comment edited while the pages are read moves to the
                // end of the list and may come twice: once is enough.
                if !ids.insert(c.id) {
                    continue;
                }
                let on = on_of(&c.html_url, &owner, &name, c.id).ok_or(MALFORMED)?;
                if matches!(on, On::Issue(_)) != issues {
                    continue;
                }
                let updated = at(&c.updated_at)?.secs();
                if !fresh(mark, updated, c.id) {
                    continue;
                }
                let comment = self.rest_comment(&c, on)?;
                out.push(Entry {
                    at: updated,
                    id: c.id,
                    value: (on, comment),
                });
            }
            if out.len() > enough {
                break;
            }
            match next_page(&answer, &root)? {
                Some(next) => path = next,
                None => {
                    oldest_first(&mut out);
                    return Ok(out);
                }
            }
        }
        if out.is_empty() {
            return Err(INCONSISTENT);
        }
        oldest_first(&mut out);
        Ok(out)
    }

    /// A REST comment in the ports' words, as the blueprint's comments are
    /// read: its markers apart from its body, its author by `account_of`.
    /// REST names no editor: an edited comment's editor is None, and its
    /// edit time is when GitHub last saw it change.
    fn rest_comment(&self, c: &RestComment, on: On) -> Got<Comment> {
        let body = c.body.clone().unwrap_or_default();
        let item = match on {
            On::Issue(n) => Some(BlueprintNo::new(n).ok_or(MALFORMED)?),
            On::Change(_) => None,
        };
        let text = marker_text::read(&body, item);
        let created = at(&c.created_at)?;
        let updated = at(&c.updated_at)?;
        let link = WebLink::new(c.html_url.clone()).map_err(|_| MALFORMED)?;
        let mut comment = Comment::new(
            CommentId::new(c.id.to_string()),
            created,
            revision(&[&body]),
            link,
        );
        comment.author = c
            .user
            .as_ref()
            .map(|u| account_of(&u.login, u.kind.as_deref(), u.id, self.shared.bot()));
        comment.edited = (updated > created).then_some(updated);
        comment.body = text.text;
        comment.markers = text.markers;
        Ok(comment)
    }

    /// `CodeHost::delta`: the pull requests and the comments on them.
    pub(crate) fn change_delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        let mut place = Place::of(Of::Changes, from)?;
        let mark = place.items.clone();
        let since = mark.as_ref().map(|m| At::new(m.at));
        let mut changes: Vec<Entry<ChangeDigest>> = self
            .changes_since(since)?
            .into_iter()
            .filter(|d| fresh(mark.as_ref(), d.updated.secs(), d.no.get()))
            .map(|d| Entry {
                at: d.updated.secs(),
                id: d.no.get(),
                value: d,
            })
            .collect();
        oldest_first(&mut changes);
        let comments = self.comments_since(place.comments.as_ref(), false, bound.get() as usize)?;
        let (changes, comments, more) = take(&mut place, changes, comments, bound);
        let mut delta = ChangeDelta::new(place.cursor());
        delta.changes = changes;
        delta.comments = comments
            .into_iter()
            .filter_map(|(on, c)| match on {
                On::Change(n) => ChangeNo::new(n).map(|no| (no, c)),
                On::Issue(_) => None,
            })
            .collect();
        delta.more = more;
        Ok(delta)
    }
}

impl Items {
    /// The issues past `mark`, oldest first, read until more than
    /// `enough` are held or the list ends.
    fn issues_since(&mut self, mark: Option<&Mark>, enough: usize) -> Got<Vec<Entry<IssueRead>>> {
        let question = issues_question();
        let since = since(mark)?;
        let mut cursor: Option<String> = None;
        let mut out: Vec<Entry<IssueRead>> = Vec::new();
        let mut numbers = std::collections::BTreeSet::new();
        for _ in 0..PAGES_MAX {
            let mut vars = project_vars(self, None);
            vars.push(("since", since.clone().map_or(Var::Null, Var::Text)));
            vars.push(("cursor", cursor.take().map_or(Var::Null, Var::Text)));
            let page = self.query::<Issues, _>(&question, &vars)?.issues;
            let next = page.next()?;
            for node in page.whole()? {
                // An issue changed while the pages are read moves to the
                // end of the list and may come twice: once is enough.
                if !numbers.insert(node.number) {
                    continue;
                }
                let digest = self.digest(&node)?;
                let updated = digest.updated.secs();
                if !fresh(mark, updated, node.number) {
                    continue;
                }
                let closed = node.closed_at.as_deref().map(at).transpose()?;
                out.push(Entry {
                    at: updated,
                    id: node.number,
                    value: IssueRead {
                        digest,
                        body: node.body,
                        closed,
                    },
                });
            }
            if out.len() > enough {
                break;
            }
            match next {
                Some(c) => cursor = Some(c),
                None => {
                    oldest_first(&mut out);
                    return Ok(out);
                }
            }
        }
        if out.is_empty() {
            return Err(INCONSISTENT);
        }
        oldest_first(&mut out);
        Ok(out)
    }

    /// `Tickets::delta`: the issues alone; their notes are the
    /// blueprints' comments.
    pub(crate) fn ticket_delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        let mut place = Place::of(Of::Tickets, from)?;
        let issues = self.issues_since(place.items.as_ref(), bound.get() as usize)?;
        let none: Vec<Entry<()>> = Vec::new();
        let (issues, _, more) = take(&mut place, issues, none, bound);
        let mut delta = TicketDelta::new(place.cursor());
        delta.tickets = issues
            .into_iter()
            .map(|i| {
                let text = marker_text::read(&i.body, i.digest.key.same_item()).text;
                let mut change = TicketChange::new(i.digest);
                change.text = text;
                change.closed = i.closed;
                change
            })
            .collect();
        delta.more = more;
        Ok(delta)
    }

    /// `Blueprints::delta`: the issues and the comments on them.
    pub(crate) fn blueprint_delta(
        &mut self,
        from: Option<&Cursor>,
        bound: Bound,
    ) -> Got<BlueprintDelta> {
        let mut place = Place::of(Of::Blueprints, from)?;
        let enough = bound.get() as usize;
        let issues = self.issues_since(place.items.as_ref(), enough)?;
        let comments = self
            .h
            .comments_since(place.comments.as_ref(), true, enough)?;
        let (issues, comments, more) = take(&mut place, issues, comments, bound);
        let mut delta = BlueprintDelta::new(place.cursor());
        delta.blueprints = issues
            .into_iter()
            .map(|i| {
                let no =
                    BlueprintNo::new(super::tickets::number(&i.digest.key)?).ok_or(MALFORMED)?;
                let text = marker_text::read(&i.body, Some(no));
                let mut change = BlueprintChange::new(no, i.digest.revision.clone());
                change.title = i.digest.title.clone();
                change.body = text.text;
                change.open = i.digest.state == TicketState::Open;
                change.closed = i.closed;
                Ok(change)
            })
            .collect::<Got<Vec<_>>>()?;
        delta.comments = comments
            .into_iter()
            .filter_map(|(on, c)| match on {
                On::Issue(n) => BlueprintNo::new(n).map(|no| (no, c)),
                On::Change(_) => None,
            })
            .collect();
        delta.more = more;
        Ok(delta)
    }
}
