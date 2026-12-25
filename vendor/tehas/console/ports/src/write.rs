//! Every write and its answer, as the journal records it: `Write`,
//! `WriteKind`, `Receipt`, `Posted`, `Writes`. One variant for every write
//! method of every port, each one request to the site but `Prepare` and
//! `Propose`. `TicketWrites::apply` is no write of its own: it is its parts.

use serde::{Deserialize, Serialize};

use crate::mark::unknown_tag;
use crate::{
    unknown, AccountId, At, Blobs, BlueprintNo, BlueprintWrites, Body, Branch, ChangeNo,
    CloseReason, CodeHostWrites, CommentId, CommitId, Did, Got, Item, Kind, Mark, MarkSpec, Marker,
    MarkerEdit, MergeHow, NewBlueprint, NewChange, NewTicket, Outcome, Proposal, Proposed, Refusal,
    Revision, Sha256, TagName, TargetEdit, TargetId, TicketKey, TicketWrites, WebLink,
};

/// One write, as the journal records it before it is sent. A row names its
/// files by sum and keeps its bodies summed, so it holds no bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Write {
    /// Put a mark on a ticket.
    Mark {
        /// The ticket.
        ticket: TicketKey,
        /// The mark.
        mark: Mark,
    },
    /// Take a mark off a ticket.
    Unmark {
        /// The ticket.
        ticket: TicketKey,
        /// The mark.
        mark: Mark,
    },
    /// Close a ticket.
    Close {
        /// The ticket.
        ticket: TicketKey,
        /// Why.
        reason: CloseReason,
    },
    /// Write a note on a ticket.
    TicketNote {
        /// The ticket.
        ticket: TicketKey,
        /// The note's text.
        body: Body,
        /// Our markers, beside it.
        markers: Vec<Marker>,
    },
    /// File a new ticket.
    FileTicket(NewTicket),
    /// Edit a ticket's own title and text, if still at `since`.
    EditTicket {
        /// The ticket.
        ticket: TicketKey,
        /// The new title, if it changes.
        title: Option<String>,
        /// The new text, if it changes.
        text: Option<Body>,
        /// How its markers change.
        markers: MarkerEdit,
        /// The revision it must still be at.
        since: Revision,
    },
    /// Set a ticket's type, or take it off.
    SetKind {
        /// The ticket.
        ticket: TicketKey,
        /// The type.
        kind: Option<Kind>,
    },
    /// A ticket begins to wait on a ticket or a change.
    WaitOn {
        /// The ticket.
        ticket: TicketKey,
        /// What it waits on.
        on: Item,
    },
    /// A ticket stops waiting on a ticket or a change.
    StopWaiting {
        /// The ticket.
        ticket: TicketKey,
        /// What it waited on.
        on: Item,
    },
    /// Assign an account to a ticket.
    Assign {
        /// The ticket.
        ticket: TicketKey,
        /// The account.
        who: AccountId,
    },
    /// Make a ticket a part of another.
    AddPart {
        /// The ticket that gains a part.
        parent: TicketKey,
        /// The part.
        child: TicketKey,
    },
    /// Make a target.
    NewTarget {
        /// Its title.
        title: String,
        /// When it is due, if it has a date.
        due: Option<At>,
    },
    /// Change a target.
    EditTarget {
        /// The target.
        id: TargetId,
        /// The change.
        edit: TargetEdit,
    },
    /// Set a ticket's target, or take it off.
    SetTarget {
        /// The ticket.
        ticket: TicketKey,
        /// The target.
        target: Option<TargetId>,
    },
    /// Make sure the site can carry every mark of the factory.
    Prepare,
    /// Make sure a project's own mark exists.
    EnsureMark(MarkSpec),
    /// Open a new blueprint.
    OpenBlueprint(NewBlueprint),
    /// Edit a blueprint's title and body, if still at `since`.
    EditBlueprint {
        /// The blueprint.
        no: BlueprintNo,
        /// The new title, if it changes.
        title: Option<String>,
        /// The new body, if it changes.
        body: Option<Body>,
        /// How its markers change.
        markers: MarkerEdit,
        /// The revision it must still be at.
        since: Revision,
    },
    /// Write a comment on a blueprint.
    Comment {
        /// The blueprint.
        on: BlueprintNo,
        /// The comment's text.
        body: Body,
        /// Our markers, beside it.
        markers: Vec<Marker>,
    },
    /// Edit a comment, if still at `since`.
    EditComment {
        /// The comment.
        id: CommentId,
        /// The new text.
        body: Body,
        /// How its markers change.
        markers: MarkerEdit,
        /// The revision it must still be at.
        since: Revision,
    },
    /// Open a change.
    OpenChange(NewChange),
    /// Edit a change's title and body.
    EditChange {
        /// The change.
        no: ChangeNo,
        /// The new title, if it changes.
        title: Option<String>,
        /// The new body, if it changes.
        body: Option<Body>,
        /// How its markers change.
        markers: MarkerEdit,
    },
    /// Put a mark on a change.
    MarkChange {
        /// The change.
        no: ChangeNo,
        /// The mark.
        mark: Mark,
    },
    /// Take a mark off a change.
    UnmarkChange {
        /// The change.
        no: ChangeNo,
        /// The mark.
        mark: Mark,
    },
    /// Write a comment on a change.
    CommentChange {
        /// The change.
        no: ChangeNo,
        /// The comment's text.
        body: Body,
        /// Our markers, beside it.
        markers: Vec<Marker>,
    },
    /// Close a change unmerged.
    CloseChange {
        /// The change.
        no: ChangeNo,
    },
    /// Merge a change, if its head is still `head`.
    Merge {
        /// The change.
        no: ChangeNo,
        /// The head it must still be at.
        head: CommitId,
        /// How it merges.
        how: MergeHow,
    },
    /// Make a change a draft, or ready for review.
    SetDraft {
        /// The change.
        no: ChangeNo,
        /// True for a draft.
        draft: bool,
    },
    /// Merge a change, if its head is still `head` and it still merges
    /// into `base`, with the subject of the commit it makes and the drop
    /// of its branch after.
    MergeAs {
        /// The change.
        no: ChangeNo,
        /// The head it must still be at.
        head: CommitId,
        /// The branch it must still merge into.
        base: Branch,
        /// How it merges.
        how: MergeHow,
        /// The subject of the commit the merge makes, if given.
        subject: Option<String>,
        /// Delete the change's branch after the merge.
        drop_head: bool,
    },
    /// Commit files on a branch and open a change for them.
    Propose(Proposal),
    /// Tag a commit.
    Tag {
        /// The tag.
        name: TagName,
        /// The commit.
        at: CommitId,
    },
    /// A row this copy does not know: never sent.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

