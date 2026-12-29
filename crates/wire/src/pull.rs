//! The settings pull's refusal, as `industry settings pull` keeps it and
//! `industry status` on the host shows it (tehas-app/tehas-industry#3458): the commit that came
//! in and was refused, the one that stays live, and every problem the
//! settings check found in it.

use serde::{Deserialize, Serialize};

use crate::Seconds;

/// The file's name in the pull's state folder.
pub const REFUSED: &str = "refused.json";

/// A merged commit of the settings that the check refused, so the checkout
/// stays at the last one that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRefused {
    /// The commit that came in, in full.
    pub commit: String,
    /// The commit the checkout stays at, in full.
    pub live: String,
    /// When the pull refused it.
    pub at: Seconds,
    /// Every problem, in the check's words.
    pub problems: Vec<String>,
}

impl PullRefused {
    /// Why the pull fails, for a person, on one line: the two commits by
    /// their short names, then each problem, its lines joined.
    pub fn why(&self) -> String {
        let problems: Vec<String> = self
            .problems
            .iter()
            .map(|p| {
                p.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        format!(
            "the settings at {} are refused, so {} stays live: {}",
            short(&self.commit),
            short(&self.live),
            problems.join("; ")
        )
    }
}

/// A commit's name as people read it: its first 12 characters.
fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_names_both_commits_and_every_problem() {
        let r = PullRefused {
            commit: "0123456789abcdef0123".to_owned(),
            live: "fedcba".to_owned(),
            at: 1,
            problems: vec!["one\n  |\n  more".to_owned(), "two".to_owned()],
        };
        assert_eq!(
            r.why(),
            "the settings at 0123456789ab are refused, so fedcba stays live: one | more; two"
        );
    }
}
