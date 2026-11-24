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
//! one second never stall it, and none is given twice. A mark may name a
//! second with no items yet: everything of that second is read again, as
//! an index brought over from 1.x starts (`resume_cursor`). The change
//! delta's cursor keeps the page of GitHub's list it resumes at too, so a
//! long history is read a part a pass, never all of it again.
//!
//! The comments are one REST list for both deltas, read by time: each page
//! asks from the last time the page before ended at, so a comment edited
//! while the list is read is never lost. A comment of the other kind, or
//! one whose address names no item of this project (a renamed or moved
//! repository), is passed over and moves the mark past it, so a busy list
//! never stalls the delta; one of another project is reported once. A
//! list cut by the most pages a pass reads says `more`, never fails. The
//! cursor is the adapter's text: one it did not write is
//! `Refused(Invalid)` before any request.

use serde::Deserialize;
use tehas_ports::{
    At, BlueprintChange, BlueprintDelta, BlueprintNo, Bound, ChangeDelta, ChangeDigest, ChangeNo,
    Comment, CommentId, Cursor, Got, Outcome, Refusal, TicketChange, TicketDelta, TicketDigest,
    TicketState, WebLink,
};

use super::board::stamp;
use super::code_host::changes::DeltaPage;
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
pub enum Of {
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
/// requests) and the comments, and for the change delta the page of
/// GitHub's list its items resume at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    of: Of,
    items: Option<Mark>,
    comments: Option<Mark>,
    page: Option<String>,
}

/// The cursor of a delta that has read nothing past `items` and
/// `comments`: each list from that second, everything of that second
/// again. What a store that kept 1.x's times starts the deltas at. I4
/// slice 23 makes it private or removes it, once no 1.x index is left to
/// bring over.
pub fn resume_cursor(of: Of, items: Option<At>, comments: Option<At>) -> Cursor {
    let mark = |t: Option<At>| {
        t.map(|t| Mark {
            at: t.secs(),
            seen: Vec::new(),
        })
    };
    Place {
        of,
        items: mark(items),
        comments: mark(comments),
        page: None,
    }
    .cursor()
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
                page: None,
            });
        };
        let invalid = Outcome::Refused(Refusal::Invalid);
        let parts: Vec<&str> = from.as_str().split(' ').collect();
        let [version, word, items, comments, page] = parts.as_slice() else {
            return Err(invalid);
        };
        if *version != VERSION || *word != of.word() {
            return Err(invalid);
        }
        let items = items.strip_prefix("i=").ok_or(invalid.clone())?;
        let comments = comments.strip_prefix("c=").ok_or(invalid.clone())?;
        let page = match page.strip_prefix("p=").ok_or(invalid.clone())? {
            "-" => None,
            p if of == Of::Changes && page_ok(p) => Some(p.to_owned()),
            _ => return Err(invalid),
        };
        Ok(Place {
            of,
            items: mark_of(items).ok_or(invalid.clone())?,
            comments: mark_of(comments).ok_or(invalid)?,
            page,
        })
    }

    /// The cursor of this place.
    pub(crate) fn cursor(&self) -> Cursor {
        Cursor::new(format!(
            "{VERSION} {} i={} c={} p={}",
            self.of.word(),
            mark_text(self.items.as_ref()),
            mark_text(self.comments.as_ref()),
            self.page.as_deref().unwrap_or("-")
        ))
    }
}

/// Whether `text` may be a page of GitHub's list as its cursor names
/// one: base64, as GitHub writes its cursors, and not long.
fn page_ok(text: &str) -> bool {
    (1..=256).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-'))
}

