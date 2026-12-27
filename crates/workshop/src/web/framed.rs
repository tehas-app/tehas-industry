//! The frames at an annex's door: the trade of a code, and whose a session is.
//! A frame is of a person who signed in through the Interface's program
//! ([`crate::people`]) or on the web ([`Auth`]). Each word is random and known
//! to one of the two alone, so the door asks one after the other.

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
        let (seat, _) = self.seat_of(origin).ok_or(NoFrame::Origin)?;
        if !auth::is_challenge(challenge) {
            return Err(NoFrame::Challenge);
        }
        let now = Moment::now();
        let code = self.people.frame_code(handle, seat.name(), challenge, now);
        code.map_err(|why| match why {
            NoCode::SignedOut => NoFrame::SignedOut,
            NoCode::NoWord => NoFrame::NoWord,
        })
    }

    /// `seat`'s session for `code` and the verifier its page kept.
    pub(super) fn frame_trade(
        &self,
        auth: &Auth,
        seat: Seat<'_>,
        code: &str,
        verifier: &str,
    ) -> Option<String> {
        let of_program = self
            .people
            .frame_take(seat.name(), code, verifier, Moment::now());
        of_program
            .map(|id| id.expose().to_owned())
            .or_else(|| auth.frame_take(seat, code, verifier, now()))
    }

    /// The person of `seat`'s session `id`, while it lives. It is a call of the
    /// session.
    pub(super) fn frame_person(
        &self,
        auth: &Auth,
        seat: Seat<'_>,
        id: &str,
    ) -> Option<auth::Person> {
        let of_program = self.people.frame_person(seat.name(), id, Moment::now());
        of_program.or_else(|| auth.frame_person(seat, id, now()))
    }

    /// Whether `seat`'s session `id` lives, as an open stream asks.
    pub(super) fn frame_alive(&self, auth: &Auth, seat: Seat<'_>, id: &str) -> bool {
        self.people.frame_alive(seat.name(), id, Moment::now()) || auth.frame_alive(seat, id, now())
    }

    /// Ends `seat`'s session `id`.
    pub(super) fn frame_end(&self, auth: &Auth, seat: Seat<'_>, id: &str) {
        if !self.people.frame_end(seat.name(), id) {
            auth.frame_end(seat, id, now());
        }
    }
}
