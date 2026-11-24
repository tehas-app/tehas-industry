//! The blueprints port's writes on GitHub, `BlueprintWrites` (I4, slice
//! 8): a comment on the issue with its markers, and the issue closed. They
//! hold to the rules of the tickets port's writes (`ticket_writes`): who
//! may write, the issue read first, one request sent once.
//!
//! `open`, `edit` and `edit_comment` are not built yet: each answers
//! `Refused(Unsupported)` after the actor's check, with no request.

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

    fn edit(
        &mut self,
        _no: BlueprintNo,
        _title: Option<&str>,
        _body: Option<&str>,
        markers: &MarkerEdit,
        _since: &Revision,
    ) -> Got<WebLink> {
        self.not_built(Grant::Text, *markers == MarkerEdit::default())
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

    fn edit_comment(
        &mut self,
        _id: &CommentId,
        _body: &str,
        markers: &MarkerEdit,
        _since: &Revision,
    ) -> Got<WebLink> {
        self.not_built(Grant::Text, *markers == MarkerEdit::default())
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