/// A write's answer: what it made, and where a person opens it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Posted<T> {
    /// What it made.
    pub id: T,
    /// Where a person opens it.
    pub link: WebLink,
}

impl<T> Posted<T> {
    /// What a write made, and where a person opens it.
    pub fn new(id: T, link: WebLink) -> Self {
        Self { id, link }
    }
}

/// What a write made, with where a person opens it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Receipt {
    /// Done, with nothing made.
    Done,
    /// A ticket closed, and the site's own time of the close when the site
    /// says one. The raiser of `ticket.closed` keys on it.
    Closed(Option<At>),
    /// A note or a comment.
    Comment(Posted<CommentId>),
    /// A ticket.
    Ticket(Posted<TicketKey>),
    /// A blueprint.
    Blueprint(Posted<BlueprintNo>),
    /// A change.
    Change(Posted<ChangeNo>),
    /// A `Propose`: the change and the head it opened at.
    Proposed(Proposed),
    /// A target.
    Target(TargetId),
    /// An edit, and where a person opens what it edited.
    Edited(WebLink),
    /// A `MergeAs`: the change is merged. A branch named here was to be
    /// deleted and still stands, or may; the merge is done all the same
    /// and is never sent again for it.
    Merged(Option<Branch>),
    /// An answer this copy does not know.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