/// A list's mark from its text: `-` for none, else `<second>:<ids>`, the
/// ids decimal with commas between, none of them twice; no ids is that
/// second with none taken yet.
fn mark_of(text: &str) -> Option<Option<Mark>> {
    if text == "-" {
        return Some(None);
    }
    let (at, ids) = text.split_once(':')?;
    let at = decimal(at)?;
    let mut seen = Vec::new();
    for id in ids.split(',').filter(|_| !ids.is_empty()) {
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

/// One change of a list, by when GitHub last saw it change: a value to
/// give, or None for one passed over (another kind, another project),
/// which the mark still moves past.
struct Entry<T> {
    at: i64,
    id: u64,
    value: Option<T>,
}

/// What a list read held past its mark, oldest first, and whether it was
/// read to its end; one cut by the most pages a pass reads has more.
struct Listed<T> {
    entries: Vec<Entry<T>>,
    ended: bool,
}

/// What the change delta's read held: the pull requests, the page each is
/// on, and the page to resume at when every one is taken.
type ChangesRead = (Listed<ChangeDigest>, Vec<Option<String>>, Option<String>);

/// What `take` gave: each list's values, whether more wait, and how many
/// entries of the items it went past.
struct Took<A, B> {
    items: Vec<A>,
    comments: Vec<B>,
    more: bool,
    items_past: usize,
}

/// Up to `bound` values of the two lists, oldest first, an item before a
/// comment of the same second, each mark moved past what it went past
/// (passed-over entries too, which count toward no bound), and whether
/// more wait: a value left, or a list not read to its end. A page that
/// gives nothing never says more, as tehas's delta law holds: the marks
/// still moved past what was passed over, so the next delta reads on.
fn take<A, B>(
    place: &mut Place,
    items: Listed<A>,
    comments: Listed<B>,
    bound: Bound,
) -> Took<A, B> {
    let more_unread = !items.ended || !comments.ended;
    let mut items = items.entries.into_iter().peekable();
    let mut comments = comments.entries.into_iter().peekable();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let max = bound.get() as usize;
    let mut items_past = 0;
    let mut more = false;
    loop {
        let item_first = match (items.peek(), comments.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(i), Some(c)) => i.at <= c.at,
        };
        let gives = if item_first {
            items.peek().is_some_and(|e| e.value.is_some())
        } else {
            comments.peek().is_some_and(|e| e.value.is_some())
        };
        if gives && a.len() + b.len() >= max {
            more = true;
            break;
        }
        if item_first {
            let Some(e) = items.next() else { break };
            advance(&mut place.items, e.at, e.id);
            items_past += 1;
            a.extend(e.value);
        } else {
            let Some(e) = comments.next() else { break };
            advance(&mut place.comments, e.at, e.id);
            b.extend(e.value);
        }
    }
    let gave = !a.is_empty() || !b.is_empty();
    Took {
        items: a,
        comments: b,
        more: more || (more_unread && gave),
        items_past,
    }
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

/// The REST path of the project's issue comments from `since`, oldest
/// updated first.
fn comments_path(owner: &str, name: &str, since: Option<&str>) -> String {
    let mut path = format!(
        "/repos/{owner}/{name}/issues/comments?sort=updated&direction=asc&per_page={PER_PAGE}"
    );
    if let Some(t) = since {
        path.push_str(&format!("&since={t}"));
    }
    path
}

/// The comments one page of the REST list holds at most.
const PER_PAGE: usize = 100;

impl Handle {
    /// The comments of the REST list past `mark`, oldest first: `issues`
    /// takes those on issues and passes over those on pull requests, else
    /// the other way. Read page by page by time, each page from the time
    /// the page before ended at, so a comment edited meanwhile moves later
    /// and is read there; a page all of one second goes on by GitHub's
    /// next page, since asking from the same second would answer it again.
    /// Read until more than `enough` are held, the list ends, or the most
    /// pages a pass reads.
    fn comments_since(
        &mut self,
        mark: Option<&Mark>,
        issues: bool,
        enough: usize,
    ) -> Got<Listed<(On, Comment)>> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut from = mark.map(|m| m.at);
        let mut path = comments_path(&owner, &name, since(mark)?.as_deref());
        let root = self.api_root();
        let mut entries: Vec<Entry<(On, Comment)>> = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        let mut given = 0;
        let mut foreign = false;
        for _ in 0..PAGES_MAX {
            let answer = self.rest_get(path.clone())?;
            let page: Vec<RestComment> = read(&answer.body)?;
            let full = page.len() >= PER_PAGE;
            let first = match page.first() {
                Some(c) => Some(at(&c.updated_at)?.secs()),
                None => None,
            };
            let mut last = None;
            for c in page {
                let updated = at(&c.updated_at)?.secs();
                last = Some(updated);
                // Read again from a second already read: once is enough.
                if !ids.insert(c.id) || !fresh(mark, updated, c.id) {
                    continue;
                }
                let value = match on_of(&c.html_url, &owner, &name, c.id) {
                    Some(on) if matches!(on, On::Issue(_)) == issues => {
                        given += 1;
                        Some((on, self.rest_comment(&c, on)?))
                    }
                    Some(_) => None,
                    None => {
                        // Not this project's address: passed over, and
                        // said once a read.
                        if !foreign {
                            foreign = true;
                            self.report(&INCONSISTENT);
                        }
                        None
                    }
                };
                entries.push(Entry {
                    at: updated,
                    id: c.id,
                    value,
                });
            }
            if given > enough {
                oldest_first(&mut entries);
                return Ok(Listed {
                    entries,
                    ended: false,
                });
            }
            let next = match last {
                _ if !full => None,
                // A page all of one second goes on by GitHub's next page.
                Some(t) if Some(t) != first && Some(t) != from => {
                    from = Some(t);
                    Some(comments_path(
                        &owner,
                        &name,
                        Some(&stamp(At::new(t)).ok_or(MALFORMED)?),
                    ))
                }
                _ => next_page(&answer, &root)?,
            };
            match next {
                Some(next) => path = next,
                None => {
                    oldest_first(&mut entries);
                    return Ok(Listed {
                        entries,
                        ended: true,
                    });
                }
            }
        }
        oldest_first(&mut entries);
        Ok(Listed {
            entries,
            ended: false,
        })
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

    /// The pull requests past `place`'s mark, oldest updated first, from
    /// the page its cursor resumes at, each with the page it is on; and
    /// the page to resume at when every one is taken. Read until more than
    /// `enough` are held, the list ends, or the most pages a pass reads.
    fn changes_from(&mut self, place: &Place, enough: usize) -> Got<ChangesRead> {
        let mark = place.items.as_ref();
        let mut after = place.page.clone();
        let mut entries = Vec::new();
        let mut pages = Vec::new();
        let mut numbers = std::collections::BTreeSet::new();
        for _ in 0..PAGES_MAX {
            let DeltaPage { changes, next } = self.delta_page(after.as_deref())?;
            for d in changes {
                let (no, updated) = (d.no.get(), d.updated.secs());
                if !numbers.insert(no) || !fresh(mark, updated, no) {
                    continue;
                }
                entries.push(Entry {
                    at: updated,
                    id: no,
                    value: Some(d),
                });
                pages.push(after.clone());
            }
            match next {
                // The last page is read again next time, for what changes
                // after it.
                None => {
                    return Ok((
                        Listed {
                            entries,
                            ended: true,
                        },
                        pages,
                        after,
                    ));
                }
                Some(c) => {
                    after = Some(c);
                    if entries.len() > enough {
                        break;
                    }
                }
            }
        }
        Ok((
            Listed {
                entries,
                ended: false,
            },
            pages,
            after,
        ))
    }

    /// `CodeHost::delta`: the pull requests and the comments on them.
    pub(crate) fn change_delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        let mut place = Place::of(Of::Changes, from)?;
        let enough = bound.get() as usize;
        let (changes, pages, resume) = self.changes_from(&place, enough)?;
        let comments = self.comments_since(place.comments.as_ref(), false, enough)?;
        let took = take(&mut place, changes, comments, bound);
        // Resume at the page of the first pull request not taken, or past
        // every page read.
        place.page = match pages.get(took.items_past) {
            Some(page) => page.clone(),
            None => resume,
        };
        let mut delta = ChangeDelta::new(place.cursor());
        delta.changes = took.items;
        delta.comments = took
            .comments
            .into_iter()
            .filter_map(|(on, c)| match on {
                On::Change(n) => ChangeNo::new(n).map(|no| (no, c)),
                On::Issue(_) => None,
            })
            .collect();
        delta.more = took.more;
        Ok(delta)
    }
}

impl Items {
    /// The issues past `mark`, oldest first, read until more than
    /// `enough` are held, the list ends, or the most pages a pass reads.
    fn issues_since(&mut self, mark: Option<&Mark>, enough: usize) -> Got<Listed<IssueRead>> {
        let question = issues_question();
        let since = since(mark)?;
        let mut cursor: Option<String> = None;
        let mut entries: Vec<Entry<IssueRead>> = Vec::new();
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
                entries.push(Entry {
                    at: updated,
                    id: node.number,
                    value: Some(IssueRead {
                        digest,
                        body: node.body,
                        closed,
                    }),
                });
            }
            if entries.len() > enough {
                break;
            }
            match next {
                Some(c) => cursor = Some(c),
                None => {
                    oldest_first(&mut entries);
                    return Ok(Listed {
                        entries,
                        ended: true,
                    });
                }
            }
        }
        oldest_first(&mut entries);
        Ok(Listed {
            entries,
            ended: false,
        })
    }

    /// `Tickets::delta`: the issues alone; their notes are the
    /// blueprints' comments.
    pub(crate) fn ticket_delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        let mut place = Place::of(Of::Tickets, from)?;
        let issues = self.issues_since(place.items.as_ref(), bound.get() as usize)?;
        let none: Listed<()> = Listed {
            entries: Vec::new(),
            ended: true,
        };
        let took = take(&mut place, issues, none, bound);
        let mut delta = TicketDelta::new(place.cursor());
        delta.tickets = took
            .items
            .into_iter()
            .map(|i| {
                let text = marker_text::read(&i.body, i.digest.key.same_item()).text;
                let mut change = TicketChange::new(i.digest);
                change.text = text;
                change.closed = i.closed;
                change
            })
            .collect();
        delta.more = took.more;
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
        let took = take(&mut place, issues, comments, bound);
        let mut delta = BlueprintDelta::new(place.cursor());
        delta.blueprints = took
            .items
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
        delta.comments = took
            .comments
            .into_iter()
            .filter_map(|(on, c)| match on {
                On::Issue(n) => BlueprintNo::new(n).map(|no| (no, c)),
                On::Change(_) => None,
            })
            .collect();
        delta.more = took.more;
        Ok(delta)
    }
}
