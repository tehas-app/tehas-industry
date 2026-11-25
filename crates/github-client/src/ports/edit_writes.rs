//! The tickets and blueprints ports' filing and conditional edits on
//! GitHub (I4, slice 8b): `TicketWrites::file`, `TicketWrites::edit`,
//! `BlueprintWrites::edit` and `BlueprintWrites::edit_comment`. They hold
//! to the rules of `ticket_writes`: who may write, the read before a
//! write, one REST request sent once through `Items::send_write`, and a
//! 2xx held to what was asked.
//!
//! A conditional edit reads the text GitHub keeps, title and body or the
//! comment's body, and compares its revision, the one slice 5's reads give
//! (`issue_reads::revision`), with the caller's. Another is
//! `Conflict(Changed)` with nothing sent. GitHub takes no condition with
//! the write, so a moment remains between the read and the write in which
//! another's edit is overwritten: the window tehas-ports' doc of
//! `edit_comment` names.
//!
//! The new text is read back whole before anything is sent. A text whose
//! markers all read is composed whole by `marker_write::write`, the
//! markers it held changed as the `MarkerEdit` says. A text that holds a
//! marker that does not read (unreadable, bare, of a kind this copy does
//! not know) is changed in place instead (`marker_write::edit`): only the
//! markers set or dropped and the text replaced change, and every marker
//! that does not read stays byte for byte where it stands, as the ports'
//! law `markers::an_unreadable_marker_is_kept` asks. So:
//! - an edit never loses a marker, read or not: one it cannot keep where
//!   it stands is `Refused(Unsupported)` with nothing sent;
//! - a `drop` of a marker that restrains the factory
//!   (`marker_write::restrains`) that the text holds is `Refused(Invalid)`:
//!   an edit never drops a restraint;
//! - an edit of the title alone leaves the body as GitHub keeps it, and an
//!   edit that changes nothing is done with nothing sent.

use serde::{Deserialize, Serialize};
use tehas_ports::{
    AccountKind, BlueprintNo, Body, CommentId, Got, Lost, Marker, MarkerEdit, NewTicket, Outcome,
    Posted, Priority, Refusal, Revision, TicketKey, WebLink,
};

use super::identity::account_of;
use super::site::Cred;

use super::issue_reads::{INCONSISTENT, Items, MALFORMED, revision};
use super::link_writes::{kind_name, same_text, target_number};
use super::marker_text::read;
use super::marker_write::{self, restrains};
use super::ticket_writes::{NOT_APPLIED, Name, ends_with_folded, invalid, label_of, unsent};
use super::tickets::ticket_key;
use crate::Method;

/// The fields the read before an edit asks of the issue: what its revision
/// is made of, and its link.
pub(crate) const EDIT_FIELDS: &str = "title body url";

#[derive(Deserialize)]
struct Held {
    title: String,
    body: String,
    url: String,
}

/// The body of an issue filed. Empty lists and none are left out.
#[derive(Serialize)]
struct IssueBody<'a> {
    title: &'a str,
    body: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    milestone: Option<u64>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
}

/// The body of an issue's edit: only what changes.
#[derive(Serialize)]
struct EditBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
}

/// The body of a comment's edit.
#[derive(Serialize)]
struct CommentBody<'a> {
    body: &'a str,
}

#[derive(Deserialize)]
struct Numbered {
    number: u64,
}

/// What GitHub's answer to an issue filed shows of what was asked.
#[derive(Deserialize)]
struct Filed {
    title: String,
    #[serde(default)]
    labels: Vec<Name>,
    #[serde(default)]
    milestone: Option<Numbered>,
    #[serde(default, rename = "type")]
    kind: Option<Name>,
}

/// GitHub's answer to an issue edited.
#[derive(Deserialize)]
struct Edited {
    number: u64,
    html_url: String,
    title: String,
    #[serde(default)]
    body: Option<String>,
}

/// A comment as GitHub's REST read and edit answer it.
#[derive(Deserialize)]
struct CommentHeld {
    id: u64,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    user: Option<CommentAuthor>,
}

