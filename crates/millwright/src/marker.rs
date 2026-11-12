//! The markers in comments: the bot's park marker (tehas `host/docs/operating.md`,
//! "The millwright's grant") and millwright's own.
//! A marker proves nothing by itself: the caller checks who wrote the comment.

use serde::{Deserialize, Serialize};

/// What a park comment says of how the cycle stopped. The free text of the
/// park is in `sig` only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Park {
    pub step: String,
    pub kind: String,
    pub provider: bool,
    pub sig: String,
}

/// The park marker for `issue` in `body`, as a line of its own:
/// `<!-- tehas:park issue=<n> step=<step> kind=<kind> provider=<0|1> sig=<sha256> -->`.
pub fn park(body: &str, issue: u64) -> Option<Park> {
    body.lines()
        .find_map(|line| park_line(line.trim_end(), issue))
}

fn park_line(line: &str, issue: u64) -> Option<Park> {
    let inner = line
        .strip_prefix("<!-- tehas:park ")?
        .strip_suffix(" -->")?;
    let mut fields = inner.split(' ');
    let mut take = |key: &str| fields.next()?.strip_prefix(key).map(str::to_owned);
    let n = take("issue=")?;
    let step = take("step=")?;
    let kind = take("kind=")?;
    let provider = take("provider=")?;
    let sig = take("sig=")?;
    if fields.next().is_some() || n != issue.to_string() {
        return None;
    }
    let word = |s: &str| {
        s.len() <= 40
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let hex = sig.len() == 64
        && sig
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !word(&step) || !word(&kind) || !hex {
        return None;
    }
    let provider = match provider.as_str() {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    Some(Park {
        step,
        kind,
        provider,
        sig,
    })
}

/// What millwright decided. tehas reads `retry` and `change`; `person` and
/// `ask` are industry's, and tehas leaves them alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Retry,
    Change,
    Person,
    Ask,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Action::Retry => "retry",
            Action::Change => "change",
            Action::Person => "person",
            Action::Ask => "ask",
        }
    }

    pub fn from_word(s: &str) -> Option<Action> {
        match s {
            "retry" => Some(Action::Retry),
            "change" => Some(Action::Change),
            "person" => Some(Action::Person),
            "ask" => Some(Action::Ask),
            _ => None,
        }
    }
}

/// The first line of every comment millwright writes.
pub fn line(issue: u64, action: Action) -> String {
    format!(
        "<!-- tehas:millwright issue={issue} action={} -->",
        action.word()
    )
}

/// The action of millwright's comment on `issue`: its first line is the marker.
pub fn decision(body: &str, issue: u64) -> Option<Action> {
    let first = body.lines().next()?.trim_end();
    let inner = first
        .strip_prefix(&format!("<!-- tehas:millwright issue={issue} action="))?
        .strip_suffix(" -->")?;
    Action::from_word(inner)
}

/// Whether `body` carries a millwright marker on a line of its own. Under
/// one login the author no longer says whose comment it is; this does.
pub fn is_millwrights(body: &str) -> bool {
    body.lines()
        .any(|l| l.trim_end().starts_with("<!-- tehas:millwright "))
}
