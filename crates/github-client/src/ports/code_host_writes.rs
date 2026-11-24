//! The code host port's writes on GitHub, `CodeHostWrites` (I4, slice 10),
//! on slice 4's handle, so its reads stand beside them.
//!
//! Built: `open_change`, `edit_change`, `mark_change`, `unmark_change`,
//! `comment_change`, `close_change`, `merge`, `tag` and `set_status` here;
//! `propose` in `propose`; `new_release`, `upload` and `publish_release`
//! in `releases`.
//!
//! Every write holds to these rules:
//! - Who: the factory's account or a given token by its scope, as
//!   tehas-ports' fake allows: `Full` every write; `Agent` a change's
//!   talk, marks and close, never a file, a merge, a tag or a release; a
//!   cycle's or a session's (`Cycle`, `Session`) a proposal, a change opened,
//!   edited or commented on; `CycleMerge` those and the merge of a change
//!   the factory's account opened, by tehas's one rule of `Ours` (the
//!   account GitHub types `Bot` whose id is the bot account's). A person's
//!   own standing on GitHub decides for them. The operator's (slice 22b)
//!   opens a change and makes no other write, as the fleet's laptop tool
//!   needs: their standing on GitHub decides that one, as a person's does,
//!   and a merge, a tag or a release is never theirs here. Any other is
//!   `Forbidden` before any request.
//! - Refusals come before any request: a summed text, a way to merge or a
//!   takeover this copy does not know, a mark no label is, a file whose
//!   bytes do not match its sum (`Refused(Invalid)`).
//! - The read before a write asks what the write needs, in one GraphQL
//!   question with its arguments as variables, so a write already made is
//!   done with nothing sent, and a lost race is named before sending. A
//!   proposal alone makes its tree first, when the read cannot tell its
//!   own commit without it (`propose`).
//! - Every request a write sends goes out through `Handle::send_ask`,
//!   which tells the site's read cache before and after it
//!   (`board_cache::around`), and its body is a typed struct sent as JSON
//!   in the request's body, never on a command line, a path or a query.
//! - A write is sent once. One that may have landed (`Unavailable { sent:
//!   Maybe }`) is settled by a read where a read can tell (a close, a mark,
//!   a merge, a tag, a branch, a change opened, a release and its file):
//!   seen done, it is done; not seen, the outcome stays for the caller.
//!   Nothing is sent again.
//! - A 2xx is held to what was asked. GitHub accepts a write from an
//!   account that may not make it and leaves the change as it was: that
//!   is `Forbidden` (`NOT_APPLIED`).

mod propose;
mod releases;

pub(crate) use releases::upload_root;
#[cfg(test)]
pub(crate) use {
    propose::{PROPOSE, ProposeAsk, same_message, written},
    releases::UPLOADS,
};

use serde::{Deserialize, Serialize};
use tehas_ports::{
    AccountKind, Applied, Blobs, BlueprintNo, Body, ChangeFilter, ChangeNo, ChangeStates,
    CodeHostWrites, CommentId, CommitId, Did, FileName, Got, Lost, Mark, Marker, MarkerEdit,
    MergeHow, NewChange, NewRelease, Outcome, Posted, Proposal, ProposalPart, Proposed, Refusal,
    ReleaseId, Scope, Sent, Status, StatusState, Sum, TagName, Unread, WebLink,
};

use super::board_cache::around;
use super::edit_writes::rewritten;
use super::identity::read;
use super::issue_reads::{INCONSISTENT, MALFORMED, Page, Who, account};
use super::marker_text;
use super::marker_write;
use super::pools::Asked;
use super::site::{Cred, Handle};
use super::ticket_writes::{NOT_APPLIED, Name, ends_with_folded, invalid, label_of, unsent};
use super::wire::Ask;
use crate::{Answer, Method, encoded};

/// What a code host write is, for who may make it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Propose,
    OpenChange,
    EditChange,
    MarkChange,
    UnmarkChange,
    CommentChange,
    CloseChange,
    Merge,
    Tag,
    SetStatus,
    NewRelease,
    Upload,
    PublishRelease,
}

/// Whether a scope of the factory's account may make `op`, as tehas-ports'
/// fake allows (its `allowed`). A scope this copy does not know may not.
pub(crate) fn scope_may(scope: Scope, op: Op) -> bool {
    use Op::*;
    match scope {
        Scope::Full => true,
        Scope::Agent => matches!(
            op,
            OpenChange | EditChange | MarkChange | UnmarkChange | CommentChange | CloseChange
        ),
        Scope::Cycle | Scope::Session => {
            matches!(op, Propose | OpenChange | EditChange | CommentChange)
        }
        Scope::CycleMerge => matches!(
            op,
            Propose | OpenChange | EditChange | CommentChange | Merge
        ),
        _ => false,
    }
}