/// Who wrote a comment, as GitHub's REST answer names them.
#[derive(Deserialize)]
struct CommentAuthor {
    login: String,
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

/// The text GitHub is to keep for an edit of `held`, the text it keeps
/// now: `text` (or the text `held` has without its markers, when none is
/// given) with the markers `held` holds changed as `edit` says, composed
/// and read back by `marker_write::write`; or, where `held` holds a marker
/// that does not read, changed in place and read back by
/// `marker_write::edit`. None when neither the text nor a marker changes:
/// the body is left as it is.
pub(crate) fn rewritten(
    held: &str,
    text: Option<&str>,
    edit: &MarkerEdit,
    item: Option<BlueprintNo>,
) -> Got<Option<String>> {
    if text.is_none() && *edit == MarkerEdit::default() {
        return Ok(None);
    }
    let was = read(held, item);
    let dropped = |m: &Marker| {
        edit.drop
            .iter()
            .any(|(kind, key)| m.kind() == *kind && m.key() == *key)
    };
    if was
        .markers
        .iter()
        .any(|m| restrains(&m.kind()) && dropped(m))
    {
        return Err(invalid());
    }
    let mut markers: Vec<Marker> = was
        .markers
        .iter()
        .filter(|m| !dropped(m))
        .cloned()
        .collect();
    for set in &edit.set {
        match markers
            .iter()
            .position(|m| m.kind() == set.kind() && m.key() == set.key())
        {
            Some(at) => markers[at] = set.clone(),
            None => markers.push(set.clone()),
        }
    }
    if was.markers.iter().any(|m| !m.writable()) {
        let text = text.map(|t| beside(t, &markers));
        return marker_write::edit(held, text, edit, item);
    }
    let text = beside(text.unwrap_or(&was.text), &markers);
    marker_write::write(text, &markers, item).map(Some)
}

/// A text beside `markers` as the reader keeps it, without the blank lines
/// at its start and the white space at its end (`marker_write::kept`):
/// the reader takes those off, so the writer is given what reads back. A
/// text with no marker is kept as it is.
fn beside<'t>(text: &'t str, markers: &[Marker]) -> &'t str {
    if markers.is_empty() {
        text
    } else {
        marker_write::kept(text)
    }
}

/// The number and link of an issue GitHub answers it filed: all a filing
/// needs to stand.
#[derive(Deserialize)]
struct FiledKey {
    number: u64,
    html_url: String,
}

impl Items {
    /// An issue's link, which must be issue `n` of this project.
    pub(crate) fn issue_link(&self, url: &str, n: u64) -> Got<WebLink> {
        let tail = format!("/{}/issues/{n}", self.project());
        if !ends_with_folded(url, &tail) {
            return Err(INCONSISTENT);
        }
        WebLink::new(url.to_owned()).map_err(|_| MALFORMED)
    }

    /// The REST path of comment `id` of this project.
    fn comment_path(&self, id: u64) -> String {
        format!(
            "/repos/{}/{}/issues/comments/{id}",
            self.h.shared.owner, self.h.shared.name
        )
    }

    /// The blueprint comment `id` is on, from its link: on an issue of
    /// this project. A comment on a pull request is no blueprint's:
    /// `NotFound`.
    fn comment_on_issue(&self, url: &str, id: u64) -> Got<BlueprintNo> {
        let (head, tail) = url.rsplit_once("#issuecomment-").ok_or(MALFORMED)?;
        if tail != id.to_string() {
            return Err(INCONSISTENT);
        }
        let (base, n) = head.rsplit_once('/').ok_or(MALFORMED)?;
        let n: u64 = n.parse().map_err(|_| MALFORMED)?;
        if ends_with_folded(base, &format!("/{}/pull", self.project())) {
            return Err(Outcome::NotFound);
        }
        if !ends_with_folded(base, &format!("/{}/issues", self.project())) {
            return Err(INCONSISTENT);
        }
        BlueprintNo::new(n).ok_or(MALFORMED)
    }