/// The kind of a write, in our words, one per variant. The store maps each
/// to the word its column of kinds holds; this crate holds no store word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum WriteKind {
    /// A mark put on a ticket.
    Mark,
    /// A mark taken off a ticket.
    Unmark,
    /// A ticket closed.
    Close,
    /// A note on a ticket.
    TicketNote,
    /// A ticket filed.
    FileTicket,
    /// A ticket's title and text edited.
    EditTicket,
    /// A ticket's type set.
    SetKind,
    /// A ticket made to wait.
    WaitOn,
    /// A ticket's wait taken off.
    StopWaiting,
    /// An account assigned to a ticket.
    Assign,
    /// A part added to a ticket.
    AddPart,
    /// A target made.
    NewTarget,
    /// A target changed.
    EditTarget,
    /// A ticket's target set.
    SetTarget,
    /// The factory's marks made ready.
    Prepare,
    /// A project's own mark made sure of.
    EnsureMark,
    /// A blueprint opened.
    OpenBlueprint,
    /// A blueprint's title and body edited.
    EditBlueprint,
    /// A comment on a blueprint.
    Comment,
    /// A comment edited.
    EditComment,
    /// A change opened.
    OpenChange,
    /// A change's title and body edited.
    EditChange,
    /// A mark put on a change.
    MarkChange,
    /// A mark taken off a change.
    UnmarkChange,
    /// A comment on a change.
    CommentChange,
    /// A change closed unmerged.
    CloseChange,
    /// A change merged.
    Merge,
    /// A change made a draft or ready.
    SetDraft,
    /// A change merged with a subject or its branch dropped.
    MergeAs,
    /// Files proposed as a change.
    Propose,
    /// A commit tagged.
    Tag,
    /// A kind this copy does not know.
    #[serde(other)]
    Unknown,
}

impl Write {
    /// The write's kind, one per variant.
    pub fn kind(&self) -> WriteKind {
        match self {
            Write::Mark { .. } => WriteKind::Mark,
            Write::Unmark { .. } => WriteKind::Unmark,
            Write::Close { .. } => WriteKind::Close,
            Write::TicketNote { .. } => WriteKind::TicketNote,
            Write::FileTicket(_) => WriteKind::FileTicket,
            Write::EditTicket { .. } => WriteKind::EditTicket,
            Write::SetKind { .. } => WriteKind::SetKind,
            Write::WaitOn { .. } => WriteKind::WaitOn,
            Write::StopWaiting { .. } => WriteKind::StopWaiting,
            Write::Assign { .. } => WriteKind::Assign,
            Write::AddPart { .. } => WriteKind::AddPart,
            Write::NewTarget { .. } => WriteKind::NewTarget,
            Write::EditTarget { .. } => WriteKind::EditTarget,
            Write::SetTarget { .. } => WriteKind::SetTarget,
            Write::Prepare => WriteKind::Prepare,
            Write::EnsureMark(_) => WriteKind::EnsureMark,
            Write::OpenBlueprint(_) => WriteKind::OpenBlueprint,
            Write::EditBlueprint { .. } => WriteKind::EditBlueprint,
            Write::Comment { .. } => WriteKind::Comment,
            Write::EditComment { .. } => WriteKind::EditComment,
            Write::OpenChange(_) => WriteKind::OpenChange,
            Write::EditChange { .. } => WriteKind::EditChange,
            Write::MarkChange { .. } => WriteKind::MarkChange,
            Write::UnmarkChange { .. } => WriteKind::UnmarkChange,
            Write::CommentChange { .. } => WriteKind::CommentChange,
            Write::CloseChange { .. } => WriteKind::CloseChange,
            Write::Merge { .. } => WriteKind::Merge,
            Write::SetDraft { .. } => WriteKind::SetDraft,
            Write::MergeAs { .. } => WriteKind::MergeAs,
            Write::Propose(_) => WriteKind::Propose,
            Write::Tag { .. } => WriteKind::Tag,
            Write::Unknown => WriteKind::Unknown,
        }
    }

    /// True for a write that only sets a state: made twice it leaves what it
    /// leaves made once, so the same one may go again while the end of the
    /// first is unknown (`Sent::Maybe`).
    pub fn sets_state(&self) -> bool {
        matches!(
            self,
            Write::Mark { .. }
                | Write::Unmark { .. }
                | Write::MarkChange { .. }
                | Write::UnmarkChange { .. }
                | Write::Close { .. }
                | Write::CloseChange { .. }
                | Write::SetDraft { .. }
                | Write::SetKind { .. }
                | Write::SetTarget { .. }
                | Write::Assign { .. }
                | Write::WaitOn { .. }
                | Write::StopWaiting { .. }
                | Write::AddPart { .. }
        )
    }

