//! `Interim`: the engineer's old GitHub reads behind the ports, so the
//! engineer reads through `ports::blocking` and the code host and tickets
//! traits while the adapter's own handles (I4, slices 4 and 5) are not
//! built yet. It goes with the wiring pull request that gives the engineer
//! the adapter's GitHub site; nothing else may take it up.
//!
//! It answers three reads, each as the App's agent client did before:
//! - `CodeHost::changes` for the changes merged since a time, from the
//!   closed list `Client::merged_pulls` reads, cut past the bound or past
//!   the client's pages of closed pull requests, and for one change by
//!   number with its body;
//! - `CodeHost::change`, from the pull request, its files and its review
//!   comments, each review comment a review of its own whose verdict is
//!   unknown, so it is never read as an approval;
//! - `Tickets::list` for the open tickets carrying one mark, from the
//!   issue list with that label, pull requests left out.
//!
//! Every other call, and any other filter, is `Refused(Unsupported)`. A
//! failure keeps the client's text on standard error, one line, and answers
//! `Unavailable { Server, sent: Maybe }`: the old path names no outcome.
//! Each request is bounded by the client's own time limit.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tehas_ports::{
    Access, Account, AccountId, AccountKind, Actor, At, Blocker, BlueprintWrites, Blueprints,
    Board, Bound, Branch, Change, ChangeDelta, ChangeDigest, ChangeEvent, ChangeFilter, ChangeNo,
    ChangeState, ChangeStates, ChangeToken, ChangedFile, Checks, Cite, Cites, ClosedTicket,
    CodeHost, CodeHostWrites, Comment, CommentId, CommitId, Compared, Cursor, Depth, Did, Edit,
    Facts, FileName, Filed, Filter, Got, HappenedKind, Identity, Item, Kind, Login, Mark, MarkHeld,
    MarkerKey, MarkerKind, MeterRow, Outcome, Part, Passing, PortName, Realm, Refusal, Release,
    Remote, RepoPath, Report, Reports, Rev, Review, ReviewNote, Revision, Scope, Sent, Site, Size,
    Tag, TagName, Target, TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey,
    TicketState, TicketWrites, Tickets, Took, Unread, Verdict, WebLink, Whole, Window, WithCloser,
    Within,
};
use tokio::runtime::Handle as Runtime;

use crate::{Client, encoded, split_repo};

/// The engineer's actor: the App's client is an agent's.
const AGENT: Actor = Actor::Ours(Scope::Agent);

/// The `Site` of one repository over the App's agent client. Built on the
/// program's runtime, whose handle drives its requests from a pass's
/// blocking thread.
#[derive(Clone)]
pub struct Interim {
    client: Arc<Client>,
    repo: String,
    rt: Runtime,
    new_issue: WebLink,
}

impl Interim {
    /// The site of `repo` (`owner/name`) over `client`, which must be an
    /// agent's (`Client::as_agent`). Built inside the program's runtime.
    pub fn over(client: Arc<Client>, repo: &str) -> Result<Arc<dyn Site>, String> {
        split_repo(repo)?;
        let rt = Runtime::try_current()
            .map_err(|_| "the interim site is built on the program's runtime".to_owned())?;
        let new_issue = WebLink::new(format!("https://github.com/{repo}/issues/new"))
            .map_err(|e| format!("{repo}: {e}"))?;
        Ok(Arc::new(Interim {
            client,
            repo: repo.to_owned(),
            rt,
            new_issue,
        }))
    }

    fn handle(&self, by: &Actor, port: PortName) -> Got<Old> {
        if *by != AGENT {
            return Err(Outcome::Forbidden);
        }
        Ok(Old {
            site: self.clone(),
            port,
            reports: Vec::new(),
        })
    }
}

fn unsupported<T>() -> Got<T> {
    Err(Outcome::Refused(Refusal::Unsupported))
}

impl Site for Interim {
    fn realms(&self) -> &[Realm] {
        &[Realm::CodeHost, Realm::Tickets]
    }

