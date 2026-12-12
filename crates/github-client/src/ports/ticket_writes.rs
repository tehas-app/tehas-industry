//! The tickets port's writes on GitHub, `TicketWrites` (I4, slice 8), and
//! what they share with the blueprints port's (`blueprint_writes`): who
//! may write, the read before a write, and one write sent once.
//!
//! Built: `apply` and its parts, `note` (a comment with its markers, by
//! `marker_write`), `mark`, `unmark`, `close`, `reopen`, `ensure_mark` and
//! `prepare` here; `file` and `edit` in `edit_writes`; `set_kind`, the
//! links (`wait_on`, `stop_waiting`, `add_part`, `remove_part`) and the
//! targets (`new_target`, `edit_target`) in `link_writes` (slice 8b), and
//! a ticket's target (`set_target`) there too (slice 19).
//! `set_priority` and `assign` answer `Refused(Unsupported)`
//! after the actor's check, as slice 2 answers what is not built yet, with
//! no request.
//!
//! Every write holds to these rules:
//! - Who: the factory's account in a scope that writes tickets (`Full`,
//!   `Agent`; a cycle's `Cycle` and `CycleMerge` a note with text alone, as
//!   tehas-ports' fake allows), a given token by its scope, or a person
//!   (GitHub then decides). Any other is `Forbidden` before any request;
//!   an anonymous one gets no write handle from slice 2's site at all.
//! - A 2xx is held to what was asked: a label put on is in the answer's
//!   list, one taken off is not, a close or a reopen answers that state.
//!   GitHub accepts a write from an account that may not make it and
//!   leaves the issue as it was; that is `Forbidden`, as the fake answers
//!   a person below write, for every actor.
//! - The issue is read first, one GraphQL question asking only what the
//!   write needs (a close or a reopen its state, a mark its labels), so a
//!   pull request's number is `NotFound` and a mark already on or off is
//!   done, with nothing sent. A failure of that read is its outcome with nothing
//!   sent: a passing one says `Sent::No`.
//! - The write is one request, a REST write or a GraphQL mutation, its
//!   body a typed struct sent as JSON in the request's body,
//!   never in its path or query; a label's name in a path is encoded. It
//!   is sent once and nothing sends it again: a time limit or a server's
//!   error after it went out is `Unavailable { sent: Maybe }`, which stays
//!   so for the caller to settle by a read (tehas-ports asks no settling
//!   of these writes). An answer after a 2xx that does not read is
//!   `Unread`, never a failure that invites a resend.
//! - Past the handle's deadline nothing is sent: `Unavailable { Timeout,
//!   sent: No }`, the read before a write and the write alike.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use tehas_ports::{
    Applied, At, BlueprintNo, CloseReason, CommentId, Did, Got, Item, Kind, Mark, MarkName,
    MarkSpec, Marker, MarkerEdit, NewTicket, Outcome, Posted, Priority, Refusal, Revision, Scope,
    Sent, Step, StepPart, TargetEdit, TargetId, TicketKey, TicketWrites, Unprepared, WebLink,
};

use super::board_cache::around;
use super::issue_reads::{
    self, ByNumber, INCONSISTENT, INVALID, Items, MALFORMED, Page, Var, of_item, project_vars,
};
use super::marker_write;
use super::pools::Asked;
use super::rest_shapes::{CommentBody, LabelsBody, Made, StateBody, StateSet};
use super::site::Cred;
use super::tickets::number;
use super::wire::Ask;
use super::words;
use crate::{Answer, Method, encoded};

/// What a write is, for who may make it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Grant {
    /// One a cycle may make with text alone: a note, a ticket filed or
    /// edited, a blueprint opened, commented on or edited.
    Text,
    /// One of the factory's: a mark, a close, a link, a target, a type,
    /// the labels made, and a comment's edit, which tehas-ports' fake lets
    /// no cycle make.
    Factory,
}