    /// True for a write that changes the text, title or markers of an item.
    pub fn edits(&self) -> bool {
        matches!(
            self,
            Write::EditTicket { .. }
                | Write::EditBlueprint { .. }
                | Write::EditComment { .. }
                | Write::EditChange { .. }
        )
    }

    /// True when this write sets otherwise the state that `earlier` sets on
    /// the same item: sent while the end of `earlier` is unknown, it could be
    /// undone by it landing late. Two edits of one item do that whatever
    /// their text or revision, the same edit too. No write opens a ticket again or takes an
    /// assignee or a part off, so nothing undoes those three; a closed ticket
    /// keeps its reason.
    pub fn undoes(&self, earlier: &Write) -> bool {
        match (self, earlier) {
            (
                Write::Mark { ticket, mark },
                Write::Unmark {
                    ticket: on,
                    mark: was,
                },
            )
            | (
                Write::Unmark { ticket, mark },
                Write::Mark {
                    ticket: on,
                    mark: was,
                },
            ) => ticket == on && mark == was,
            (Write::MarkChange { no, mark }, Write::UnmarkChange { no: on, mark: was })
            | (Write::UnmarkChange { no, mark }, Write::MarkChange { no: on, mark: was }) => {
                no == on && mark == was
            }
            (Write::SetDraft { no, draft }, Write::SetDraft { no: on, draft: was }) => {
                no == on && draft != was
            }
            (
                Write::SetKind { ticket, kind },
                Write::SetKind {
                    ticket: on,
                    kind: was,
                },
            ) => ticket == on && kind != was,
            (
                Write::SetTarget { ticket, target },
                Write::SetTarget {
                    ticket: on,
                    target: was,
                },
            ) => ticket == on && target != was,
            (
                Write::WaitOn { ticket, on },
                Write::StopWaiting {
                    ticket: of,
                    on: was,
                },
            )
            | (
                Write::StopWaiting { ticket, on },
                Write::WaitOn {
                    ticket: of,
                    on: was,
                },
            ) => ticket == of && on == was,
            (Write::EditTicket { ticket, .. }, Write::EditTicket { ticket: on, .. }) => {
                ticket == on
            }
            (Write::EditBlueprint { no, .. }, Write::EditBlueprint { no: on, .. }) => no == on,
            (Write::EditComment { id, .. }, Write::EditComment { id: on, .. }) => id == on,
            (Write::EditChange { no, .. }, Write::EditChange { no: on, .. }) => no == on,
            _ => false,
        }
    }

    /// The same write with every `Body::Text` as `Body::Summed`: what the
    /// journal's row keeps. The ports never hash; the caller gives the sum:
    /// `sha256` answers the sha-256 of a body's text, as an adapter computes
    /// it at the edge, and the length is the text's. A body whose digest it
    /// does not give (None) makes the write `Refused(Invalid)`. A body
    /// already summed asks for none.
    pub fn summed(&self, mut sha256: impl FnMut(&str) -> Option<Sha256>) -> Got<Write> {
        let mut w = self.clone();
        let body = match &mut w {
            Write::TicketNote { body, .. }
            | Write::Comment { body, .. }
            | Write::EditComment { body, .. }
            | Write::CommentChange { body, .. }
            | Write::EditTicket {
                text: Some(body), ..
            }
            | Write::EditBlueprint {
                body: Some(body), ..
            }
            | Write::EditChange {
                body: Some(body), ..
            }
            | Write::FileTicket(NewTicket { text: body, .. })
            | Write::OpenBlueprint(NewBlueprint { body, .. })
            | Write::OpenChange(NewChange { body, .. })
            | Write::Propose(Proposal {
                change: NewChange { body, .. },
                ..
            }) => body,
            _ => return Ok(w),
        };
        *body = body
            .summed(&mut sha256)
            .ok_or(Outcome::Refused(Refusal::Invalid))?;
        Ok(w)
    }
}