    fn tickets(&self, by: &Actor, _: tehas_ports::Caller) -> Got<Box<dyn Tickets + Send>> {
        Ok(Box::new(self.handle(by, PortName::Tickets)?))
    }

    fn ticket_writes(
        &self,
        _: &Actor,
        _: tehas_ports::Caller,
    ) -> Got<Box<dyn TicketWrites + Send>> {
        unsupported()
    }

    fn blueprints(&self, _: &Actor, _: tehas_ports::Caller) -> Got<Box<dyn Blueprints + Send>> {
        unsupported()
    }

    fn blueprint_writes(
        &self,
        _: &Actor,
        _: tehas_ports::Caller,
    ) -> Got<Box<dyn BlueprintWrites + Send>> {
        unsupported()
    }

    fn code_host(&self, by: &Actor, _: tehas_ports::Caller) -> Got<Box<dyn CodeHost + Send>> {
        Ok(Box::new(self.handle(by, PortName::CodeHost)?))
    }

    fn code_host_writes(
        &self,
        _: &Actor,
        _: tehas_ports::Caller,
    ) -> Got<Box<dyn CodeHostWrites + Send>> {
        unsupported()
    }

    fn identity(&self, _: &Actor, _: tehas_ports::Caller) -> Got<Box<dyn Identity + Send>> {
        unsupported()
    }

    fn board(&self, _: &Actor, _: tehas_ports::Caller) -> Got<Box<dyn Board + Send>> {
        unsupported()
    }

    fn meter(&self) -> Vec<MeterRow> {
        Vec::new()
    }

    fn mark_name(&self, mark: &Mark) -> String {
        super::words::mark_name(mark)
    }

    /// The same site: each request is bounded by the client's time limit.
    fn until(&self, _: At) -> Arc<dyn Site> {
        Arc::new(self.clone())
    }
}

/// A handle of the interim site, for one pass.
struct Old {
    site: Interim,
    port: PortName,
    reports: Vec<Report>,
}

impl Old {
    /// `work` run to its end on the program's runtime, its failure said on
    /// standard error and answered as a passing failure.
    fn run<T>(&mut self, work: impl Future<Output = Result<T, String>>) -> Got<T> {
        match self.site.rt.block_on(work) {
            Ok(v) => Ok(v),
            Err(e) => {
                eprintln!("{}: GitHub: {e}", self.site.client.http.agent);
                Err(self.report(Outcome::Unavailable {
                    why: Passing::Server,
                    sent: Sent::Maybe,
                }))
            }
        }
    }

    fn report(&mut self, outcome: Outcome) -> Outcome {
        match self.reports.iter_mut().find(|r| r.outcome == outcome) {
            Some(r) => r.calls += 1,
            None => {
                let mut r = Report::new(self.port, outcome.clone());
                r.calls = 1;
                self.reports.push(r);
            }
        }
        outcome
    }

    /// `items` whole, or `Unread(Cut)` past `bound`.
    fn whole<T>(&mut self, items: Vec<T>, bound: Bound) -> Got<Whole<T>> {
        if items.len() > bound.get() as usize {
            return Err(self.report(Outcome::Unread(Unread::Cut)));
        }
        Ok(Whole::new(items))
    }

    fn malformed(&mut self) -> Outcome {
        self.report(Outcome::Unread(Unread::Malformed))
    }

    fn pull(&mut self, no: ChangeNo) -> Got<RestPull> {
        let (client, repo) = (Arc::clone(&self.site.client), self.site.repo.clone());
        let what = format!("pull request {}", no.get());
        let body = self.run(async move {
            let token = client.act_token(&repo).await?;
            client
                .call(
                    &token,
                    crate::Method::GET,
                    &format!("/repos/{repo}/pulls/{}", no.get()),
                    None,
                    &[200],
                    &what,
                )
                .await
        })?;
        serde_json::from_slice(&body).map_err(|_| self.malformed())
    }

