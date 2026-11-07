//! The approval ticket: proof that a person said yes to exactly the plan
//! bytes on the host.
//!
//! It has two parts. `tag` is an HMAC-SHA256 over the canonical plan bytes
//! and nothing else. `expires` rides beside it, outside what is signed. So
//! the expiry in a ticket is never trusted: the verifier is handed the
//! deadline the laptop computed when it showed the plan, and a ticket whose
//! own `expires` differs from it is refused. `front::token` signs its
//! expiry and parses it back out of the token; a copy of that shape over
//! unsigned plan bytes would let anyone who can reach the ticket extend it.

use ring::hmac;

use crate::Seconds;
use crate::hex::{hex, unhex};
use crate::keys::Key;

/// How long a person's yes holds: a rollout of several factories over ssh,
/// not a browser session. Not `front::token::LIFE`.
pub const TICKET_LIFE: Seconds = 6 * 3600;

/// A signed approval. Its `Debug` leaves the tag out.
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket {
    /// When it stops holding, by the laptop's clock. Not signed.
    pub expires: Seconds,
    /// HMAC-SHA256 over the plan bytes alone.
    pub tag: Vec<u8>,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ticket {{ expires: {}, tag: .. }}", self.expires)
    }
}

impl Ticket {
    /// `<expires>-<hex tag>`, for carrying it as one value.
    pub fn render(&self) -> String {
        format!("{}-{}", self.expires, hex(&self.tag))
    }

    /// A rendered ticket's two parts. Reading the parts says nothing about
    /// whether the ticket holds: that is `verify`, given its own deadline.
    pub fn parse(s: &str) -> Option<Ticket> {
        let (expires, tag) = s.split_once('-')?;
        Some(Ticket {
            expires: expires.parse().ok()?,
            tag: unhex(tag)?,
        })
    }
}

/// Why a ticket does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The tag is not the key's tag over these plan bytes.
    Tag,
    /// The ticket's own expiry is not the deadline the laptop computed.
    Expiry,
    /// The deadline has passed.
    Expired,
    /// The deadline is further off than a ticket's life: the clock that
    /// gave `now` is behind the one that signed, and it buys no more time.
    ClockBehind,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Tag => "the ticket does not match the plan on the host",
            Refused::Expiry => "the ticket's expiry was changed",
            Refused::Expired => "the ticket has expired; show the plan again",
            Refused::ClockBehind => "the clock is behind the one that signed the ticket",
        })
    }
}

/// The tag over `plan`.
pub fn tag(key: &Key, plan: &[u8]) -> Vec<u8> {
    hmac::sign(key.hmac(), plan).as_ref().to_vec()
}

/// The ticket for `plan`, shown to a person at `shown`.
pub fn sign(key: &Key, plan: &[u8], shown: Seconds) -> Ticket {
    Ticket {
        expires: shown + TICKET_LIFE,
        tag: tag(key, plan),
    }
}

/// Whether `ticket` holds for `plan` at `now`, with `expires` the deadline
/// the laptop computed when it showed the plan. The ticket's own `expires`
/// is only compared with it, never used in its place.
pub fn verify(
    key: &Key,
    plan: &[u8],
    ticket: &Ticket,
    expires: Seconds,
    now: Seconds,
) -> Result<(), Refused> {
    if ticket.expires != expires {
        return Err(Refused::Expiry);
    }
    if now >= expires {
        return Err(Refused::Expired);
    }
    if expires - now > TICKET_LIFE {
        return Err(Refused::ClockBehind);
    }
    hmac::verify(key.hmac(), plan, &ticket.tag).map_err(|_| Refused::Tag)
}