/// The field the read before a close or a reopen asks of the issue: its
/// state alone, so an issue with many labels closes as any other.
pub(crate) const STATE_FIELDS: &str = "state";

/// The fields the read before a mark or an unmark asks of the issue: its
/// labels, one page.
pub(crate) const LABELS_FIELDS: &str = "labels(first: 100) { totalCount nodes { name } }";

/// The question `ensure_mark` asks first: the project's label of a name.
pub(crate) const LABEL: &str = "query($owner: String!, $name: String!, $label: String!) { repository(owner: $owner, name: $name) { label(name: $label) { name color description } } }";

/// GitHub's message in a 404 to taking off a label the issue does not
/// carry. Any other 404 is the issue or the project gone or hidden.
const NO_LABEL: &str = "Label does not exist";

#[derive(Deserialize)]
pub(crate) struct Name {
    pub(crate) name: String,
}

#[derive(Deserialize)]
struct StateNode {
    state: String,
}

#[derive(Deserialize)]
struct LabelsNode {
    labels: Page<Name>,
}

#[derive(Deserialize)]
struct LabelOf {
    label: Option<LabelNode>,
}

#[derive(Deserialize)]
struct LabelNode {
    color: String,
    #[serde(default)]
    description: Option<String>,
}

/// GitHub's answer to a label made or changed: the label as it is now.
#[derive(Deserialize)]
struct LabelMade {
    name: String,
    color: String,
    #[serde(default)]
    description: Option<String>,
}

/// GitHub's message in an error's answer.
#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    message: Option<String>,
}

/// The body of a label made, or of what changes of one (no name).
#[derive(Serialize)]
struct LabelBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
}

/// A failure of the read before a write: the write was not sent.
pub(crate) fn unsent(o: Outcome) -> Outcome {
    match o {
        Outcome::Unavailable { why, .. } => Outcome::Unavailable {
            why,
            sent: Sent::No,
        },
        other => other,
    }
}

/// `text` ends with `tail`, ASCII case folded: GitHub names a project in
/// any case.
pub(crate) fn ends_with_folded(text: &str, tail: &str) -> bool {
    text.len() >= tail.len()
        && text.is_char_boundary(text.len() - tail.len())
        && text[text.len() - tail.len()..].eq_ignore_ascii_case(tail)
}

/// A mark's label; `Refused(Invalid)` for a mark no label is.
pub(crate) fn label_of(mark: &Mark) -> Got<String> {
    let label = words::mark_name(mark);
    if label.is_empty() {
        return Err(INVALID);
    }
    Ok(label)
}

/// GitHub's word for why an issue closes.
fn close_word(reason: &CloseReason) -> &'static str {
    match reason {
        CloseReason::Done => "completed",
        CloseReason::NotPlanned => "not_planned",
        CloseReason::Duplicate(_) => "duplicate",
    }
}

/// The labels a 2xx to a label write says the issue carries now.
fn labels_after(answer: &Answer) -> Got<Vec<String>> {
    let labels: Vec<Name> = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
    Ok(labels.into_iter().map(|l| l.name).collect())
}

/// A 2xx GitHub gave to a write it did not apply: it accepts a mark, a
/// close or a reopen from an account that may not make it and leaves the
/// issue as it was. tehas-ports' fake answers such a write `Forbidden`
/// (`below_write_may`), and so does this adapter, for every actor.
pub(crate) const NOT_APPLIED: Outcome = Outcome::Forbidden;

/// The question `prepare` asks first: each of tehas's labels on the
/// project, the `i`th under the alias `l<i>` and its name in the variable
/// `$l<i>`, so no name is written into the question's text.
pub(crate) fn labels_question(count: usize) -> String {
    let decls: String = (0..count).map(|i| format!(", $l{i}: String!")).collect();
    let each: Vec<String> = (0..count)
        .map(|i| format!("l{i}: label(name: $l{i}) {{ name color description }}"))
        .collect();
    format!(
        "query($owner: String!, $name: String!{decls}) {{ repository(owner: $owner, name: $name) {{ {} }} }}",
        each.join(" ")
    )
}