    /// Every item of a REST list that reads as `T`; one that does not is
    /// left out, as the old reads left it out.
    fn list<T: DeserializeOwned>(&mut self, first: String, what: String) -> Got<Vec<T>> {
        let (client, repo) = (Arc::clone(&self.site.client), self.site.repo.clone());
        let items = self.run(async move { client.list(&repo, &first, &what).await })?;
        Ok(items
            .into_iter()
            .filter_map(|i| serde_json::from_value(i).ok())
            .collect())
    }
}

impl Reports for Old {
    fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }
}

impl Cites for Old {
    fn cite(&self, _: &Cite) -> String {
        String::new()
    }

    fn link(&self, _: &Cite) -> Option<WebLink> {
        None
    }
}

/// A pull request as GitHub's REST answers name it: what the digest and
/// the change read, no more.
#[derive(Deserialize)]
struct RestPull {
    number: u64,
    html_url: String,
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    head: RestRef,
    base: RestRef,
    #[serde(default)]
    user: Option<RestUser>,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    closed_at: Option<String>,
    #[serde(default)]
    merge_commit_sha: Option<String>,
    #[serde(default)]
    changed_files: Option<u64>,
    #[serde(default)]
    additions: Option<u64>,
    #[serde(default)]
    deletions: Option<u64>,
    #[serde(default)]
    review_comments: Option<u64>,
}

#[derive(Deserialize)]
struct RestRef {
    #[serde(rename = "ref")]
    name: String,
    sha: String,
}

#[derive(Deserialize)]
struct RestUser {
    login: String,
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct RestFile {
    filename: String,
    #[serde(default)]
    additions: u64,
    #[serde(default)]
    deletions: u64,
}

#[derive(Deserialize)]
struct RestComment {
    #[serde(default)]
    user: Option<RestUser>,
    #[serde(default)]
    path: Option<String>,
    body: String,
    #[serde(default)]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct RestIssue {
    number: u64,
    #[serde(default)]
    title: String,
    html_url: String,
    created_at: String,
    updated_at: String,
    /// Present on a pull request, which the issue list holds too.
    #[serde(default)]
    pull_request: Option<serde::de::IgnoredAny>,
}

/// One of GitHub's times, as the ports' time.
fn at(t: &str) -> Option<At> {
    let secs = crate::app::epoch_of(t)?;
    Some(At::new(i64::try_from(secs).ok()?))
}

/// A count as the ports keep it, held at their most.
fn count(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The account of a REST `user`, as REST names it. Never `Ours`: the
/// interim knows no bot id to compare, and the login decides nothing.
fn account(user: &RestUser) -> Account {
    let kind = match user.kind.as_deref() {
        Some("Bot") => AccountKind::Bot,
        Some("User") => AccountKind::Person,
        _ => AccountKind::Unknown,
    };
    let mut a = Account::new(Realm::CodeHost, Login::new(user.login.as_str()), kind);
    a.id = user.id.map(|id| AccountId::new(id.to_string()));
    a
}

/// A pull request as a digest, with its body when `bodies`. None when a
/// field the digest needs does not read: the old reads left such a pull
/// request out too.
fn digest(p: &RestPull, bodies: bool) -> Option<ChangeDigest> {
    let merged = p.merged_at.as_deref().and_then(at);
    let closed = p.closed_at.as_deref().and_then(at);
    let state = match (merged, closed) {
        (Some(merged), _) => ChangeState::Merged {
            at: merged,
            by: None,
            commit: CommitId::new(p.merge_commit_sha.as_deref()?).ok()?,
        },
        (None, Some(closed)) => ChangeState::Closed { at: closed },
        (None, None) => ChangeState::Open,
    };
    let mut d = ChangeDigest::new(
        ChangeNo::new(p.number)?,
        state,
        Branch::new(p.head.name.as_str()).ok()?,
        CommitId::new(p.head.sha.as_str()).ok()?,
        Branch::new(p.base.name.as_str()).ok()?,
        CommitId::new(p.base.sha.as_str()).ok()?,
        at(&p.created_at)?,
        at(&p.updated_at)?,
        WebLink::new(p.html_url.as_str()).ok()?,
    );
    d.title = p.title.clone().unwrap_or_default();
    d.author = p.user.as_ref().map(account);
    d.draft = p.draft;
    if let Some(files) = p.changed_files {
        let mut size = Size::default();
        size.files = count(files);
        size.added = p.additions.map_or(0, count);
        size.deleted = p.deletions.map_or(0, count);
        d.size = Some(size);
    }
    if bodies {
        d.body = Some(p.body.clone().unwrap_or_default());
    }
    Some(d)
}

/// What the old reads asked of a change list: the merged changes since a
/// time, or one change with its body.
enum Asked {
    MergedSince(At),
    One(ChangeNo),
}

#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn asked(filter: &ChangeFilter) -> Option<Asked> {
    let mut merged = ChangeFilter::default();
    merged.states = ChangeStates::Merged;
    merged.merged_since = filter.merged_since;
    if filter.merged_since.is_some() && *filter == merged {
        return filter.merged_since.map(Asked::MergedSince);
    }
    let [no] = filter.numbers[..] else {
        return None;
    };
    let mut one = ChangeFilter::default();
    one.states = ChangeStates::All;
    one.numbers = vec![no];
    one.bodies = true;
    (*filter == one).then_some(Asked::One(no))
}

impl CodeHost for Old {
    fn facts(&mut self) -> Got<Facts> {
        unsupported()
    }