/// Sends one write to its port.
pub trait Writes {
    /// Send one write. A `Body::Summed` is `Refused(Invalid)`: the journal
    /// sends the write it was given and records its summed form. Files come
    /// from `files` by sum.
    fn send(&mut self, w: &Write, files: &dyn Blobs) -> Got<Receipt>;
    /// True for a read-only host's writer.
    fn read_only(&self) -> bool;
}

/// Sends each variant to its port's write method. Owns its handles.
pub struct Writer {
    /// The tickets write handle.
    pub tickets: Box<dyn TicketWrites + Send>,
    /// The blueprints write handle.
    pub blueprints: Box<dyn BlueprintWrites + Send>,
    /// The code host write handle.
    pub code_host: Box<dyn CodeHostWrites + Send>,
}

/// The text of a body as a port method takes it. A `Body::Summed` is
/// `Refused(Invalid)`: a summed row is never sent.
fn text(body: &Body) -> Got<&str> {
    match body {
        Body::Text(t) => Ok(t),
        Body::Summed(_) => Err(Outcome::Refused(Refusal::Invalid)),
    }
}

fn opt_text(body: &Option<Body>) -> Got<Option<&str>> {
    body.as_ref().map(text).transpose()
}

impl Writes for Writer {
    /// An unknown write is `Refused(Invalid)` before any request. A write
    /// that makes nothing answers `Receipt::Done`; an edit, where a person
    /// opens what it edited; a `MergeAs`, the branch that still stands.
    fn send(&mut self, w: &Write, files: &dyn Blobs) -> Got<Receipt> {
        let done = |r: Did| r.map(|()| Receipt::Done);
        let t = &mut self.tickets;
        let b = &mut self.blueprints;
        let c = &mut self.code_host;
        match w {
            Write::Mark { ticket, mark } => done(t.mark(ticket, mark)),
            Write::Unmark { ticket, mark } => done(t.unmark(ticket, mark)),
            Write::Close { ticket, reason } => t.close_at(ticket, reason).map(Receipt::Closed),
            Write::TicketNote {
                ticket,
                body,
                markers,
            } => t.note(ticket, text(body)?, markers).map(Receipt::Comment),
            Write::FileTicket(new) => t.file(new).map(Receipt::Ticket),
            Write::EditTicket {
                ticket,
                title,
                text: body,
                markers,
                since,
            } => t
                .edit(ticket, title.as_deref(), opt_text(body)?, markers, since)
                .map(Receipt::Edited),
            Write::SetKind { ticket, kind } => done(t.set_kind(ticket, kind.as_ref())),
            Write::WaitOn { ticket, on } => done(t.wait_on(ticket, on)),
            Write::StopWaiting { ticket, on } => done(t.stop_waiting(ticket, on)),
            Write::Assign { ticket, who } => done(t.assign(ticket, who)),
            Write::AddPart { parent, child } => done(t.add_part(parent, child)),
            Write::NewTarget { title, due } => t.new_target(title, *due).map(Receipt::Target),
            Write::EditTarget { id, edit } => done(t.edit_target(id, edit)),
            Write::SetTarget { ticket, target } => done(t.set_target(ticket, target.as_ref())),
            Write::Prepare => done(t.prepare().map_err(|u| u.why)),
            Write::EnsureMark(spec) => done(t.ensure_mark(spec)),
            Write::OpenBlueprint(new) => b.open(new).map(Receipt::Blueprint),
            Write::EditBlueprint {
                no,
                title,
                body,
                markers,
                since,
            } => b
                .edit(*no, title.as_deref(), opt_text(body)?, markers, since)
                .map(Receipt::Edited),
            Write::Comment { on, body, markers } => {
                b.comment(*on, text(body)?, markers).map(Receipt::Comment)
            }
            Write::EditComment {
                id,
                body,
                markers,
                since,
            } => b
                .edit_comment(id, text(body)?, markers, since)
                .map(Receipt::Edited),
            Write::OpenChange(new) => c.open_change(new).map(Receipt::Change),
            Write::EditChange {
                no,
                title,
                body,
                markers,
            } => c
                .edit_change(*no, title.as_deref(), opt_text(body)?, markers)
                .map(Receipt::Edited),
            Write::MarkChange { no, mark } => done(c.mark_change(*no, mark)),
            Write::UnmarkChange { no, mark } => done(c.unmark_change(*no, mark)),
            Write::CommentChange { no, body, markers } => c
                .comment_change(*no, text(body)?, markers)
                .map(Receipt::Comment),
            Write::CloseChange { no } => done(c.close_change(*no)),
            Write::Merge { no, head, how } => done(c.merge(*no, head, *how)),
            Write::SetDraft { no, draft } => done(c.set_draft(*no, *draft)),
            Write::MergeAs {
                no,
                head,
                base,
                how,
                subject,
                drop_head,
            } => c
                .merge_as(*no, head, base, *how, subject.as_deref(), *drop_head)
                .map(Receipt::Merged),
            Write::Propose(p) => match c.propose(p, files) {
                Ok(proposed) => Ok(Receipt::Proposed(proposed)),
                Err(applied) => Err(applied
                    .stopped
                    .map_or(Outcome::Unread(crate::Unread::Inconsistent), |(_, o)| o)),
            },
            Write::Tag { name, at } => done(c.tag(name, at)),
            Write::Unknown => Err(Outcome::Refused(Refusal::Invalid)),
        }
    }