/// Whether a failure is the whole site's, not one label's: after it,
/// `prepare` tries no other label.
fn site_wide(o: &Outcome) -> bool {
    matches!(
        o,
        Outcome::SignedOut
            | Outcome::Forbidden
            | Outcome::Spent { .. }
            | Outcome::Unavailable { .. }
    )
}

impl Items {
    /// Whether this handle's actor may make a write of `grant`; `bare`: it
    /// carries text alone, no marker, mark or field. `Forbidden` before any
    /// request otherwise.
    pub(crate) fn may(&self, grant: Grant, bare: bool) -> Did {
        let scope = match &self.h.cred {
            Cred::Ours(s) | Cred::Given(_, _, s) => *s,
            // A person's own standing on GitHub decides; a write GitHub
            // accepts and does not apply is `Forbidden` from its answer.
            Cred::Person(..) | Cred::Operator(_) => return Ok(()),
            Cred::Deploy(_) | Cred::Anonymous => return Err(Outcome::Forbidden),
        };
        let ok = match scope {
            Scope::Full | Scope::Agent => true,
            Scope::Cycle | Scope::CycleMerge => grant == Grant::Text && bare,
            // A planning turn, a reader, a files token, and a scope this
            // copy does not know write no ticket.
            _ => false,
        };
        if ok { Ok(()) } else { Err(Outcome::Forbidden) }
    }

    /// One write: past the deadline a timeout with nothing sent, the
    /// actor's check, then `write`; its failure counted once for the
    /// pass's report.
    pub(crate) fn writing<T>(
        &mut self,
        grant: Grant,
        bare: bool,
        write: impl FnOnce(&mut Items) -> Got<T>,
    ) -> Got<T> {
        self.answer(|me| {
            me.may(grant, bare)?;
            write(me)
        })
    }

    /// A write this slice does not make: the actor's check, then
    /// `Refused(Unsupported)`, with no request (slice 2's pattern). `bare`
    /// as `may` takes it, so a cycle's write with markers is refused as
    /// the fake refuses it, before the answer that it is not built.
    pub(crate) fn not_built<T>(&mut self, grant: Grant, bare: bool) -> Got<T> {
        self.writing(grant, bare, |_| Err(Outcome::Refused(Refusal::Unsupported)))
    }

    /// The REST path of issue `n` of this project.
    pub(crate) fn issue_path(&self, n: u64) -> String {
        format!(
            "/repos/{}/{}/issues/{n}",
            self.h.shared.owner, self.h.shared.name
        )
    }

    /// The REST path of this project's labels.
    pub(crate) fn labels_path(&self) -> String {
        format!(
            "/repos/{}/{}/labels",
            self.h.shared.owner, self.h.shared.name
        )
    }

    /// The read before a write: `fields` of issue `n`, which must be this
    /// project's issue. Its failure is its outcome with nothing sent.
    pub(crate) fn before<T: serde::de::DeserializeOwned>(
        &mut self,
        n: u64,
        fields: &str,
    ) -> Got<T> {
        let read = |me: &mut Items| {
            let vars = project_vars(me, Some(n));
            let item: ByNumber = me.query(&of_item("", fields), &vars)?;
            me.issue(item.item, n)
        };
        read(self).map_err(unsent)
    }

    /// The read before a comment: that issue `n` is this project's issue.
    pub(crate) fn there(&mut self, n: u64) -> Did {
        let _: issue_reads::Head = self.before(n, "")?;
        Ok(())
    }

    /// The read before a close or a reopen: whether issue `n` is open.
    pub(crate) fn is_open(&mut self, n: u64) -> Got<bool> {
        let node: StateNode = self.before(n, STATE_FIELDS)?;
        match node.state.as_str() {
            "OPEN" => Ok(true),
            "CLOSED" => Ok(false),
            _ => Err(MALFORMED),
        }
    }