    fn branch(&mut self, _: &Branch) -> Got<Option<CommitId>> {
        unsupported()
    }

    fn compare(&mut self, _: &CommitId, _: &CommitId) -> Got<Compared> {
        unsupported()
    }

    fn file(&mut self, _: &RepoPath, _: &Rev, _: u64) -> Got<Vec<u8>> {
        unsupported()
    }

    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        match asked(filter) {
            Some(Asked::MergedSince(since)) => {
                let (client, repo) = (Arc::clone(&self.site.client), self.site.repo.clone());
                let pulls =
                    self.run(async move { client.merged_pulls(&repo, since.secs()).await })?;
                // Past the client's pages: cut, as a list past the bound is.
                let Some(pulls) = pulls else {
                    return Err(self.report(Outcome::Unread(Unread::Cut)));
                };
                let digests = pulls
                    .into_iter()
                    .filter_map(|p| serde_json::from_value::<RestPull>(p).ok())
                    .filter_map(|p| digest(&p, false))
                    .collect();
                self.whole(digests, bound)
            }
            Some(Asked::One(no)) => {
                let pull = self.pull(no)?;
                let d = digest(&pull, true).ok_or_else(|| self.malformed())?;
                self.whole(vec![d], bound)
            }
            None => unsupported(),
        }
    }

    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
        let pull = self.pull(no)?;
        // A pull request with no title does not read, as before.
        if pull.title.is_none() {
            return Err(self.malformed());
        }
        let digest = digest(&pull, true).ok_or_else(|| self.malformed())?;
        let most = u64::from(bound.get());
        // Past the bound by GitHub's own counts: nothing more is asked.
        if pull.changed_files.is_some_and(|n| n > most)
            || pull.review_comments.is_some_and(|n| n > most)
        {
            return Err(self.report(Outcome::Unread(Unread::Cut)));
        }
        let path = format!("/repos/{}/pulls/{}", self.site.repo, no.get());
        let what = format!("pull request {}", no.get());
        let files: Vec<RestFile> =
            self.list(format!("{path}/files?"), format!("files of {what}"))?;
        let files: Vec<ChangedFile> = files
            .into_iter()
            .filter_map(|f| {
                let mut c = ChangedFile::new(RepoPath::new(f.filename).ok()?);
                c.added = count(f.additions);
                c.deleted = count(f.deletions);
                Some(c)
            })
            .collect();
        let comments: Vec<RestComment> = self.list(
            format!("{path}/comments?"),
            format!("review comments of {what}"),
        )?;
        let reviews: Vec<Review> = comments
            .into_iter()
            .map(|c| {
                let mut note = ReviewNote::default();
                note.by = c.user.as_ref().map(account);
                note.path = c.path.and_then(|p| RepoPath::new(p).ok());
                note.body = c.body;
                let when = c.created_at.as_deref().and_then(at);
                let mut review = Review::new(Verdict::Unknown, when.unwrap_or(digest.created));
                review.by = note.by.clone();
                review.notes = vec![note];
                review
            })
            .collect();
        let files = self.whole(files, bound)?.into_items();
        let reviews = self.whole(reviews, bound)?.into_items();
        let mut change = Change::new(digest);
        change.body = pull.body.unwrap_or_default();
        change.files = files;
        change.reviews = reviews;
        Ok(change)
    }

    fn changed_files(&mut self, _: ChangeNo, _: Bound) -> Got<Whole<ChangedFile>> {
        unsupported()
    }

    fn activity(&mut self, _: ChangeNo, _: Window) -> Got<Took<ChangeEvent>> {
        unsupported()
    }

    fn checks(&mut self, _: &CommitId, _: Option<&str>) -> Got<Checks> {
        unsupported()
    }

    fn tags(&mut self, _: Bound) -> Got<Whole<Tag>> {
        unsupported()
    }

    fn recent_tags(&mut self, _: NonZeroU32) -> Got<Took<Tag>> {
        unsupported()
    }

    fn resolve_tag(&mut self, _: &TagName) -> Got<CommitId> {
        unsupported()
    }

    fn releases(&mut self, _: Bound) -> Got<Whole<Release>> {
        unsupported()
    }

    fn recent_releases(&mut self, _: NonZeroU32) -> Got<Took<Release>> {
        unsupported()
    }

    fn latest_release(&mut self) -> Got<Option<Release>> {
        unsupported()
    }

    fn release(&mut self, _: &TagName) -> Got<Release> {
        unsupported()
    }

    fn download(&mut self, _: &TagName, _: &FileName, _: u64, _: &mut dyn std::io::Write) -> Did {
        unsupported()
    }

    fn archive(&mut self, _: &CommitId, _: u64, _: &mut dyn std::io::Write) -> Did {
        unsupported()
    }

    fn changed(&mut self, _: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        unsupported()
    }

    fn delta(&mut self, _: Option<&Cursor>, _: Bound) -> Got<ChangeDelta> {
        unsupported()
    }

    fn remote(&mut self, _: Access) -> Got<Remote> {
        unsupported()
    }
}

