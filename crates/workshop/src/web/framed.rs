//! The code that a page of an annex gets for the person who opens it. What
//! becomes of it is in [`crate::people`].

use super::*;
use crate::people::NoCode;

/// Why a page of an annex gets no code.
pub(crate) enum NoFrame {
    /// No annex's door is open.
    NoDoor,
    /// The page's origin is no open annex's.
    Origin,
    /// Its challenge is none.
    Challenge,
    /// The handle names nobody, or nobody any more.
    SignedOut,
    /// The system gave no random word.
    NoWord,
}

impl App {
    /// A code for the page at `origin`, an open annex's, for the person of the
    /// program's `handle`, bound to the page's `challenge`.
    pub(crate) fn frame_code(
        &self,
        handle: &str,
        origin: &str,
        challenge: &str,
    ) -> Result<redact::Secret, NoFrame> {
        if !self.opens_a_door() {
            return Err(NoFrame::NoDoor);
        }
        let annex = self.annex_at(origin).ok_or(NoFrame::Origin)?;
        if !auth::is_challenge(challenge) {
            return Err(NoFrame::Challenge);
        }
        let now = Moment::now();
        let code = self.people.frame_code(handle, annex, challenge, now);
        code.map_err(|why| match why {
            NoCode::SignedOut => NoFrame::SignedOut,
            NoCode::NoWord => NoFrame::NoWord,
        })
    }
}