    /// A ticket filed: its text and markers as `marker_write` writes them,
    /// its marks as labels, its type and its target, in one `POST`.
    /// Before any request: a summed text, an empty title, a mark no label
    /// is and a kind this copy does not know are `Refused(Invalid)`; a
    /// target that is no milestone's number `NotFound`; an urgent priority
    /// and a parent `Refused(Unsupported)`, since GitHub files an issue
    /// with neither and this adapter writes no priority, and a part linked
    /// by a second write would leave a filed ticket without its parent
    /// when that write fails.
    ///
    /// Once GitHub answers the new issue's number and its link is this
    /// project's, the ticket stands and its key is the answer, whatever
    /// else the answer holds: a caller told otherwise might file it again.
    /// The marks, the target and the type are asked, not promised: GitHub
    /// drops them from a person below write. What the answer does not show
    /// as asked is told as a report (`Forbidden`) for the operator; a
    /// caller that needs them reads the ticket back or ensures them. A 2xx
    /// with no number that reads is `Unread`.
    pub(crate) fn file_ticket(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        let Body::Text(text) = &new.text else {
            return Err(invalid());
        };
        if new.title.trim().is_empty() {
            return Err(invalid());
        }
        if new.priority != Priority::Normal || new.parent.is_some() {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let labels = new
            .marks
            .iter()
            .map(label_of)
            .collect::<Got<Vec<String>>>()?;
        let kind = new.kind.as_ref().map(kind_name).transpose()?;
        let milestone = new.target.as_ref().map(target_number).transpose()?;
        let body = marker_write::write(beside(text, &new.markers), &new.markers, None)?;
        let filed = IssueBody {
            title: &new.title,
            body: &body,
            labels,
            milestone,
            kind,
        };
        let path = format!(
            "/repos/{}/{}/issues",
            self.h.shared.owner, self.h.shared.name
        );
        let answer = self.judged_write(Method::POST, path, Some(&filed))?;
        let key: FiledKey = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let link = self.issue_link(&key.html_url, key.number)?;
        let ticket = ticket_key(key.number)?;
        let held = serde_json::from_slice::<Filed>(&answer.body).is_ok_and(|made| {
            same_text(&made.title, &new.title)
                && filed
                    .labels
                    .iter()
                    .all(|l| made.labels.iter().any(|m| m.name == *l))
                && filed
                    .milestone
                    .is_none_or(|n| made.milestone.as_ref().is_some_and(|m| m.number == n))
                && filed.kind.is_none_or(|k| {
                    made.kind
                        .as_ref()
                        .is_some_and(|m| m.name.trim().eq_ignore_ascii_case(k.trim()))
                })
        });
        if !held {
            self.h.report(&NOT_APPLIED);
        }
        Ok(Posted::new(ticket, link))
    }

    /// Issue `n`'s title and text, if still at `since`: the title, body
    /// and link read, the revision compared, the body rewritten
    /// (`rewritten`), then one `PATCH` of what changes, whose answer must
    /// hold it. `item` is the blueprint the issue is, where it is one.
    pub(crate) fn edit_issue(
        &mut self,
        n: u64,
        item: Option<BlueprintNo>,
        title: Option<&str>,
        text: Option<&str>,
        edit: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        edit.check()?;
        if title.is_some_and(|t| t.trim().is_empty()) {
            return Err(invalid());
        }
        let held: Held = self.before(n, EDIT_FIELDS)?;
        if revision(&[&held.title, &held.body]) != *since {
            return Err(Outcome::Conflict(Lost::Changed));
        }
        let link = self.issue_link(&held.url, n)?;
        let body = rewritten(&held.body, text, edit, item)?;
        let title = title.filter(|t| *t != held.title);
        let body = body.filter(|b| *b != held.body);
        if title.is_none() && body.is_none() {
            return Ok(link);
        }
        let path = self.issue_path(n);
        let change = EditBody {
            title,
            body: body.as_deref(),
        };
        let answer = self.judged_write(Method::PATCH, path, Some(&change))?;
        let now: Edited = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        if now.number != n {
            return Err(INCONSISTENT);
        }
        let held = change.title.is_none_or(|t| same_text(&now.title, t))
            && change
                .body
                .is_none_or(|b| now.body.as_deref().unwrap_or_default() == b);
        if !held {
            return Err(NOT_APPLIED);
        }
        self.issue_link(&now.html_url, n)
    }

    /// Comment `id`'s text, if still at `since`: the comment read (REST,
    /// its body and link), the revision compared, the body rewritten on
    /// the blueprint it is on, then one `PATCH`, whose answer must hold
    /// the body. A comment GitHub does not find, deleted or never there,
    /// is `NotFound`: GitHub answers both alike.
    ///
    /// Only the factory's own comment is edited, and only through its own
    /// handle (the ports' law `blueprints::only_its_own_comment_is_edited`,
    /// tehas#3254): any other handle is `Forbidden` before any request, and
    /// a comment whose author is not the App's bot, by its type and the
    /// site's bot id (`identity::account_of`), is `Forbidden` after the
    /// read, with nothing written. A missing author, or a site that knows
    /// no bot id, is no bot's.
    pub(crate) fn comment_edited(
        &mut self,
        id: &CommentId,
        text: &str,
        edit: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        edit.check()?;
        let digits = id.as_str();
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Outcome::NotFound);
        }
        let cid: u64 = digits.parse().map_err(|_| Outcome::NotFound)?;
        if !matches!(self.h.cred, Cred::Ours(_)) {
            return Err(Outcome::Forbidden);
        }
        let path = self.comment_path(cid);
        let held: CommentHeld = self.h.rest_read(path.clone()).map_err(unsent)?;
        if held.id != cid {
            return Err(INCONSISTENT);
        }
        let bot = self.h.shared.bot();
        let ours = held.user.as_ref().is_some_and(|u| {
            account_of(&u.login, u.kind.as_deref(), u.id, bot).kind == AccountKind::Ours
        });
        if !ours {
            return Err(Outcome::Forbidden);
        }
        let no = self.comment_on_issue(&held.html_url, cid)?;
        let was = held.body.unwrap_or_default();
        if revision(&[&was]) != *since {
            return Err(Outcome::Conflict(Lost::Changed));
        }
        let link = WebLink::new(held.html_url).map_err(|_| MALFORMED)?;
        let body = rewritten(&was, Some(text), edit, Some(no))?.unwrap_or_else(|| was.clone());
        // GitHub keeps no empty comment.
        if body.trim().is_empty() {
            return Err(invalid());
        }
        if body == was {
            return Ok(link);
        }
        let answer = self.judged_write(Method::PATCH, path, Some(&CommentBody { body: &body }))?;
        let now: CommentHeld = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        if now.id != cid {
            return Err(INCONSISTENT);
        }
        self.comment_on_issue(&now.html_url, cid)?;
        if now.body.as_deref().unwrap_or_default() != body {
            return Err(NOT_APPLIED);
        }
        WebLink::new(now.html_url).map_err(|_| MALFORMED)
    }
}