/// The one mark an open-ticket list may ask for, or None.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn one_open_mark(filter: &Filter) -> Option<&Mark> {
    let [mark] = &filter.carrying[..] else {
        return None;
    };
    let mut want = Filter::default();
    want.open = Some(true);
    want.carrying = vec![mark.clone()];
    (*filter == want).then_some(mark)
}

/// An open issue of a REST list as a digest; None for a pull request or
/// one whose fields do not read.
fn ticket(i: &RestIssue) -> Option<TicketDigest> {
    if i.pull_request.is_some() {
        return None;
    }
    let mut d = TicketDigest::new(
        TicketKey::Number(NonZeroU64::new(i.number)?),
        TicketState::Open,
        at(&i.created_at)?,
        at(&i.updated_at)?,
        Revision::new(i.updated_at.as_str()),
        WebLink::new(i.html_url.as_str()).ok()?,
    );
    d.title.clone_from(&i.title);
    Some(d)
}

impl Tickets for Old {
    fn ticket(&mut self, _: &TicketKey, _: Depth, _: Option<Window>) -> Got<Ticket> {
        unsupported()
    }

    fn what_is(&mut self, _: NonZeroU64) -> Got<Item> {
        unsupported()
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        numbers.iter().map(|n| (*n, unsupported())).collect()
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        let Some(mark) = one_open_mark(filter) else {
            return unsupported();
        };
        let label = super::words::mark_name(mark);
        if label.is_empty() {
            return unsupported();
        }
        let first = format!(
            "/repos/{}/issues?state=open&labels={}",
            self.site.repo,
            encoded(&label)
        );
        let issues: Vec<RestIssue> = self.list(first, format!("open issues labelled {label}"))?;
        let tickets = issues.iter().filter_map(ticket).collect();
        self.whole(tickets, bound)
    }