/// The question every write on a change reads first: the pull request's
/// state, text, head, author and labels, and the repository's way to merge
/// by default (`MergeHow::Site`). One page of labels.
pub(crate) const PULL: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { viewerDefaultMergeMethod pullRequest(number: $number) { number state title body url headRefOid isDraft author { __typename login ... on User { databaseId } ... on Bot { databaseId } } labels(first: 100) { totalCount nodes { name } } } } }";

/// The variables of the question of one pull request.
#[derive(Serialize)]
pub(crate) struct PullAsk<'a> {
    pub(crate) owner: &'a str,
    pub(crate) name: &'a str,
    pub(crate) number: u64,
}

#[derive(Deserialize)]
struct PullData {
    repository: Option<PullRepo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRepo {
    #[serde(default)]
    viewer_default_merge_method: Option<String>,
    pull_request: Option<PullHeld>,
}

/// A pull request as the read before a write gives it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PullHeld {
    number: u64,
    state: String,
    title: String,
    body: String,
    url: String,
    head_ref_oid: String,
    is_draft: bool,
    #[serde(default)]
    author: Option<Who>,
    labels: Page<Name>,
}

/// Where a pull request stands, from GitHub's state word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Open,
    Closed,
    Merged,
}

impl PullHeld {
    fn state(&self) -> Got<State> {
        match self.state.as_str() {
            "OPEN" => Ok(State::Open),
            "CLOSED" => Ok(State::Closed),
            "MERGED" => Ok(State::Merged),
            _ => Err(MALFORMED),
        }
    }

    /// Its labels: past one page `Unread(Cut)`, never a short list.
    fn labels(self) -> Got<Vec<String>> {
        Ok(self
            .labels
            .one_page()?
            .into_iter()
            .map(|l| l.name)
            .collect())
    }
}

/// The body of a pull request's state set.
#[derive(Serialize)]
struct StateBody<'a> {
    state: &'a str,
}

/// GitHub's answer to a pull request's state set.
#[derive(Deserialize)]
struct StateSet {
    state: String,
}

/// The body of a label put on a pull request.
#[derive(Serialize)]
struct LabelsBody<'a> {
    labels: [&'a str; 1],
}

/// The body of a comment made.
#[derive(Serialize)]
struct CommentBody<'a> {
    body: &'a str,
}

/// GitHub's answer to a comment made.
#[derive(Deserialize)]
struct Made {
    id: u64,
    html_url: String,
}

/// The body of a pull request opened.
#[derive(Serialize)]
pub(crate) struct OpenBody<'a> {
    pub(crate) title: &'a str,
    pub(crate) head: &'a str,
    pub(crate) base: &'a str,
    pub(crate) body: &'a str,
    pub(crate) draft: bool,
}

/// GitHub's answer to a pull request opened.
#[derive(Deserialize)]
pub(crate) struct Opened {
    pub(crate) number: u64,
    pub(crate) html_url: String,
    pub(crate) head: OpenedHead,
}

#[derive(Deserialize)]
pub(crate) struct OpenedHead {
    pub(crate) sha: String,
}

/// The body of a pull request's edit: only what changes.
#[derive(Serialize)]
struct EditBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
}

/// GitHub's answer to a pull request edited.
#[derive(Deserialize)]
struct Edited {
    title: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
}

/// The body of a merge: the head it must still be at, and the way.
#[derive(Serialize)]
struct MergeBody<'a> {
    sha: &'a str,
    merge_method: &'a str,
}

/// GitHub's answer to a merge.
#[derive(Deserialize)]
struct Merged {
    merged: bool,
}

/// The body of a ref made.
#[derive(Serialize)]
pub(crate) struct RefBody<'a> {
    #[serde(rename = "ref")]
    pub(crate) name: &'a str,
    pub(crate) sha: &'a str,
}

/// GitHub's answer to a ref made or moved.
#[derive(Deserialize)]
pub(crate) struct RefMade {
    pub(crate) object: RefObject,
}

#[derive(Deserialize)]
pub(crate) struct RefObject {
    pub(crate) sha: String,
}