    /// False: a `Writer` sends every write. A read-only host's writer is
    /// [`ReadOnly`].
    fn read_only(&self) -> bool {
        false
    }
}

/// The writer of a read-only host (`TEHAS_READ_ONLY`, #608): it sends
/// nothing and answers `Refused(ReadOnly)`. The journal asks it first, so
/// a write of a read-only host makes no request and records no row.
pub struct ReadOnly;

impl Writes for ReadOnly {
    fn send(&mut self, _: &Write, _: &dyn Blobs) -> Got<Receipt> {
        Err(Outcome::Refused(Refusal::ReadOnly))
    }

    fn read_only(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;

    fn ticket(n: u64) -> TicketKey {
        TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
    }

    /// The pairs that set one state two ways, each on one item. Every write
    /// of a pair undoes the other, none undoes itself, and none a write of
    /// another item.
    #[test]
    fn a_write_undoes_the_one_that_sets_the_same_state_otherwise() {
        let pairs = |n: u64| {
            let (t, no) = (ticket(n), ChangeNo::new(n).unwrap());
            let mark = Mark::State(State::Running);
            let on = Item::Ticket(ticket(90));
            let target = |id: &str| Write::SetTarget {
                ticket: ticket(n),
                target: Some(TargetId::new(id)),
            };
            [
                (
                    Write::Mark {
                        ticket: t.clone(),
                        mark: mark.clone(),
                    },
                    Write::Unmark {
                        ticket: t.clone(),
                        mark: mark.clone(),
                    },
                ),
                (
                    Write::MarkChange {
                        no,
                        mark: mark.clone(),
                    },
                    Write::UnmarkChange { no, mark },
                ),
                (
                    Write::SetDraft { no, draft: true },
                    Write::SetDraft { no, draft: false },
                ),
                (
                    Write::WaitOn {
                        ticket: t.clone(),
                        on: on.clone(),
                    },
                    Write::StopWaiting { ticket: t, on },
                ),
                (target("1"), target("2")),
            ]
        };
        for ((a, b), (far, _)) in pairs(7).into_iter().zip(pairs(8)) {
            assert!(a.undoes(&b) && b.undoes(&a), "{a:?}");
            assert!(!a.undoes(&a) && !b.undoes(&b), "{a:?}");
            assert!(!far.undoes(&b), "{far:?}");
            assert!(a.sets_state() && b.sets_state(), "{a:?}");
        }
        let running = Write::Mark {
            ticket: ticket(7),
            mark: Mark::State(State::Running),
        };
        let parked = Write::Unmark {
            ticket: ticket(7),
            mark: Mark::State(State::NeedsPerson),
        };
        assert!(!parked.undoes(&running), "another mark");
        let note = Write::TicketNote {
            ticket: ticket(7),
            body: Body::Text("x".into()),
            markers: vec![],
        };
        assert!(!note.sets_state() && !note.undoes(&running));
    }
}