    fn recent(&mut self, _: &Filter, _: NonZeroU32) -> Got<Took<TicketDigest>> {
        unsupported()
    }

    fn recently_closed(&mut self, _: NonZeroU32) -> Got<Took<ClosedTicket>> {
        unsupported()
    }

    fn count(&mut self, _: &Filter) -> Got<u64> {
        unsupported()
    }

    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        keys.iter().map(|k| (k.clone(), unsupported())).collect()
    }

    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        keys.iter().map(|k| (k.clone(), unsupported())).collect()
    }

    fn history(
        &mut self,
        _: &TicketKey,
        _: Window,
        _: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        unsupported()
    }

    fn notes(&mut self, _: &TicketKey, _: Window) -> Got<Took<Comment>> {
        unsupported()
    }

    fn note_edits(&mut self, _: &CommentId, _: Bound) -> Got<Whole<Edit>> {
        unsupported()
    }

    fn blockers(&mut self, _: &TicketKey) -> Got<Whole<Blocker>> {
        unsupported()
    }

    fn parts(&mut self, _: &TicketKey) -> Got<Whole<Part>> {
        unsupported()
    }

    fn closed_since(&mut self, _: At, _: Bound) -> Got<Whole<ClosedTicket>> {
        unsupported()
    }

    fn search(
        &mut self,
        _: &str,
        _: Within,
        _: Option<bool>,
        _: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        unsupported()
    }

    fn filed_by(&mut self, _: &AccountId, _: At, _: Bound) -> Got<Whole<Filed>> {
        unsupported()
    }

    fn find_marked(
        &mut self,
        _: &Mark,
        _: &MarkerKind,
        _: &MarkerKey,
        _: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        unsupported()
    }

    fn kinds(&mut self) -> Got<Whole<Kind>> {
        unsupported()
    }

    fn marks(&mut self, _: Bound) -> Got<Whole<MarkHeld>> {
        unsupported()
    }

    fn targets(&mut self, _: Bound) -> Got<Whole<Target>> {
        unsupported()
    }

    fn members(&mut self, _: &TargetId, _: Bound) -> Got<Whole<TicketDigest>> {
        unsupported()
    }

    fn changed(&mut self, _: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        unsupported()
    }

    fn delta(&mut self, _: Option<&Cursor>, _: Bound) -> Got<TicketDelta> {
        unsupported()
    }

    fn new_ticket_link(&self, _: &str, _: &str) -> WebLink {
        self.site.new_issue.clone()
    }
}

#[cfg(test)]
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
mod tests {
    use serde_json::json;
    use tehas_ports::State;

    use super::*;

    /// Pull request 9, merged, with `edit` made to GitHub's answer first.
    fn read(
        edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
    ) -> Option<RestPull> {
        let mut v = json!({"number": 9, "html_url": "https://github.com/acme/web/pull/9",
               "title": "T", "body": "B", "draft": false,
               "head": {"ref": "feature/issue-5-x", "sha": "1111111"},
               "base": {"ref": "main", "sha": "2222222"},
               "user": {"login": "acme-industry[bot]", "id": 7, "type": "Bot"},
               "created_at": "2026-11-09T07:00:00Z", "updated_at": "2026-11-09T09:00:00Z",
               "merged_at": "2026-11-09T08:00:00Z", "closed_at": "2026-11-09T08:00:00Z",
               "merge_commit_sha": "3333333", "changed_files": 2, "additions": 5,
               "deletions": 1});
        if let Some(o) = v.as_object_mut() {
            edit(o);
        }
        serde_json::from_value(v).ok()
    }

