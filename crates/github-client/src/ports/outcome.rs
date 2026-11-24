//! GitHub's answers as tehas's outcomes. A status, a header and GitHub's
//! words stop here: a caller sees `Outcome` alone.
//!
//! The body is read for what a status does not say: a rate limit inside a
//! 403, a GraphQL error inside a 200. `gh` drops a GraphQL error's type
//! when it exits 1 (tehas's adapter lane), and this adapter does not go
//! through `gh`, but the rule is the same: the type is read from the body,
//! never guessed from the status or a message.

use serde::Deserialize;
use tehas_ports::{At, Lost, Outcome, Passing, Refusal, Sent, Unread};

use super::pools::Asked;
use super::wire::Fault;
use crate::Answer;
use crate::limit::{self, Said};

/// GitHub's answer to one request, as a done call or the outcome that
/// stopped it. A 304 is done: the caller serves what it kept. A spent
/// budget names the pool `asked` drew on, and when it has budget again.
pub(crate) fn of(answer: &Answer, asked: Asked, now: i64) -> Result<(), Outcome> {
    if let Said::Refused(until) = limit::said(answer, asked.budget(), now) {
        let secondary = limit::mentions(&answer.body, "secondary rate limit");
        return Err(Outcome::Spent {
            pool: asked.spent(secondary),
            until: At::new(until),
        });
    }
    match answer.status {
        200..=299 if matches!(asked, Asked::Query | Asked::Mutation) => graphql(&answer.body),
        200..=299 | 304 => Ok(()),
        400 => Err(Outcome::Refused(Refusal::Invalid)),
        401 => Err(Outcome::SignedOut),
        403 => Err(Outcome::Forbidden),
        404 | 410 => Err(Outcome::NotFound),
        409 => Err(Outcome::Conflict(Lost::Changed)),
        422 => Err(Outcome::Refused(refusal(&answer.body))),
        // A 429 that named no reset: held for the shortest wait.
        429 => Err(Outcome::Spent {
            pool: asked.spent(false),
            until: At::new(now + 60),
        }),
        500..=599 => Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        }),
        // No redirect is followed, and any other status is no answer this
        // adapter knows: fail closed.
        _ => Err(Outcome::Unread(Unread::Malformed)),
    }
}

/// A request that got no whole answer. Only a request that never went out
/// says `Sent::No`; a write that may have landed is settled by a read,
/// never sent again.
pub(crate) fn of_fault(fault: Fault) -> Outcome {
    match fault {
        Fault::Past => Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        },
        Fault::NotSent => Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        },
        // A fault of this side, not of GitHub: never an outage to wait out.
        Fault::BadToken => Outcome::SignedOut,
        Fault::Unbuilt => Outcome::Refused(Refusal::Invalid),
        Fault::Lost => Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::Maybe,
        },
        Fault::Late => Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
        Fault::BrokeOff => Outcome::Unread(Unread::Malformed),
        // A download past the size its caller allows: nothing of it is
        // given.
        Fault::TooLarge => Outcome::Unread(Unread::TooLarge),
        Fault::Unrecorded => Outcome::Unread(Unread::Inconsistent),
    }
}

#[derive(Deserialize)]
struct Graphql {
    #[serde(default)]
    data: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// A GraphQL answer of status 200: done when it has data and no error. An
/// error fails the whole answer, the first one naming the outcome, so a
/// partial answer is never read as whole.
fn graphql(body: &[u8]) -> Result<(), Outcome> {
    let Ok(answer) = serde_json::from_slice::<Graphql>(body) else {
        return Err(Outcome::Unread(Unread::Malformed));
    };
    let Some(first) = answer.errors.first() else {
        return match answer.data {
            Some(_) => Ok(()),
            None => Err(Outcome::Unread(Unread::Malformed)),
        };
    };
    let message = first.message.as_deref().unwrap_or("");
    Err(match first.kind.as_deref() {
        Some("NOT_FOUND") => Outcome::NotFound,
        Some("FORBIDDEN") => Outcome::Forbidden,
        Some("UNPROCESSABLE") => Outcome::Refused(Refusal::Invalid),
        Some("INTERNAL") | Some("SERVICE_UNAVAILABLE") => Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
        // GitHub words a validation refusal after its own words, with no
        // type, as it refuses a link that would make a cycle.
        _ if message.contains("Validation failed:") => Outcome::Refused(Refusal::Invalid),
        _ => Outcome::Unread(Unread::Malformed),
    })
}

#[derive(Deserialize)]
struct Rest422 {
    #[serde(default)]
    errors: Vec<RestError>,
}

#[derive(Deserialize)]
struct RestError {
    #[serde(default)]
    code: Option<String>,
}

/// Why a REST 422 refuses: `Exists` when GitHub names what is there
/// already, else `Invalid`.
fn refusal(body: &[u8]) -> Refusal {
    let exists = serde_json::from_slice::<Rest422>(body).is_ok_and(|a| {
        a.errors
            .iter()
            .any(|e| e.code.as_deref() == Some("already_exists"))
    });
    if exists {
        Refusal::Exists
    } else {
        Refusal::Invalid
    }
}
