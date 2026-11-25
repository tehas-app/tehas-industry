//! The blueprints port's writes on GitHub, `BlueprintWrites` (I4, slice
//! 8): a comment on the issue with its markers, and the issue closed. They
//! hold to the rules of the tickets port's writes (`ticket_writes`): who
//! may write, the issue read first, one request sent once.
//!
//! `edit` and `edit_comment`, the conditional edits, are `edit_writes`'s
//! (slice 8b). `open` is not built yet: it answers `Refused(Unsupported)`
//! after the actor's check, with no request.

use tehas_ports::{
    BlueprintNo, BlueprintWrites, CommentId, Did, Got, Marker, MarkerEdit, NewBlueprint, Posted,
    Revision, WebLink,
};

use super::issue_reads::Items;
use super::ticket_writes::Grant;

impl BlueprintWrites for Items {
    fn open(&mut self, new: &NewBlueprint) -> Got<Posted<BlueprintNo>> {
        self.not_built(Grant::Text, new.markers.is_empty())
    }

    /// The issue's title and body, if still at `since`: `edit_issue`.
    fn edit(
        &mut self,
        no: BlueprintNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.writing(Grant::Text, *markers == MarkerEdit::default(), |me| {
            me.edit_issue(no.get(), Some(no), title, body, markers, since)
        })
    }

    /// The issue read, then one `POST` of the comment, its text and
    /// markers as `marker_write` writes them on this blueprint.
    fn comment(
        &mut self,
        no: BlueprintNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        self.writing(Grant::Text, markers.is_empty(), |me| {
            me.comment_on(no.get(), Some(no), body, markers)
        })
    }

    /// The comment's body, if still at `since`: `comment_edited`, which
    /// edits only the factory's own comment, through its own handle. No
    /// cycle edits a comment, as tehas-ports' fake allows none.
    fn edit_comment(
        &mut self,
        id: &CommentId,
        body: &str,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.writing(Grant::Factory, true, |me| {
            me.comment_edited(id, body, markers, since)
        })
    }

    /// The issue read, then one `PATCH`: closed as completed when its work
    /// is done, else as not planned. Closed already is done, with nothing
    /// sent.
    fn close(&mut self, no: BlueprintNo, done: bool) -> Did {
        self.writing(Grant::Factory, true, |me| {
            let word = if done { "completed" } else { "not_planned" };
            me.close_issue(no.get(), word, false)
        })
    }
}
