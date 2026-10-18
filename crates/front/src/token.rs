//! Signed path tokens for the Protolab files of a private project.
//!
//! A ticket's files are served sandboxed, with an opaque origin, so the
//! browser sends no cookie with their requests. After the login check on
//! the ticket's page the proxy moves the visitor under `/t/<token>/`, and
//! relative links inside the prototype keep the token without knowing it.
//! A token is good for one project's one ticket, for a few hours.

use ring::hmac;

use crate::util::{hex, unhex};

/// How long a token is good for.
pub const LIFE: i64 = 4 * 3600;

fn message(project: &str, ticket: u32, expires: i64) -> String {
    format!("lab\n{project}\n{ticket}\n{expires}")
}

/// The token for `project`'s ticket `ticket`, good until `expires`.
pub fn sign(key: &hmac::Key, project: &str, ticket: u32, expires: i64) -> String {
    let tag = hmac::sign(key, message(project, ticket, expires).as_bytes());
    format!("{expires}-{}", hex(tag.as_ref()))
}

/// Whether `token` is good for `project`'s ticket `ticket` at `now`.
pub fn verify(key: &hmac::Key, token: &str, project: &str, ticket: u32, now: i64) -> bool {
    let Some((expires, tag)) = token.split_once('-') else {
        return false;
    };
    let Ok(expires) = expires.parse::<i64>() else {
        return false;
    };
    let Some(tag) = unhex(tag) else {
        return false;
    };
    now < expires && hmac::verify(key, message(project, ticket, expires).as_bytes(), &tag).is_ok()
}

/// `/t/<token>/<rest>` into the token and `/<rest>`. A path that is only
/// `/t/<token>` gives an empty rest: it wants its slash.
pub fn split(path: &str) -> Option<(&str, &str)> {
    let after = path.strip_prefix("/t/")?;
    match after.find('/') {
        Some(i) => Some((&after[..i], &after[i..])),
        None => Some((after, "")),
    }
}