    #[test]
    fn a_merged_pull_request_reads_as_a_digest() {
        let p = read(|_| {}).unwrap();
        let d = digest(&p, false).unwrap();
        assert_eq!(d.no.get(), 9);
        assert!(matches!(d.state, ChangeState::Merged { at, .. } if at.secs() == 1_794_211_200));
        assert_eq!(d.head.as_str(), "feature/issue-5-x");
        assert_eq!(d.link.as_str(), "https://github.com/acme/web/pull/9");
        let author = d.author.clone().unwrap();
        assert_eq!(author.login.as_str(), "acme-industry[bot]");
        // The login decides nothing: an account of the old path is never ours.
        assert_eq!(author.kind, AccountKind::Bot);
        assert_eq!(d.size.map(|s| s.files), Some(2));
        assert_eq!(d.body, None);
        assert_eq!(digest(&p, true).unwrap().body.as_deref(), Some("B"));
    }

    #[test]
    fn a_pull_request_missing_what_a_digest_needs_does_not_read() {
        for field in ["number", "html_url", "created_at", "updated_at"] {
            let p = read(|o| {
                o.insert(field.to_owned(), json!(null));
            });
            assert!(p.is_none_or(|p| digest(&p, false).is_none()), "{field}");
        }
        let p = read(|o| {
            o.insert("head".to_owned(), json!({"ref": "x", "sha": "not a sha"}));
        });
        assert!(digest(&p.unwrap(), false).is_none());
        let closed = read(|o| {
            o.insert("merged_at".to_owned(), json!(null));
        });
        assert!(matches!(
            digest(&closed.unwrap(), false).unwrap().state,
            ChangeState::Closed { .. }
        ));
    }

    #[test]
    fn only_the_engineers_two_change_lists_are_answered() {
        let since = At::new(100);
        let mut merged = ChangeFilter::default();
        merged.states = ChangeStates::Merged;
        merged.merged_since = Some(since);
        assert!(matches!(asked(&merged), Some(Asked::MergedSince(at)) if at == since));
        let mut wider = merged.clone();
        wider.bodies = true;
        assert!(asked(&wider).is_none());

        let no = ChangeNo::new(9).unwrap();
        let mut one = ChangeFilter::default();
        one.states = ChangeStates::All;
        one.numbers = vec![no];
        one.bodies = true;
        assert!(matches!(asked(&one), Some(Asked::One(n)) if n == no));
        one.numbers.push(ChangeNo::new(10).unwrap());
        assert!(asked(&one).is_none());
        assert!(asked(&ChangeFilter::default()).is_none());
    }

    #[test]
    fn only_open_tickets_of_one_mark_are_listed_and_pull_requests_are_left_out() {
        let finding = Mark::State(State::Proposal);
        let mut open = Filter::default();
        open.open = Some(true);
        open.carrying = vec![finding.clone()];
        assert_eq!(one_open_mark(&open), Some(&finding));
        let mut any = open.clone();
        any.open = None;
        assert_eq!(one_open_mark(&any), None);
        assert_eq!(one_open_mark(&Filter::default()), None);

        let issue = json!({"number": 3, "title": "A finding",
                           "html_url": "https://github.com/acme/backlog/issues/3",
                           "created_at": "2026-11-09T07:00:00Z",
                           "updated_at": "2026-11-09T09:00:00Z"});
        let read = |v| serde_json::from_value::<RestIssue>(v).unwrap();
        assert_eq!(ticket(&read(issue.clone())).unwrap().title, "A finding");
        let mut a_pull = issue;
        a_pull["pull_request"] = json!({"url": "x"});
        assert!(ticket(&read(a_pull)).is_none());
    }
}
