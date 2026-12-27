//! The blueprints port: what a cycle works from, its text, comments with
//! their editors, edit histories and attachments, and its two traits,
//! `Blueprints` and `BlueprintWrites`.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::{
    Account, At, AttachmentId, BlueprintNo, Body, Bound, Cites, CommentId, Cursor, Depth, Did, Got,
    Marker, MarkerEdit, Posted, Relation, Reports, Revision, Took, Untold, WebLink, Whole, Within,
};

/// A blueprint, read to the depth asked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Blueprint {
    /// The blueprint.
    pub no: BlueprintNo,
    /// Its title.
    pub title: String,
    /// Without our markers: they are in `markers`.
    pub body: String,
    /// The body as the site holds it, our markers in it, whole at every
    /// `depth`. None when the site or the reader gives none. An adapter may
    /// fill it from more than one read of the site, and two reads of one item
    /// may differ in line ends. A rule that compares raw texts from two reads
    /// compares their sums with carriage returns dropped, never the bytes. A
    /// site that keeps one text for every read gives no test the difference to
    /// show.
    #[serde(default)]
    pub raw: Option<String>,
    /// It is open.
    pub open: bool,
    /// Who opened it; None where the site names nobody.
    pub author: Option<Account>,
    /// How its author stands to the project, as the site records it with
    /// the item; None where the site does not say.
    #[serde(default)]
    pub author_relation: Option<Relation>,
    /// The last account to edit the body; None when unedited. Where the site
    /// names nobody any more: ghost, with no id.
    pub editor: Option<Account>,
    /// When it was opened.
    pub created: At,
    /// When the body was last edited; None when unedited.
    pub edited: Option<At>,
    /// What it looked like when read.
    pub revision: Revision,
    /// Our markers in the body, as the adapter read them.
    pub markers: Vec<Marker>,
    /// Oldest first, newest last. depth last gives the newest n whole,
    /// with `more`; depth cut the last few, cut; depth all every one,
    /// `more` false.
    pub comments: Took<Comment>,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    Blueprint {
        no: BlueprintNo,
        created: At,
        revision: Revision,
        link: WebLink
    },
    title,
    body,
    raw,
    open,
    author,
    author_relation,
    editor,
    edited,
    markers,
    comments
);

/// A comment, or a note on a ticket, with its author and last editor.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Comment {
    /// The comment.
    pub id: CommentId,
    /// Who wrote it; None where the site names nobody.
    pub author: Option<Account>,
    /// None when unedited. Where the site names nobody any more: ghost, with
    /// no id. None with a time in `edited` where no version of the edit shows
    /// this text. An answer or a marker counts from this account.
    pub editor: Option<Account>,
    /// When it was written.
    pub created: At,
    /// When it was last edited; None when unedited.
    pub edited: Option<At>,
    /// Without our markers: they are in `markers`.
    pub body: String,
    /// Our markers in it, as the adapter read them.
    pub markers: Vec<Marker>,
    /// What it looked like when read.
    pub revision: Revision,
    /// The text as it was read, markers and all; None when the reader did
    /// not keep it. A caller that shows or sums the text shows this, so
    /// the bytes a person wrote stand.
    pub raw: Option<String>,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    Comment {
        id: CommentId,
        created: At,
        revision: Revision,
        link: WebLink
    },
    author,
    editor,
    edited,
    body,
    markers,
    raw
);

/// One edit of a body or a comment: who, when, the text after it without
/// our markers, and the markers after it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Edit {
    /// Who edited; None where the site names nobody.
    pub by: Option<Account>,
    /// When.
    pub at: At,
    /// The text after the edit, without our markers.
    pub after: String,
    /// Our markers after the edit.
    pub markers: Vec<Marker>,
}

new!(Edit { at: At }, by, after, markers);

/// A file a blueprint's text links to on the site's own store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Attachment {
    /// The attachment.
    pub id: AttachmentId,
    /// The link in the text, as it stands there: what a manifest records
    /// and how a changed attachment is told apart.
    pub link: WebLink,
    /// Its name, as the site gives it. None for a file pasted into the
    /// text that the site only ever stores as an image: the caller types it
    /// as an image, not by an extension.
    pub name: Option<String>,
    /// Its size in bytes, if the site says.
    pub size: Option<u64>,
}