    /// The read before a mark or an unmark: issue `n`'s labels. More than
    /// one page holds is `Unread(Cut)`, never a short list.
    pub(crate) fn labels(&mut self, n: u64) -> Got<Vec<String>> {
        let node: LabelsNode = self.before(n, LABELS_FIELDS)?;
        Ok(node
            .labels
            .one_page()?
            .into_iter()
            .map(|l| l.name)
            .collect())
    }

    /// One write as the handle's actor, its body `body` as JSON, sent
    /// once: a REST write, or a GraphQL mutation when `path` is GitHub's
    /// GraphQL endpoint. GitHub's answer unread, for a caller that reads
    /// its status first. None sends no body.
    ///
    /// Every write here goes out through this one, so slice 9's read cache
    /// is told of each as 1.x's `Client` told its cache
    /// (the REST write and the mutation, gone at I4 slice 23):
    /// `BoardCache::wrote(project)` here, by `board_cache::around`, the
    /// helper the code host's writes send through too, after the read
    /// before the write
    /// and every refusal (a refused write invalidates nothing) and before
    /// the send step's own deadline and hold checks (a write held or past
    /// its deadline still invalidates); and again once `send_as_actor` has
    /// returned, whatever it returned, so a read that began while the
    /// write was out is not kept either. The close's fallback PATCH and
    /// the comment's POST come through here too. Invalidating once too
    /// often costs a read again, the safe direction.
    pub(crate) fn send_write<B: Serialize>(
        &mut self,
        method: Method,
        path: String,
        body: Option<&B>,
    ) -> Got<Answer> {
        let asked = Asked::of(&method, &path, true);
        let mut ask = Ask::new(method, path);
        ask.body = body
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| INVALID)?;
        let project = self.project();
        let h = &mut self.h;
        around(self.cache.as_deref(), &project, || {
            h.send_as_actor(asked, ask)
        })
    }

    /// A write's answer when it is done, else its outcome.
    pub(crate) fn judged_write<B: Serialize>(
        &mut self,
        method: Method,
        path: String,
        body: Option<&B>,
    ) -> Got<Answer> {
        let asked = Asked::of(&method, &path, true);
        let answer = self.send_write(method, path, body)?;
        self.h.judged(&answer, asked)?;
        Ok(answer)
    }

    /// A comment on issue `n`, its text and markers written by
    /// `marker_write` on the item `item`: refused before any request when
    /// they would not read back, then the issue read, then one `POST`.
    pub(crate) fn comment_on(
        &mut self,
        n: u64,
        item: Option<BlueprintNo>,
        text: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        let body = marker_write::write(text, markers, item)?;
        // GitHub takes no empty comment.
        if body.trim().is_empty() {
            return Err(INVALID);
        }
        self.there(n)?;
        let path = format!("{}/comments", self.issue_path(n));
        let answer = self.judged_write(Method::POST, path, Some(&CommentBody { body: &body }))?;
        self.posted(&answer, n)
    }

    /// The comment GitHub says it made on issue `n`: its REST id, the one
    /// slice 5's reads give a comment, and its link. An answer that does
    /// not read is `Unread(Malformed)`, one that names another issue or
    /// project `Unread(Inconsistent)`.
    fn posted(&self, answer: &Answer, n: u64) -> Got<Posted<CommentId>> {
        let made: Made = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let tail = format!("/{}/issues/{n}#issuecomment-{}", self.project(), made.id);
        if !ends_with_folded(&made.html_url, &tail) {
            return Err(INCONSISTENT);
        }
        let link = WebLink::new(made.html_url).map_err(|_| MALFORMED)?;
        Ok(Posted::new(CommentId::new(made.id.to_string()), link))
    }

    /// Issue `n`'s state set to `state` with why, and the answer held to
    /// it: a 2xx whose issue is not in that state is `NOT_APPLIED`, one
    /// that does not read `Unread(Malformed)`.
    fn set_state(&mut self, n: u64, state: &str, reason: Option<&str>) -> Did {
        let path = self.issue_path(n);
        let body = StateBody {
            state,
            state_reason: reason,
        };
        let answer = self.judged_write(Method::PATCH, path, Some(&body))?;
        state_held(&answer, state)
    }

    /// Issue `n` closed with `word`, unless it is closed already, which is
    /// done with nothing sent. `duplicate`: 1.0's fallback is kept as 1.0
    /// wrote it (workshop-sync/src/github.rs, `close_issue`, lines 1499 to
    /// 1510): GitHub's 422 to a duplicate closes it as not planned, by a
    /// second request. That one is no resend: the first was refused, and
    /// a refusal is an answer, not a write that may have landed.
    pub(crate) fn close_issue(&mut self, n: u64, word: &str, duplicate: bool) -> Did {
        if !self.is_open(n)? {
            return Ok(());
        }
        let path = self.issue_path(n);
        let body = StateBody {
            state: "closed",
            state_reason: Some(word),
        };
        let answer = self.send_write(Method::PATCH, path, Some(&body))?;
        match self.h.judged(&answer, Asked::Write) {
            Err(Outcome::Refused(_)) if answer.status == 422 && duplicate => {
                self.set_state(n, "closed", Some("not_planned"))
            }
            Err(o) => Err(o),
            Ok(()) => state_held(&answer, "closed"),
        }
    }

    /// The presence checks compare the name ignoring ASCII case, as the
    /// reads of the adapter and the code host's own mark writes do: the
    /// site holds one label per name whatever the case, so a ticket the
    /// read names marked can carry the row in the repository's own
    /// spelling, and a 2xx's answer must hold the label after it is put
    /// on in any case, GitHub answering with its own spelling.
    fn mark_on(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let label = label_of(mark)?;
        let n = number(key)?;
        let carries = |labels: &[String]| labels.iter().any(|l| l.eq_ignore_ascii_case(&label));
        if carries(&self.labels(n)?) {
            return Ok(());
        }
        let path = format!("{}/labels", self.issue_path(n));
        let answer =
            self.judged_write(Method::POST, path, Some(&LabelsBody { labels: [&label] }))?;
        if carries(&labels_after(&answer)?) {
            Ok(())
        } else {
            Err(NOT_APPLIED)
        }
    }

    /// GitHub's 404 that says the label is not there is done: the issue no
    /// longer has it, which is the aim, as 1.0 read it
    /// (workshop-sync/src/github.rs line 1459, millwright/src/github.rs
    /// line 958). Any other 404 is the issue or the project gone or hidden
    /// since it was read: `NotFound`. A 2xx's answer must not hold the
    /// label. The presence checks compare the name ignoring ASCII case as
    /// the reads do, and the DELETE names the label as the ticket holds
    /// it, the repository's own spelling of the row, never the table's,
    /// so the request answers for the label the site actually holds.
    fn mark_off(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let label = label_of(mark)?;
        let n = number(key)?;
        let Some(held) = self
            .labels(n)?
            .into_iter()
            .find(|l| l.eq_ignore_ascii_case(&label))
        else {
            return Ok(());
        };
        let path = format!("{}/labels/{}", self.issue_path(n), encoded(&held));
        let answer = self.send_write::<()>(Method::DELETE, path, None)?;
        if answer.status == 404 {
            let said: Option<Said> = serde_json::from_slice(&answer.body).ok();
            if said.and_then(|s| s.message).as_deref() == Some(NO_LABEL) {
                return Ok(());
            }
        }
        self.h.judged(&answer, Asked::Write)?;
        if labels_after(&answer)?
            .iter()
            .any(|l| l.eq_ignore_ascii_case(&label))
        {
            Err(NOT_APPLIED)
        } else {
            Ok(())
        }
    }

    fn reopen_issue(&mut self, key: &TicketKey) -> Did {
        let n = number(key)?;
        if self.is_open(n)? {
            return Ok(());
        }
        self.set_state(n, "open", None)
    }

    /// A project's own label made, or its colour and text put back where
    /// the spec gives them; already as the spec says is done with nothing
    /// sent. A name that is one of tehas's labels, in any case, is
    /// `Refused(Invalid)`: those are `prepare`'s, and the site holds one
    /// label per name whatever the case, so such a name is the row, never
    /// a project's own mark beside it.
    fn ensure(&mut self, spec: &MarkSpec) -> Did {
        let name = spec.name.as_str();
        if !matches!(words::mark_of(name), Some(Mark::Project(_))) {
            return Err(INVALID);
        }
        let read = |me: &mut Items| {
            let mut vars = project_vars(me, None);
            vars.push(("label", Var::Text(name.to_owned())));
            let found: LabelOf = me.query(LABEL, &vars)?;
            Ok(found.label)
        };
        let found = read(self).map_err(unsent)?;
        let colour = spec
            .colour
            .as_ref()
            .map(|c| c.as_str().to_ascii_lowercase());
        let about = spec.about.as_deref();
        let Some(have) = found else {
            let made = LabelBody {
                name: Some(name),
                color: colour.as_deref(),
                description: about,
            };
            let path = self.labels_path();
            self.judged_write(Method::POST, path, Some(&made))?;
            return Ok(());
        };
        let change = LabelBody {
            name: None,
            color: colour
                .as_deref()
                .filter(|c| !c.eq_ignore_ascii_case(&have.color)),
            description: about.filter(|a| Some(*a) != have.description.as_deref()),
        };
        if change.color.is_none() && change.description.is_none() {
            return Ok(());
        }
        let path = format!("{}/{}", self.labels_path(), encoded(name));
        self.judged_write(Method::PATCH, path, Some(&change))?;
        Ok(())
    }

    /// One of tehas's labels made, or its colour and text put back as
    /// tehas's table gives them, whatever the others: one question for
    /// this label, then a request only when it is not as the table says.
    /// A project's own mark, or one no label is, is `Refused(Invalid)`
    /// before any request: a project's own is `ensure`'s.
    fn prepare_label(&mut self, mark: &Mark) -> Did {
        if matches!(mark, Mark::Project(_)) {
            return Err(INVALID);
        }
        let name = label_of(mark)?;
        let colour = words::label_colour(&name).ok_or(INVALID)?;
        let about = words::label_about(&name).unwrap_or_default();
        let read = |me: &mut Items| {
            let mut vars = project_vars(me, None);
            vars.push(("label", Var::Text(name.clone())));
            let found: LabelOf = me.query(LABEL, &vars)?;
            Ok(found.label)
        };
        let have = read(self).map_err(unsent)?;
        self.label_as_table(&name, colour, about, have)
    }

    /// Every one of tehas's labels made, or its colour and text put back
    /// as tehas's table gives them, in the table's order: one question for
    /// all of them first, then one request for each label not as the
    /// table says. A label already as it says is done with nothing sent.
    ///
    /// As tehas-ports' doc says, a label that cannot be made stops none of
    /// the others, and the first that failed is the answer. A failure of
    /// the whole site (signed out, forbidden, a spent budget, the site out
    /// of reach or past the deadline) stops it there: the others would
    /// fail alike, or are not to be sent. A failure of the question is
    /// the answer with no label named.
    fn prepare_labels(&mut self) -> Result<(), Unprepared> {
        let table: Vec<(&'static str, &'static str)> = words::label_colours().collect();
        let read = |me: &mut Items| {
            let mut vars: Vec<(String, Var)> = project_vars(me, None)
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            for (i, (name, _)) in table.iter().enumerate() {
                vars.push((format!("l{i}"), Var::Text((*name).to_owned())));
            }
            let mut found: HashMap<String, Option<LabelNode>> =
                me.query(&labels_question(table.len()), &vars)?;
            (0..table.len())
                .map(|i| found.remove(&format!("l{i}")).ok_or(MALFORMED))
                .collect::<Got<Vec<Option<LabelNode>>>>()
        };
        let found = read(self).map_err(|o| Unprepared::from(unsent(o)))?;
        let mut first: Option<Unprepared> = None;
        for ((name, colour), have) in table.into_iter().zip(found) {
            let about = words::label_about(name).unwrap_or_default();
            let Err(why) = self.label_as_table(name, colour, about, have) else {
                continue;
            };
            let stop = site_wide(&why);
            if first.is_none() {
                let mut failed = Unprepared::from(why);
                failed.mark = MarkName::new(name).ok();
                first = Some(failed);
            }
            if stop {
                break;
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// One of tehas's labels as the table gives it: made when `have` is
    /// none, else changed in what differs, else done with nothing sent.
    /// The 2xx must give the label as asked, else the write was not
    /// applied. Its name is compared ignoring ASCII case: GitHub finds a
    /// label by its name in any case, and a change keeps the case the
    /// project's label has.
    fn label_as_table(
        &mut self,
        name: &str,
        colour: &str,
        about: &str,
        have: Option<LabelNode>,
    ) -> Did {
        let (method, path, body) = match have {
            None => (
                Method::POST,
                self.labels_path(),
                LabelBody {
                    name: Some(name),
                    color: Some(colour),
                    description: Some(about),
                },
            ),
            Some(have) => {
                let change = LabelBody {
                    name: None,
                    color: Some(colour).filter(|c| !c.eq_ignore_ascii_case(&have.color)),
                    description: Some(about).filter(|a| Some(*a) != have.description.as_deref()),
                };
                if change.color.is_none() && change.description.is_none() {
                    return Ok(());
                }
                let path = format!("{}/{}", self.labels_path(), encoded(name));
                (Method::PATCH, path, change)
            }
        };
        let answer = self.judged_write(method, path, Some(&body))?;
        let made: LabelMade = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let held = made.name.eq_ignore_ascii_case(name)
            && made.color.eq_ignore_ascii_case(colour)
            && made.description.as_deref().unwrap_or_default() == about;
        if held { Ok(()) } else { Err(NOT_APPLIED) }
    }
}

/// A 2xx to a state set must name the state asked; else the write was not
/// applied (`NOT_APPLIED`).
fn state_held(answer: &Answer, state: &str) -> Did {
    let set: StateSet = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
    if set.state == state {
        Ok(())
    } else {
        Err(NOT_APPLIED)
    }
}

impl TicketWrites for Items {
    /// The parts in tehas-ports' order: the note when it has text or
    /// markers, each mark taken off, each put on, the close. The first
    /// part that fails stops the step; `Applied` names the parts done and
    /// the one that stopped it, and the note's answer comes back when its
    /// part was done.
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        let mut applied = Applied::default();
        let mut posted = None;
        if step.note.is_some() || !step.markers.is_empty() {
            let text = step.note.clone().unwrap_or_default();
            match self.note(key, &text, &step.markers) {
                Ok(p) => {
                    posted = Some(p);
                    applied.done.push(StepPart::Note);
                }
                Err(o) => {
                    applied.stopped = Some((StepPart::Note, o));
                    return (applied, None);
                }
            }
        }
        let parts = step
            .unmark
            .iter()
            .map(|m| StepPart::Unmark(m.clone()))
            .chain(step.mark.iter().map(|m| StepPart::Mark(m.clone())))
            .chain(step.close.iter().map(|_| StepPart::Close));
        for part in parts {
            let r = match &part {
                StepPart::Unmark(m) => self.unmark(key, m),
                StepPart::Mark(m) => self.mark(key, m),
                StepPart::Close => {
                    self.close(key, step.close.as_ref().unwrap_or(&CloseReason::Done))
                }
                // The note was written above.
                StepPart::Note => Ok(()),
            };
            if let Err(o) = r {
                applied.stopped = Some((part, o));
                return (applied, posted);
            }
            applied.done.push(part);
        }
        (applied, posted)
    }

    /// Every one of tehas's labels made or put back as its table gives
    /// it: `prepare_labels`. The failure the pass reports is the answer's.
    fn prepare(&mut self) -> Result<(), Unprepared> {
        let mut failed: Option<Unprepared> = None;
        self.writing(Grant::Factory, true, |me| {
            me.prepare_labels().map_err(|u| {
                let why = u.why.clone();
                failed = Some(u);
                why
            })
        })
        .map_err(|o| failed.take().unwrap_or_else(|| Unprepared::from(o)))
    }

    /// One of tehas's labels made or put back as its table gives it,
    /// whatever the others: `prepare_label`. Its failure is its own.
    fn prepare_one(&mut self, mark: &Mark) -> Did {
        self.writing(Grant::Factory, true, |me| me.prepare_label(mark))
    }

    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        self.writing(Grant::Factory, true, |me| me.ensure(spec))
    }

    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.writing(Grant::Factory, true, |me| me.mark_on(key, mark))
    }

    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.writing(Grant::Factory, true, |me| me.mark_off(key, mark))
    }

    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        self.writing(Grant::Factory, true, |me| {
            let n = number(key)?;
            let duplicate = matches!(reason, CloseReason::Duplicate(_));
            me.close_issue(n, close_word(reason), duplicate)
        })
    }

    /// A comment on the issue, which is the ticket's note where ticket and
    /// blueprint are one item: `comment_on`.
    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        self.writing(Grant::Text, markers.is_empty(), |me| {
            let n = number(key)?;
            me.comment_on(n, key.same_item(), body, markers)
        })
    }

    /// One `POST` of the issue, its text and markers as `marker_write`
    /// writes them: `file_ticket`. A ticket filed with anything beside its
    /// title and text is the factory's to file, as tehas-ports' fake holds
    /// it: a cycle's scope is `Forbidden` before any request.
    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        let bare = new.markers.is_empty()
            && new.marks.is_empty()
            && new.kind.is_none()
            && new.priority == Priority::Normal
            && new.target.is_none()
            && new.parent.is_none();
        self.writing(Grant::Text, bare, |me| me.file_ticket(new))
    }

    /// The issue's title and text, if still at `since`: `edit_issue`.
    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.writing(Grant::Text, *markers == MarkerEdit::default(), |me| {
            let n = number(key)?;
            me.edit_issue(n, key.same_item(), title, text, markers, since)
        })
    }

    fn reopen(&mut self, key: &TicketKey) -> Did {
        self.writing(Grant::Factory, true, |me| me.reopen_issue(key))
    }

    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        self.writing(Grant::Factory, true, |me| me.kind_set(key, kind))
    }

    fn set_priority(&mut self, _key: &TicketKey, _p: Priority) -> Did {
        self.not_built(Grant::Factory, true)
    }

    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.writing(Grant::Factory, true, |me| me.waits_on(key, on))
    }

    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.writing(Grant::Factory, true, |me| me.stops_waiting(key, on))
    }

    fn assign(&mut self, _key: &TicketKey, _who: &tehas_ports::AccountId) -> Did {
        self.not_built(Grant::Factory, true)
    }

    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.writing(Grant::Factory, true, |me| me.part_added(parent, child))
    }

    fn remove_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.writing(Grant::Factory, true, |me| me.part_removed(parent, child))
    }

    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        self.writing(Grant::Factory, true, |me| me.target_made(title, due))
    }

    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.writing(Grant::Factory, true, |me| me.target_changed(id, edit))
    }

    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        self.writing(Grant::Factory, true, |me| me.target_set(key, target))
    }
}
