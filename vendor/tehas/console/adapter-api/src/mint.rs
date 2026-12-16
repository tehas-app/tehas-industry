//! The cycle mint as a port (tehas-factory #4421 G2a).
//!
//! Core asks its host to mint the cycle's token; the host answers over
//! the socket with the token and its expiry. The seam is one way: only
//! the core-side client calls it, from the two sockets a cycle works on
//! (10.5). On the direct path the host has no upstream and answers the
//! port with its named refusal, as its wire does.
//!
//! The token crosses as the same two items a minted handle already
//! carries: the secret as text and the expiry as seconds. The host
//! builds the item here and core reads it back here, so the words of a
//! token have one owner: no log line, record or error of the host's own
//! holds them, and [`Secret`] shows `Secret(..)`. The item is built
//! from the exposed secret at this one edge. A frame `Item` derives
//! `Debug`, so an end printed whole prints the token with it: only a
//! law's own message does that, and nothing the host writes does.

use crate::frame::Item;
use crate::words::Fault;
use crate::words::Stamp;
use tehas_ports::{At, Outcome, Passing, Secret, Sent, Token};

/// What the host does when core asks for the cycle's token. The host
/// makes the request of its upstream and reads the answer; the token it
/// hands back passed every check the contract gives it, or the call
/// failed with the fault the answer left.
pub trait Minter: Send + Sync {
    /// The cycle's token, bound as asked: all of the cycle's permissions
    /// with `read_only` false, the reading set with it true. The frame
    /// makes this choice between the cycle's two tables. The host's
    /// peer check takes any process of the instance's login user, as
    /// on the direct path where that same user reads the App key: the
    /// instance group is admitted by the socket directory, not by
    /// that check. Any process of that user can choose the writable
    /// table through the frame, and nothing wider: the frame's choice
    /// is what such a peer controls. No frame can reach
    /// wider than the writable table, and the frame's own permission
    /// entries bind nothing. `stamp` is what the frame carried: the request id
    /// and the resolved addresses, which the request of the upstream
    /// must name. `until` is the call's deadline in seconds when it
    /// carried one; None when it did not, and the host bounds the
    /// request with its own limit either way, never past it.
    fn cycle(&self, read_only: bool, stamp: &Stamp, until: Option<i64>) -> Result<Token, Fault>;
}

/// The token as the answer's items: the secret and the expiry, the two
/// a minted handle carries.
pub(crate) fn item(token: &Token) -> Item {
    Item::Map(vec![
        (
            "token".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
    ])
}

/// The token as core reads it back, or nothing when the answer names no
/// usable token. An empty secret is no token: the value fails here
/// rather than reach the git askpass.
pub(crate) fn of(item: &Item) -> Option<Token> {
    let secret = item.get("token")?.text()?;
    if secret.is_empty() {
        return None;
    }
    let until = item.get("until")?.int()?;
    Some(Token::new(Secret::new(secret), At::new(until)))
}

/// A fault as the caller of this port sees it: the mint's outcome is an
/// end, and an end names why the request reached nowhere, whether
/// anything was sent, and whether to look again. The cause a named
/// upstream fault carries rode to the caller with the desk, as with any
/// request through the gate. This one function is the owner of the
/// mint's ends, the direct path's named refusal among them: the host's
/// minter and the served port both map their fault here, so the two
/// cannot answer the same frame with two different ends.
pub(crate) fn outcome(fault: Fault) -> Outcome {
    match fault {
        Fault::Timeout(s) => Outcome::Unavailable {
            why: Passing::Timeout,
            sent: s,
        },
        Fault::Unavailable(s) => Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: s,
        },
        Fault::TooLarge => Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
        Fault::Upstream(s, _) => Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: s,
        },
    }
}