new!(
    Attachment {
        id: AttachmentId,
        link: WebLink
    },
    name,
    size
);

/// A blueprint to open.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NewBlueprint {
    /// Its title.
    pub title: String,
    /// Its body.
    pub body: Body,
    /// Our markers, beside the body.
    pub markers: Vec<Marker>,
}

/// One hit of a search of blueprints.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BlueprintHit {
    /// The blueprint.
    pub no: BlueprintNo,
    /// Its title.
    pub title: String,
    /// It is open.
    pub open: bool,
}

new!(BlueprintHit { no: BlueprintNo }, title, open);

/// A blueprint's change since a cursor, whole but for its comments.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BlueprintChange {
    /// The blueprint.
    pub no: BlueprintNo,
    /// Its title.
    pub title: String,
    /// Its body, without our markers.
    pub body: String,
    /// It is open.
    pub open: bool,
    /// When it closed, if it is closed.
    pub closed: Option<At>,
    /// What it looked like when read.
    pub revision: Revision,
}

new!(
    BlueprintChange {
        no: BlueprintNo,
        revision: Revision
    },
    title,
    body,
    open,
    closed
);

/// Blueprints and comments changed since a cursor, and where to read on
/// from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BlueprintDelta {
    /// The blueprints that changed.
    pub blueprints: Vec<BlueprintChange>,
    /// The comments that changed, each with its blueprint.
    pub comments: Vec<(BlueprintNo, Comment)>,
    /// Where the next delta starts: after the last change read. It carries a
    /// change held back that the list went on past.
    pub next: Cursor,
    /// More is still to be read: the bound cut this delta, one is held back
    /// for a later read, or the lists were not read to their end. A component
    /// answers false when nothing is.
    #[serde(default)]
    pub more: bool,
}

new!(BlueprintDelta { next: Cursor }, blueprints, comments, more);

