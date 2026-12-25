//! The shapes the manifest's fields are held to, which tehas-core's settings
//! and signed list hold theirs to as well.

use serde::{Deserialize, Serialize};

/// A word of one or more ASCII digits.
pub fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Lower-case hex of `min` to `max` digits.
pub fn is_hex(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A full commit id as git writes it: 40 lower-case hex digits.
pub fn commit_id(s: &str) -> bool {
    is_hex(s, 40, 40)
}

/// A count of the store's own grammar (verbs::count): at most nine digits, and
/// the only one beginning with 0 is 0 itself.
pub fn is_count(s: &str) -> bool {
    all_digits(s) && s.len() <= 9 && (s == "0" || !s.starts_with('0'))
}

pub fn all(s: &str, ok: impl Fn(char) -> bool) -> bool {
    !s.is_empty() && s.chars().all(ok)
}
/// A letter or digit of ASCII, or one of `more`.
pub fn class(more: &'static str) -> impl Fn(char) -> bool + Copy {
    move |c| c.is_ascii_alphanumeric() || more.contains(c)
}

/// A repository as `owner/name`: one `/`, each half ASCII letters, digits and
/// `_.-`. The one rule of the workspace for that shape; a caller with a
/// length bound of its own adds it.
pub fn is_repo(s: &str) -> bool {
    matches!(s.split_once('/'), Some((o, n)) if all(o, class("_.-")) && all(n, class("_.-")))
}

/// The longest settle time an adapter may say, in seconds, and the one a
/// reader takes for an adapter that says none: too long keeps a row open a
/// while, too short makes a write twice.
pub const SETTLE_SECONDS_MOST: u64 = 600;

/// One shape of the adapter's tokens: what a token begins with, what it
/// goes on with, and how long it is at the least. The gateway reads a
/// token's shape to tell the adapter's own from the host's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenShape {
    /// The token's first characters, three to sixteen of them.
    pub prefix: String,
    /// What follows the prefix.
    pub rest: TokenRest,
    /// The token's least length, the prefix among them.
    pub least: u8,
    /// True where the shape is a user token of an App that expires: the
    /// one kind a person may bring to a development session. The list of
    /// shapes tells tokens apart; this mark says what a person may bring.
    /// A plain bool: absent and false are one thing, no; a null is
    /// refused, as the schema says.
    #[serde(default, skip_serializing_if = "is_false")]
    pub person: bool,
}

/// A plain no is left out on the way back out: what read as absent
/// stays absent, and only a true is written.
fn is_false(v: &bool) -> bool {
    !*v
}

/// What follows a token's prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenRest {
    /// Letters and digits.
    Alnum,
    /// Letters, digits, hyphen and underscore.
    Word,
    /// Base64url: letters, digits, hyphen and underscore, in the
    /// alphabet a link may carry.
    Base64Url,
}

impl TokenRest {
    /// Whether `b` may stand after the prefix.
    pub fn holds(self, b: u8) -> bool {
        match self {
            TokenRest::Alnum => b.is_ascii_alphanumeric(),
            TokenRest::Word | TokenRest::Base64Url => {
                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
            }
        }
    }
}

/// The address of a manual page: https, its host onward plain of any
/// query, fragment or user info, to 256 characters.
pub fn is_docs(s: &str) -> bool {
    s.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty() && !rest.contains(['?', '#', '@']) && s.chars().count() <= 256
    })
}

/// The one address git may reach: an https host of lowercase letters,
/// digits, dots and hyphens, each end a letter or a digit, ending on a
/// `/` a shell reads as the end of the line. Nothing else a shell knows
/// may stand in it.
pub fn is_git_root(s: &str) -> bool {
    git_host(s).is_some_and(|body| {
        !body.is_empty()
            && s.chars().count() <= 128
            && body
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
            && body
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphanumeric())
            && body
                .as_bytes()
                .last()
                .is_some_and(|b| b.is_ascii_alphanumeric())
    })
}

/// The host of a git root, the `https://` and the trailing `/` apart.
pub fn git_host(s: &str) -> Option<&str> {
    s.strip_prefix("https://")?.strip_suffix('/')
}

/// A container's host: lowercase labels of letters, digits and hyphens,
/// each end a letter or a digit, and a last label that begins as a
/// letter and is at least two.
pub fn is_container_host(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    labels.len() >= 2
        && labels.iter().enumerate().all(|(n, label)| {
            let last = n + 1 == labels.len();
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && (!last || (label.len() >= 2 && label.as_bytes()[0].is_ascii_lowercase()))
        })
}

/// A kit's name: a lowercase word to 32 characters.
pub fn is_kit_name(s: &str) -> bool {
    (1..=32).contains(&s.chars().count())
        && s.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A token's prefix: 3 to 16 of letters, digits, hyphen and underscore.
pub fn is_token_prefix(s: &str) -> bool {
    (3..=16).contains(&s.chars().count())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