/// The body of a commit status.
#[derive(Serialize)]
struct StatusBody<'a> {
    state: &'a str,
    context: &'a str,
    description: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_url: Option<&'a str>,
}

/// GitHub's answer to a commit status.
#[derive(Deserialize)]
struct StatusMade {
    state: String,
    context: String,
}

/// GitHub's message in an error's answer.
#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    errors: Vec<SaidError>,
}

#[derive(Deserialize)]
struct SaidError {
    #[serde(default)]
    message: Option<String>,
}

/// GitHub's message in a 404 to taking off a label the pull request does
/// not carry. Any other 404 is the pull request or the project gone.
const NO_LABEL: &str = "Label does not exist";

/// GitHub's 422 to a ref made at a commit it does not hold.
const NO_OBJECT: &str = "Object does not exist";

/// GitHub's 422 to a status set on a commit it does not hold.
const NO_COMMIT: &str = "No commit found for SHA";

/// GitHub's words in a 422 to a pull request opened from a branch that
/// already has an open one.
const PULL_EXISTS: &str = "A pull request already exists";

/// The most characters GitHub keeps of a status's description.
pub(crate) const ABOUT_MAX: usize = 140;

/// How the closing words of `closes` are written in a change's body, apart
/// from its text: one line each, GitHub's word.
const CLOSES: &str = "Closes #";

/// The most pull requests a settling read of a change opened reads.
const OPENED_MAX: u32 = 100;

/// Whether an outcome says the request may have reached GitHub.
pub(crate) fn maybe(o: &Outcome) -> bool {
    matches!(
        o,
        Outcome::Unavailable {
            sent: Sent::Maybe,
            ..
        }
    )
}

/// The text of a body; a summed one is no text to send: `Refused(Invalid)`.
pub(crate) fn text_of(body: &Body) -> Got<&str> {
    match body {
        Body::Text(t) => Ok(t),
        Body::Summed(_) => Err(invalid()),
    }
}