/// The blueprints port's reads. A handle is bound to one project, one
/// actor and one caller name.
pub trait Blueprints: Reports + Cites {
    /// What the reads of this handle do not tell, for the actor it was
    /// opened by, with no request: the same answer as long as the handle
    /// lives. A field named here says nothing where it stands empty: a
    /// caller tells it as not known, never as none, and takes no text for
    /// unedited by it. Empty when the reads tell all their records hold. A
    /// handle of the factory's own account, `ours` or `given`, answers
    /// empty: a site whose reads cannot tell such a handle all of it has no
    /// reads for it. Where one names anything, the host refuses its reads,
    /// `refused` of `unsupported`, so no decision stands on a field that is
    /// not told. For a component without this function, the host takes a
    /// person's handle as one that names both `text-edits` and `closes`.
    /// Added 2026-12-24.
    fn untold(&self) -> Vec<Untold> {
        Untold::unsaid()
    }
    /// One blueprint, to the depth asked. A number that names a change,
    /// where they share one number space, is `not-found`, never a
    /// blueprint: a caller that must tell the two apart asks the
    /// code host's `change` read after.
    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint>;
    /// Several blueprints, each with its own answer; a change's number is
    /// `not-found`, as in `blueprint`.
    fn several(&mut self, nos: &[BlueprintNo], depth: Depth) -> Vec<(BlueprintNo, Got<Blueprint>)>;
    /// A blueprint's comments, whole.
    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>>;
    /// Comments by id, each with its own answer.
    fn comments_by_id(&mut self, ids: &[CommentId]) -> Vec<(CommentId, Got<Comment>)>;
    /// The edits of a body, oldest first: the approval of a changed text.
    fn body_edits(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Edit>>;
    /// The edits of several bodies, one answer for each number in the
    /// order asked, each what `body-edits` gives for it: one that fails
    /// fails alone. An adapter that can ask for several in one request
    /// answers this itself; one that cannot answers them one by one
    /// (Decided 119).
    fn body_edits_of(
        &mut self,
        nos: &[BlueprintNo],
        bound: Bound,
    ) -> Vec<(BlueprintNo, Got<Whole<Edit>>)> {
        nos.iter()
            .map(|&no| (no, self.body_edits(no, bound)))
            .collect()
    }
    /// `body-edits-of`, but a failure the site names no one number for,
    /// the project's among them, fails the read, where `body-edits-of`
    /// gives it to each number. A caller that holds one item on that
    /// item's failure tells the two apart by this. One that reads each
    /// number on its own has no failure of the read here (Decided 131).
    fn body_edits_together(
        &mut self,
        nos: &[BlueprintNo],
        bound: Bound,
    ) -> Got<Vec<(BlueprintNo, Got<Whole<Edit>>)>> {
        Ok(self.body_edits_of(nos, bound))
    }
    /// The first `first` hits by relevance, with `more`, words only,
    /// escaped by the adapter, as the tickets' `search` read.
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>>;
    /// The files the blueprint's text links to on the site's own store, by
    /// the site's rule for its links.
    fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>>;
    /// The files a text links to on the site's own store, by the same
    /// rule, in the order the text links them, each once: the text of an
    /// approval record or an accepted reply, not the current body. The
    /// ids are those `attachments` gives for a blueprint of this text:
    /// the site is asked for their files, as for a blueprint, and a name
    /// or size the text does not hold is None.
    fn attachments_in(&self, text: &str) -> Got<Vec<Attachment>>;
    /// One attachment into `into`, at most `limit` bytes.
    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did;
    /// Blueprints and comments changed since the cursor, each list oldest
    /// first. `bound` counts both lists together. Past it, a page of the
    /// first changes with `more`, and a `next` that resumes after the last
    /// change of either list: never `unread` of `cut`. A page with `more` holds
    /// at most `bound` changes. It may hold fewer, or none: where the next
    /// change is held back, or where all that was read is passed over. Its
    /// `next` may then be where the read began or another. A change held back
    /// comes with a later read, also after newer ones. A change is held back
    /// for less than a minute after it was last touched, by the site's clock.
    /// A caller that asks again at once may get the same answer until then;
    /// it leaves it to its next run. A change that the site does not answer
    /// for in full waits by reads and not by time. The later ones are given
    /// meanwhile where they can be, and a page given while it waits says
    /// `more`; where nothing can be given, the read may fail instead. It may
    /// be left out, at once or after a few reads. While the sign-in is over
    /// or a limit is spent it waits as long as that lasts.
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta>;
}

/// The blueprints port's writes.
pub trait BlueprintWrites: Blueprints {
    /// Open a new blueprint.
    fn open(&mut self, new: &NewBlueprint) -> Got<Posted<BlueprintNo>>;
    /// The title and body. `conflict` of `changed` if no longer at `since`.
    /// The adapter reads and compares just before it writes. Where the site
    /// has no conditional write, a change made between the two is replaced,
    /// and the answer says the edit was made. Markers not named in `markers`
    /// are kept.
    fn edit(
        &mut self,
        no: BlueprintNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink>;
    /// Write a comment, its markers beside it.
    fn comment(
        &mut self,
        no: BlueprintNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>>;
    /// Compare then write. Where the site cannot do both in one step, a
    /// window of a moment remains; the adapter's contract test states it.
    /// Markers not named in `markers` are kept: an answer's tick keeps the
    /// question's marker.
    ///
    /// Only a comment the factory's own account wrote is edited, and only
    /// through a handle of the `ours` actor, the factory's account, at every
    /// standing. Through any other handle, the operator's, a person's or a
    /// given token's, every comment is `forbidden` and nothing is sent,
    /// the factory's own and the handle's own account's as well. Through
    /// the factory's handle, a comment another account wrote, a person's
    /// or another bot's, or whose author is missing or cannot be read, is
    /// `forbidden` and nothing is written. The author is known by its
    /// `account-id`, never by its login: an account that holds the
    /// factory's login under another id is another account. A handle that
    /// cannot tell the factory's account id edits no comment.
    fn edit_comment(
        &mut self,
        id: &CommentId,
        body: &str,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink>;
}