/// The lines that say which blueprints a change closes, in GitHub's
/// closing words.
pub(crate) fn closes_block(closes: &[BlueprintNo]) -> String {
    closes
        .iter()
        .map(|n| format!("{CLOSES}{}", n.get()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` with the closing lines `block` as its last paragraph.
pub(crate) fn with_closes(text: &str, block: &str) -> String {
    match (text.trim_end().is_empty(), block.is_empty()) {
        (_, true) => text.to_owned(),
        (true, false) => block.to_owned(),
        (false, false) => format!("{}\n\n{block}", text.trim_end()),
    }
}

/// The last paragraph of `text` when every line of it is a closing line
/// as `closes_block` writes them; `""` otherwise.
pub(crate) fn closes_tail(text: &str) -> &str {
    let text = text.trim_end();
    let last = text.rsplit("\n\n").next().unwrap_or("");
    let closing = |line: &str| {
        line.strip_prefix(CLOSES)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    if !last.is_empty() && last.lines().all(closing) {
        last
    } else {
        ""
    }
}

/// The body a change is opened with: its text, which may hold no marker,
/// and its closing lines.
pub(crate) fn change_body(new: &NewChange) -> Got<String> {
    let text = text_of(&new.body)?;
    if marker_write::foreign_text(text) {
        return Err(invalid());
    }
    Ok(with_closes(text, &closes_block(&new.closes)))
}

/// A status's state as GitHub names it.
fn status_word(state: StatusState) -> &'static str {
    match state {
        StatusState::Pending => "pending",
        StatusState::Passed => "success",
        StatusState::Failed => "failure",
        StatusState::Errored => "error",
    }
}

/// A text cut to `max` characters, on a character's boundary.
fn cut_to(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// A write of several parts that stopped at `part`, with `done` applied.
pub(crate) fn stopped<P>(part: P, done: Vec<P>, o: Outcome) -> Applied<P> {
    let mut a = Applied::default();
    a.done = done;
    a.stopped = Some((part, o));
    a
}

impl Handle {
    /// Whether this handle's actor may make `op`: `Forbidden` before any
    /// request otherwise.
    pub(crate) fn may_write(&self, op: Op) -> Did {
        let ok = match &self.cred {
            Cred::Ours(s) | Cred::Given(_, _, s) => scope_may(*s, op),
            // A person's own standing on GitHub decides; a write GitHub
            // accepts and does not apply is `Forbidden` from its answer.
            Cred::Person(..) => true,
            // The operator's tool opens a change (the fleet's pull request,
            // slice 22b) and writes a change's title (`edit_change` refuses
            // a body or a marker from it) and marks (the millwright's
            // `titles`, slice 16), its own standing on GitHub deciding;
            // anything else stays refused, the stricter reading, until a
            // tool needs it.
            Cred::Operator(_) => matches!(
                op,
                Op::OpenChange | Op::EditChange | Op::MarkChange | Op::UnmarkChange
            ),
            Cred::Deploy(_) | Cred::Anonymous => false,
        };
        if ok { Ok(()) } else { Err(Outcome::Forbidden) }
    }

    /// One write: past the deadline a timeout with nothing sent, the
    /// actor's check, then `write`; its failure counted once for the
    /// pass's report.
    fn writing<T>(&mut self, op: Op, write: impl FnOnce(&mut Handle) -> Got<T>) -> Got<T> {
        let answer = self
            .within()
            .and_then(|()| self.may_write(op))
            .and_then(|()| write(self));
        self.answered(answer)
    }

    /// This project's `owner/name`.
    pub(crate) fn project(&self) -> String {
        format!("{}/{}", self.shared.owner, self.shared.name)
    }

    /// This project's REST root.
    pub(crate) fn repo_path(&self) -> String {
        format!("/repos/{}/{}", self.shared.owner, self.shared.name)
    }

    /// The REST path of pull request `no`.
    fn pull_path(&self, no: ChangeNo) -> String {
        format!("{}/pulls/{}", self.repo_path(), no.get())
    }

    /// One request of a write, sent once as the handle's actor: the one
    /// way every code host write sends. The site's read cache is told
    /// before and after it (`board_cache::around`), after the read before
    /// the write and every refusal, whatever it answered. GitHub's answer
    /// unread, for a caller that reads its status first.
    pub(crate) fn send_ask(&mut self, ask: Ask) -> Got<Answer> {
        let asked = Asked::of(&ask.method, &ask.path, false);
        let project = self.project();
        let cache = self.cache.clone();
        around(cache.as_deref(), &project, || {
            self.send_as_actor(asked, ask)
        })
    }

    /// A REST write of `body` as JSON at `path`, through `send_ask`.
    pub(crate) fn send_write<B: Serialize>(
        &mut self,
        method: Method,
        path: String,
        body: &B,
    ) -> Got<Answer> {
        let mut ask = Ask::new(method, path);
        ask.body = Some(serde_json::to_string(body).map_err(|_| invalid())?);
        self.send_ask(ask)
    }

    /// A write's answer when GitHub took it, else its outcome.
    pub(crate) fn judged_write<B: Serialize>(
        &mut self,
        method: Method,
        path: String,
        body: &B,
    ) -> Got<Answer> {
        let asked = Asked::of(&method, &path, false);
        let answer = self.send_write(method, path, body)?;
        self.judged(&answer, asked)?;
        Ok(answer)
    }

    /// The read before a write on pull request `no`, and the repository's
    /// way to merge by default. Its failure is its outcome with nothing
    /// sent.
    pub(crate) fn pull_held(&mut self, no: ChangeNo) -> Got<(PullHeld, Option<String>)> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let ask = PullAsk {
            owner: &owner,
            name: &name,
            number: no.get(),
        };
        let read = |h: &mut Handle| -> Got<(PullHeld, Option<String>)> {
            let data: PullData = h.graphql_read(PULL, &ask)?;
            let repo = data.repository.ok_or(MALFORMED)?;
            let pull = repo.pull_request.ok_or(Outcome::NotFound)?;
            if pull.number != no.get() {
                return Err(INCONSISTENT);
            }
            Ok((pull, repo.viewer_default_merge_method))
        };
        read(self).map_err(unsent)
    }

    /// A pull request's link, which must be `no`'s of this project.
    fn pull_link(&self, url: &str, no: ChangeNo) -> Got<WebLink> {
        let tail = format!("/{}/pull/{}", self.project(), no.get());
        if !ends_with_folded(url, &tail) {
            return Err(INCONSISTENT);
        }
        WebLink::new(url.to_owned()).map_err(|_| MALFORMED)
    }

    /// `sent`, or, when it may have landed, what `seen` reads of it: done
    /// when the read shows it, else the outcome as it was. Nothing is sent
    /// again.
    pub(crate) fn settle<T>(
        &mut self,
        sent: Got<T>,
        seen: impl FnOnce(&mut Handle) -> Got<Option<T>>,
    ) -> Got<T> {
        match sent {
            Err(o) if maybe(&o) => match seen(self) {
                Ok(Some(t)) => Ok(t),
                _ => Err(o),
            },
            other => other,
        }
    }

    fn close_of(&mut self, no: ChangeNo) -> Did {
        let (held, _) = self.pull_held(no)?;
        match held.state()? {
            State::Closed => return Ok(()),
            // tehas-ports' fake: a merged change does not close.
            State::Merged => return Err(invalid()),
            State::Open => {}
        }
        let path = self.pull_path(no);
        let sent = self
            .judged_write(Method::PATCH, path, &StateBody { state: "closed" })
            .and_then(|a| {
                let set: StateSet = read(&a.body)?;
                if set.state == "closed" {
                    Ok(())
                } else {
                    Err(NOT_APPLIED)
                }
            });
        self.settle(sent, |h| {
            let (held, _) = h.pull_held(no)?;
            Ok((held.state()? == State::Closed).then_some(()))
        })
    }

    fn mark_of(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        let label = label_of(mark)?;
        let (held, _) = self.pull_held(no)?;
        // tehas-ports' fake: a mark on a change that is not open is refused.
        if held.state()? != State::Open {
            return Err(invalid());
        }
        let carries = |labels: &[String]| labels.iter().any(|l| l.eq_ignore_ascii_case(&label));
        if carries(&held.labels()?) {
            return Ok(());
        }
        let path = format!("{}/issues/{}/labels", self.repo_path(), no.get());
        let sent = self
            .judged_write(Method::POST, path, &LabelsBody { labels: [&label] })
            .and_then(|a| {
                let after: Vec<Name> = read(&a.body)?;
                let after: Vec<String> = after.into_iter().map(|l| l.name).collect();
                if carries(&after) {
                    Ok(())
                } else {
                    Err(NOT_APPLIED)
                }
            });
        self.settle(sent, |h| {
            let (held, _) = h.pull_held(no)?;
            Ok(carries(&held.labels()?).then_some(()))
        })
    }

    fn unmark_of(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        let label = label_of(mark)?;
        let (held, _) = self.pull_held(no)?;
        let carries = |labels: &[String]| labels.iter().any(|l| l.eq_ignore_ascii_case(&label));
        if !carries(&held.labels()?) {
            return Ok(());
        }
        let path = format!(
            "{}/issues/{}/labels/{}",
            self.repo_path(),
            no.get(),
            encoded(&label)
        );
        let mut ask = Ask::new(Method::DELETE, path.clone());
        ask.body = None;
        let asked = Asked::of(&Method::DELETE, &path, false);
        let sent = self.send_ask(ask).and_then(|a| {
            if a.status == 404 {
                let said: Option<Said> = serde_json::from_slice(&a.body).ok();
                if said.and_then(|s| s.message).as_deref() == Some(NO_LABEL) {
                    return Ok(());
                }
            }
            self.judged(&a, asked)?;
            let after: Vec<Name> = read(&a.body)?;
            let after: Vec<String> = after.into_iter().map(|l| l.name).collect();
            if carries(&after) {
                Err(NOT_APPLIED)
            } else {
                Ok(())
            }
        });
        self.settle(sent, |h| {
            let (held, _) = h.pull_held(no)?;
            Ok((!carries(&held.labels()?)).then_some(()))
        })
    }

    fn comment_of(
        &mut self,
        no: ChangeNo,
        text: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        let body = marker_write::write(text, markers, None)?;
        // GitHub takes no empty comment.
        if body.trim().is_empty() {
            return Err(invalid());
        }
        self.pull_held(no)?;
        let path = format!("{}/issues/{}/comments", self.repo_path(), no.get());
        let answer = self.judged_write(Method::POST, path, &CommentBody { body: &body })?;
        let made: Made = read(&answer.body)?;
        let tail = format!(
            "/{}/pull/{}#issuecomment-{}",
            self.project(),
            no.get(),
            made.id
        );
        if !ends_with_folded(&made.html_url, &tail) {
            return Err(INCONSISTENT);
        }
        let link = WebLink::new(made.html_url).map_err(|_| MALFORMED)?;
        Ok(Posted::new(CommentId::new(made.id.to_string()), link))
    }

    fn edit_of(
        &mut self,
        no: ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
    ) -> Got<WebLink> {
        markers.check()?;
        if title.is_some_and(|t| t.trim().is_empty()) {
            return Err(invalid());
        }
        if body.is_some_and(marker_write::foreign_text) {
            return Err(invalid());
        }
        let (held, _) = self.pull_held(no)?;
        let link = self.pull_link(&held.url, no)?;
        // The closing lines stay: a new text gets the ones the old had.
        let was = marker_text::read(&held.body, None).text;
        let text = body.map(|b| with_closes(b, closes_tail(&was)));
        let new_body =
            rewritten(&held.body, text.as_deref(), markers, None)?.filter(|b| *b != held.body);
        let new_title = title.filter(|t| *t != held.title);
        if new_title.is_none() && new_body.is_none() {
            return Ok(link);
        }
        let edit = EditBody {
            title: new_title,
            body: new_body.as_deref(),
        };
        let path = self.pull_path(no);
        let holds = |t: &str, b: Option<&str>| {
            new_title.is_none_or(|w| w == t) && new_body.as_deref().is_none_or(|w| Some(w) == b)
        };
        let sent = self.judged_write(Method::PATCH, path, &edit).and_then(|a| {
            let edited: Edited = read(&a.body)?;
            if !holds(&edited.title, edited.body.as_deref()) {
                return Err(NOT_APPLIED);
            }
            self.pull_link(&edited.html_url, no)
        });
        self.settle(sent, |h| {
            let (held, _) = h.pull_held(no)?;
            Ok(holds(&held.title, Some(&held.body)).then_some(link))
        })
    }

    fn open_of(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>> {
        let body = change_body(new)?;
        if new.title.trim().is_empty() || new.head == new.base {
            return Err(invalid());
        }
        let open = OpenBody {
            title: &new.title,
            head: new.head.as_str(),
            base: new.base.as_str(),
            body: &body,
            draft: new.draft,
        };
        let path = format!("{}/pulls", self.repo_path());
        let asked = Asked::of(&Method::POST, &path, false);
        let sent = self.send_write(Method::POST, path, &open).and_then(|a| {
            if a.status == 422 && says(&a, PULL_EXISTS) {
                return Err(Outcome::Refused(Refusal::Exists));
            }
            self.judged(&a, asked)?;
            let opened: Opened = read(&a.body)?;
            let no = ChangeNo::new(opened.number).ok_or(MALFORMED)?;
            Ok(Posted::new(no, self.pull_link(&opened.html_url, no)?))
        });
        self.settle(sent, |h| {
            let filter = ChangeFilter {
                states: ChangeStates::Open,
                head: Some(new.head.clone()),
                ..Default::default()
            };
            let bound = tehas_ports::Bound::new(OPENED_MAX).ok_or(MALFORMED)?;
            let found = h
                .changes_of(&filter, bound)?
                .into_items()
                .into_iter()
                .find(|c| !c.from_fork && c.base == new.base && c.title == new.title);
            Ok(found.map(|c| Posted::new(c.no, c.link)))
        })
    }

    fn merge_of(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
        let (held, default) = self.pull_held(no)?;
        // A cycle's merge grant covers a change the factory's account
        // opened, by tehas's one rule of `Ours`.
        if matches!(
            &self.cred,
            Cred::Ours(Scope::CycleMerge) | Cred::Given(_, _, Scope::CycleMerge)
        ) {
            let ours = held
                .author
                .as_ref()
                .is_some_and(|a| account(a, self.shared.bot()).kind == AccountKind::Ours);
            if !ours {
                return Err(Outcome::Forbidden);
            }
        }
        let at_head = held.head_ref_oid.eq_ignore_ascii_case(head.as_str());
        match held.state()? {
            // Merged at that head already: a merge that landed.
            State::Merged if at_head => return Ok(()),
            State::Merged | State::Closed => return Err(Outcome::Refused(Refusal::NotMergeable)),
            State::Open => {}
        }
        if !at_head {
            return Err(Outcome::Conflict(Lost::HeadMoved));
        }
        if held.is_draft {
            return Err(Outcome::Refused(Refusal::NotMergeable));
        }
        let method = match how {
            MergeHow::Merge => "merge",
            MergeHow::Squash => "squash",
            MergeHow::Rebase => "rebase",
            MergeHow::Site => match default.as_deref() {
                Some("MERGE") => "merge",
                Some("SQUASH") => "squash",
                Some("REBASE") => "rebase",
                // A way GitHub may add, or none said: no guess.
                _ => return Err(MALFORMED),
            },
            // Refused before the actor's check; kept for the match.
            _ => return Err(invalid()),
        };
        let path = format!("{}/merge", self.pull_path(no));
        let body = MergeBody {
            sha: head.as_str(),
            merge_method: method,
        };
        let asked = Asked::of(&Method::PUT, &path, false);
        let sent = self.send_write(Method::PUT, path, &body).and_then(|a| {
            match a.status {
                405 => return Err(Outcome::Refused(Refusal::NotMergeable)),
                409 => return Err(Outcome::Conflict(Lost::HeadMoved)),
                _ => {}
            }
            self.judged(&a, asked)?;
            let merged: Merged = read(&a.body)?;
            if merged.merged {
                Ok(())
            } else {
                Err(Outcome::Refused(Refusal::NotMergeable))
            }
        });
        self.settle(sent, |h| {
            let (held, _) = h.pull_held(no)?;
            Ok((held.state()? == State::Merged).then_some(()))
        })
    }

    fn tag_of(&mut self, name: &TagName, at: &CommitId) -> Did {
        let same = |c: &CommitId| c.as_str().eq_ignore_ascii_case(at.as_str());
        match self.tag_commit(name).map_err(unsent)? {
            Some(c) if same(&c) => return Ok(()),
            Some(_) => return Err(Outcome::Conflict(Lost::Elsewhere)),
            None => {}
        }
        let path = format!("{}/git/refs", self.repo_path());
        let qualified = format!("refs/tags/{}", name.as_str());
        let body = RefBody {
            name: &qualified,
            sha: at.as_str(),
        };
        let asked = Asked::of(&Method::POST, &path, false);
        let sent = self.send_write(Method::POST, path, &body).and_then(|a| {
            // A commit GitHub does not hold: `NotFound`, as tehas-ports'
            // fake answers it.
            if a.status == 422 && says(&a, NO_OBJECT) {
                return Err(Outcome::NotFound);
            }
            self.judged(&a, asked)?;
            let made: RefMade = read(&a.body)?;
            if made.object.sha.eq_ignore_ascii_case(at.as_str()) {
                Ok(())
            } else {
                Err(INCONSISTENT)
            }
        });
        match sent {
            // A tag made since the read, or one that may have been made:
            // the tag is read again, never sent again.
            Err(o) if maybe(&o) || matches!(o, Outcome::Refused(_)) => {
                match self.tag_commit(name) {
                    Ok(Some(c)) if same(&c) => Ok(()),
                    Ok(Some(_)) => Err(Outcome::Conflict(Lost::Elsewhere)),
                    _ => Err(o),
                }
            }
            other => other,
        }
    }

    fn status_of(&mut self, at: &CommitId, status: &Status) -> Did {
        if status.name.trim().is_empty() {
            return Err(invalid());
        }
        let path = format!("{}/statuses/{}", self.repo_path(), encoded(at.as_str()));
        let body = StatusBody {
            state: status_word(status.state),
            context: &status.name,
            description: cut_to(&status.about, ABOUT_MAX),
            target_url: status.link.as_ref().map(WebLink::as_str),
        };
        let asked = Asked::of(&Method::POST, &path, false);
        let answer = self.send_write(Method::POST, path, &body)?;
        // A commit GitHub does not hold: `NotFound`, as tehas-ports' fake
        // answers it.
        if answer.status == 422 && says(&answer, NO_COMMIT) {
            return Err(Outcome::NotFound);
        }
        self.judged(&answer, asked)?;
        let made: StatusMade = read(&answer.body)?;
        if made.context != status.name || made.state != body.state {
            return Err(INCONSISTENT);
        }
        Ok(())
    }
}

/// Whether GitHub's error answer says `words`, in its message or in one of
/// its errors'.
fn says(answer: &Answer, words: &str) -> bool {
    let Ok(said) = serde_json::from_slice::<Said>(&answer.body) else {
        return false;
    };
    said.message.as_deref().is_some_and(|m| m.contains(words))
        || said
            .errors
            .iter()
            .any(|e| e.message.as_deref().is_some_and(|m| m.contains(words)))
}

impl CodeHostWrites for Handle {
    /// The pull request opened in one `POST`. One that may have been
    /// opened is looked for among the branch's open pull requests.
    fn open_change(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>> {
        self.writing(Op::OpenChange, |h| h.open_of(new))
    }

    /// The pull request read, then one `PATCH` of what changes; nothing
    /// sent when nothing does. A new text keeps the closing lines and the
    /// markers not named in `markers`.
    fn edit_change(
        &mut self,
        no: ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
    ) -> Got<WebLink> {
        // The operator writes a change's title alone (the millwright's
        // `titles`): a body or a marker from its tool is `Forbidden`
        // before any request.
        let text = body.is_some() || !markers.set.is_empty() || !markers.drop.is_empty();
        if matches!(self.cred, Cred::Operator(_)) && text {
            let refused = self.within().and(Err(Outcome::Forbidden));
            return self.answered(refused);
        }
        self.writing(Op::EditChange, |h| h.edit_of(no, title, body, markers))
    }

    /// The pull request's labels read, then one `POST` of the label.
    fn mark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        self.writing(Op::MarkChange, |h| h.mark_of(no, mark))
    }

    /// The pull request's labels read, then one `DELETE` of the label.
    fn unmark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        self.writing(Op::UnmarkChange, |h| h.unmark_of(no, mark))
    }

    /// The pull request read, then one `POST` of the comment with its
    /// markers. One that may have been made stays so: a comment cannot be
    /// told apart from another of the same text by a read.
    fn comment_change(
        &mut self,
        no: ChangeNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        self.writing(Op::CommentChange, |h| h.comment_of(no, body, markers))
    }

    /// The pull request read, then one `PATCH` of its state. Closed
    /// already is done; merged is `Refused(Invalid)`.
    fn close_change(&mut self, no: ChangeNo) -> Did {
        self.writing(Op::CloseChange, |h| h.close_of(no))
    }

    /// The pull request read, then one `PUT` with the head it must still
    /// be at. A head moved since is `Conflict(HeadMoved)`, from the read or
    /// GitHub's 409; a change that cannot merge `Refused(NotMergeable)`,
    /// from the read or GitHub's 405. `MergeHow::Site` is the way GitHub
    /// says the repository merges by default.
    fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
        if !matches!(
            how,
            MergeHow::Merge | MergeHow::Squash | MergeHow::Rebase | MergeHow::Site
        ) {
            let refused = Err(invalid());
            return self.answered(refused);
        }
        self.writing(Op::Merge, |h| h.merge_of(no, head, how))
    }

    fn propose(
        &mut self,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Result<Proposed, Applied<ProposalPart>> {
        let answer = self.propose_of(p, files);
        if let Err(Applied {
            stopped: Some((_, o)),
            ..
        }) = &answer
        {
            self.report(o);
        }
        answer
    }

    /// The tag read, then one `POST` of its ref. The same tag on the same
    /// commit is done; on another, `Conflict(Elsewhere)`.
    fn tag(&mut self, name: &TagName, at: &CommitId) -> Did {
        self.writing(Op::Tag, |h| h.tag_of(name, at))
    }

    /// One `POST` of the status: the newest of a name wins, so the same
    /// status twice changes nothing. Its line is cut to what GitHub keeps.
    fn set_status(&mut self, at: &CommitId, status: &Status) -> Did {
        self.writing(Op::SetStatus, |h| h.status_of(at, status))
    }

    fn new_release(&mut self, new: &NewRelease) -> Got<Posted<ReleaseId>> {
        self.writing(Op::NewRelease, |h| h.new_release_of(new))
    }

    fn upload(
        &mut self,
        release: &ReleaseId,
        name: &FileName,
        file: &Sum,
        files: &dyn Blobs,
    ) -> Did {
        self.writing(Op::Upload, |h| h.upload_of(release, name, file, files))
    }

    fn publish_release(&mut self, release: &ReleaseId) -> Did {
        self.writing(Op::PublishRelease, |h| h.publish_of(release))
    }
}

/// The bytes of the file of `sum`, held to it: a sum the caller holds no
/// bytes of, or bytes of another length or sha-256, is `Refused(Invalid)`
/// before any request (tehas-ports' `Blobs`). The ports never hash: the
/// adapter does, with sha2.
pub(crate) fn blob(files: &dyn Blobs, sum: &Sum) -> Got<Vec<u8>> {
    use sha2::Digest;
    use std::io::Read;
    let mut reader = files.open(sum).ok_or_else(invalid)?;
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take(sum.len.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() as u64 != sum.len {
        return Err(invalid());
    }
    let hex: String = sha2::Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex != sum.sha256.as_str() {
        return Err(invalid());
    }
    Ok(bytes)
}

/// A commit's id from GitHub's answer; one that does not read is
/// `Unread(Malformed)`.
pub(crate) fn commit_id(sha: &str) -> Got<CommitId> {
    CommitId::new(sha.to_owned()).map_err(|_| Outcome::Unread(Unread::Malformed))
}
