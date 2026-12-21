//! What an ask is about, as GitHub has it now: its issue and, where the ask
//! names one, its pull request (#1287). The deck must never offer a row
//! whose work is done, so `ask open` and `ask stale` read both before they
//! print, and `ask add` reads them before it records.
//!
//! The reads go through [`Subjects`]: [`SiteSubjects`] reads them through
//! tehas's ports (I4 slice 15), and a test may give its own. What a read
//! means for a row is decided here by pure functions, with no network,
//! clock or files: [`standing`] for an open ask, [`admit`] for a new one,
//! and [`unasked`] for an issue whose last ask is settled while the issue
//! still waits (#1262).

mod site;

use tehas_ports::{At, Mark, State};

pub use site::SiteSubjects;

/// How an issue or a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    Open,
    Closed,
    /// A pull request that merged.
    Merged,
}

impl Is {
    fn word(self) -> &'static str {
        match self {
            Is::Open => "open",
            Is::Closed => "closed",
            Is::Merged => "merged",
        }
    }
}

/// One issue or pull request, as GitHub answered for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    /// A pull request, not an issue.
    pub pull: bool,
    pub is: Is,
    /// When it last changed, as the site stamps it.
    pub updated: At,
    /// The marks it carries, each with its name as the site spells it.
    pub marks: Vec<(Mark, String)>,
}

/// Each number asked, and what GitHub answered for it or why it could not
/// be read. A number left out of the answer counts as not read.
pub type Read = Vec<(u64, Result<Subject, String>)>;

/// Reads issues and pull requests of one repository by number.
pub trait Subjects {
    /// Every number in `numbers`, each answered or with why not. A read that
    /// failed whole gives every number that failure.
    fn subjects(&self, repo: &str, numbers: &[u64]) -> Read;
}

/// What became of an open ask's work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Its issue is open and its pull request has not merged: the owner's
    /// answer still decides something.
    Live,
    /// Its work is done: the reason, as read.
    Retired(String),
    /// Something it names could not be read: why. It is not shown as live.
    Unread(String),
}

/// What a read says of one subject.
enum Says {
    Open,
    Done(String),
    Unknown(String),
}

/// What `n` read as an ask's issue. A pull request in the issue's place is
/// done once it merged or closed, as an issue is once closed.
fn as_issue(n: u64, got: &Result<Subject, String>) -> Says {
    let s = match got {
        Ok(s) => s,
        Err(why) => return Says::Unknown(format!("#{n} was not read: {why}")),
    };
    match (s.pull, s.is) {
        (_, Is::Open) => Says::Open,
        (false, Is::Closed) => Says::Done(format!("issue #{n} is closed")),
        (true, Is::Closed | Is::Merged) => {
            Says::Done(format!("pull request #{n} is {}", s.is.word()))
        }
        (false, Is::Merged) => Says::Unknown(format!(
            "#{n} reads as an issue that merged, a state not known"
        )),
    }
}

/// What `n` read as an ask's pull request. Only a merge retires an ask on
/// it: a pull request closed unmerged may be the very thing asked about.
fn as_pull(n: u64, got: &Result<Subject, String>) -> Says {
    let s = match got {
        Ok(s) => s,
        Err(why) => return Says::Unknown(format!("pull request #{n} was not read: {why}")),
    };
    if !s.pull {
        return Says::Unknown(format!("#{n} is an issue, not a pull request"));
    }
    match s.is {
        Is::Open | Is::Closed => Says::Open,
        Is::Merged => Says::Done(format!("pull request #{n} is merged")),
    }
}

/// The answer for `n` in `read`, or why there is none.
pub fn find(read: &Read, n: u64) -> Result<Subject, String> {
    read.iter()
        .find(|(m, _)| *m == n)
        .map(|(_, got)| got.clone())
        .unwrap_or_else(|| Err("the adapter did not answer for it".into()))
}

/// Whether an open ask on `issue` (0: the factory itself, which nothing
/// retires) naming pull request `pr` is still live. A retirement read on
/// either side wins over a read that failed on the other: one known end is
/// enough. A failed read is never live.
pub fn standing(issue: u64, pr: Option<u64>, read: &Read) -> Standing {
    let mut said = Vec::new();
    if issue > 0 {
        said.push(as_issue(issue, &find(read, issue)));
    }
    if let Some(p) = pr {
        said.push(as_pull(p, &find(read, p)));
    }
    let mut unread = Vec::new();
    for s in said {
        match s {
            Says::Done(why) => return Standing::Retired(why),
            Says::Unknown(why) => unread.push(why),
            Says::Open => {}
        }
    }
    if unread.is_empty() {
        Standing::Live
    } else {
        Standing::Unread(unread.join("; "))
    }
}

/// Whether a new ask may be recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admit {
    Yes,
    /// Recorded, with this said: the pull request it names has merged.
    Warn(String),
    /// Not recorded: why.
    No(String),
}

/// Whether `ask add` records an ask on `issue` naming `pr`. An issue that is
/// done, or anything not read, is refused: an ask that joins the deck on a
/// guess is the row #1287 is about. A merged pull request is only a
/// warning, since an ask about what to do after a merge is a fair ask.
pub fn admit(issue: u64, pr: Option<u64>, read: &Read) -> Admit {
    if issue > 0 {
        match as_issue(issue, &find(read, issue)) {
            Says::Done(why) => {
                return Admit::No(format!("{why}; an ask on it waits on work that is done"));
            }
            Says::Unknown(why) => return Admit::No(why),
            Says::Open => {}
        }
    }
    let Some(p) = pr else {
        return Admit::Yes;
    };
    match as_pull(p, &find(read, p)) {
        Says::Done(why) => Admit::Warn(format!(
            "{why}; the ask is recorded, so say in it what is left to decide"
        )),
        Says::Unknown(why) => Admit::No(why),
        Says::Open => Admit::Yes,
    }
}

/// The marks that say an issue waits on a person.
pub const WAITING: [Mark; 2] = [
    Mark::State(State::NeedsPerson),
    Mark::State(State::Question),
];

/// The last ask on an issue, answered, with no open ask after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub id: i64,
    pub issue: u64,
    /// The memory's stamp, `2026-11-01T09:45:06Z`.
    pub answered_at: String,
    pub answer: String,
}

/// Why an issue whose last ask is settled still needs the pass (#1262), or
/// `None` when it does not. The caller gives only asks answered longer ago
/// than the stale hours, so a pass that is acting on an answer now is not
/// named. Two shapes:
///
/// - the issue is open and still carries a mark that says it waits on a
///   person: the owner is waited on, and no row asks them;
/// - the issue is open and nothing on it changed since the answer: the
///   answer decided to leave it, or was never acted on, and the report must
///   say which.
///
/// A read that failed is named too: it is not a settled issue.
pub fn unasked(last: &Settled, got: &Result<Subject, String>) -> Option<String> {
    let n = last.issue;
    let what = format!(
        "ask {} was answered {} ({})",
        last.id,
        last.answered_at.get(..16).unwrap_or(&last.answered_at),
        quote(&last.answer)
    );
    let s = match got {
        Ok(s) => s,
        Err(why) => return Some(format!("#{n}: not read, so not known to be settled: {why}")),
    };
    if s.is != Is::Open {
        return None;
    }
    if let Some((_, name)) = s.marks.iter().find(|(m, _)| WAITING.contains(m)) {
        return Some(format!(
            "#{n} carries {name} and no open ask: {what}. Ask again, or report it held by that answer"
        ));
    }
    let answered = chrono::DateTime::parse_from_rfc3339(&last.answered_at)
        .map(|d| d.timestamp())
        .ok();
    match answered {
        // A change in the same second is the answer's own.
        Some(at) if s.updated.secs() > at => None,
        Some(_) => Some(format!(
            "#{n} is untouched since {what}. Report it held by that answer, or ask again"
        )),
        None => Some(format!(
            "#{n}: the answer's time {:?} does not read, so it is not known to be settled",
            last.answered_at
        )),
    }
}

/// An answer as a note quotes it: one short line.
fn quote(answer: &str) -> String {
    format!("\"{}\"", super::cut(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-02T00:00:00Z.
    const NOV_2: i64 = 1_793_577_600;

    fn issue(is: Is) -> Result<Subject, String> {
        Ok(Subject {
            pull: false,
            is,
            updated: At::new(NOV_2),
            marks: vec![],
        })
    }

    fn pull(is: Is) -> Result<Subject, String> {
        Ok(Subject {
            pull: true,
            ..issue(is).unwrap()
        })
    }

    #[test]
    fn an_ask_is_live_only_while_its_issue_is_open_and_its_pull_unmerged() {
        let read: Read = vec![
            (1, issue(Is::Open)),
            (2, issue(Is::Closed)),
            (3, pull(Is::Open)),
            (4, pull(Is::Merged)),
            (5, pull(Is::Closed)),
        ];
        assert_eq!(standing(1, None, &read), Standing::Live);
        assert_eq!(standing(1, Some(3), &read), Standing::Live);
        assert_eq!(
            standing(1, Some(5), &read),
            Standing::Live,
            "closed unmerged may be what is asked about"
        );
        assert_eq!(
            standing(2, None, &read),
            Standing::Retired("issue #2 is closed".into())
        );
        assert_eq!(
            standing(1, Some(4), &read),
            Standing::Retired("pull request #4 is merged".into())
        );
        assert_eq!(
            standing(4, None, &read),
            Standing::Retired("pull request #4 is merged".into()),
            "a pull request in the issue's place"
        );
        assert_eq!(
            standing(5, None, &read),
            Standing::Retired("pull request #5 is closed".into())
        );
        assert_eq!(
            standing(0, None, &read),
            Standing::Live,
            "the factory itself"
        );
        assert_eq!(
            standing(0, Some(4), &read),
            Standing::Retired("pull request #4 is merged".into())
        );
    }

    #[test]
    fn a_read_that_failed_is_never_live() {
        let read: Read = vec![
            (1, issue(Is::Open)),
            (2, issue(Is::Closed)),
            (6, Err("GitHub could not be reached".into())),
            (
                7,
                Ok(Subject {
                    pull: false,
                    ..issue(Is::Merged).unwrap()
                }),
            ),
            (8, issue(Is::Open)),
        ];
        assert_eq!(
            standing(6, None, &read),
            Standing::Unread("#6 was not read: GitHub could not be reached".into())
        );
        assert_eq!(
            standing(9, None, &read),
            Standing::Unread("#9 was not read: the adapter did not answer for it".into())
        );
        assert_eq!(
            standing(7, None, &read),
            Standing::Unread("#7 reads as an issue that merged, a state not known".into())
        );
        assert_eq!(
            standing(1, Some(8), &read),
            Standing::Unread("#8 is an issue, not a pull request".into())
        );
        assert_eq!(
            standing(1, Some(6), &read),
            Standing::Unread("pull request #6 was not read: GitHub could not be reached".into())
        );
        assert_eq!(
            standing(2, Some(6), &read),
            Standing::Retired("issue #2 is closed".into()),
            "one known end is enough"
        );
    }

    #[test]
    fn add_refuses_a_closed_issue_or_a_guess_and_warns_on_a_merge() {
        let read: Read = vec![
            (1, issue(Is::Open)),
            (2, issue(Is::Closed)),
            (3, pull(Is::Open)),
            (4, pull(Is::Merged)),
            (6, Err("no".into())),
        ];
        assert_eq!(admit(1, None, &read), Admit::Yes);
        assert_eq!(admit(1, Some(3), &read), Admit::Yes);
        assert_eq!(admit(0, None, &read), Admit::Yes);
        assert_eq!(
            admit(2, None, &read),
            Admit::No("issue #2 is closed; an ask on it waits on work that is done".into())
        );
        assert_eq!(
            admit(6, None, &read),
            Admit::No("#6 was not read: no".into())
        );
        assert_eq!(
            admit(1, Some(6), &read),
            Admit::No("pull request #6 was not read: no".into())
        );
        assert_eq!(
            admit(1, Some(4), &read),
            Admit::Warn(
                "pull request #4 is merged; the ask is recorded, so say in it what is left to decide"
                    .into()
            )
        );
        assert_eq!(
            admit(2, Some(4), &read),
            Admit::No("issue #2 is closed; an ask on it waits on work that is done".into()),
            "a closed issue is refused before the merge is weighed"
        );
    }

    #[test]
    fn a_settled_issue_is_named_while_it_still_waits_or_was_left_untouched() {
        let last = Settled {
            id: 400,
            issue: 670,
            answered_at: "2026-11-01T09:45:06Z".into(),
            answer: "superseded by a wording correction".into(),
        };
        let at = |text: &str| {
            At::new(
                chrono::DateTime::parse_from_rfc3339(text)
                    .unwrap()
                    .timestamp(),
            )
        };
        let named = |m: Mark| (m.clone(), format!("{m:?}"));
        let with = |is: Is, updated: &str, marks: &[Mark]| {
            Ok(Subject {
                pull: false,
                is,
                updated: at(updated),
                marks: marks.iter().cloned().map(named).collect(),
            })
        };
        let person = Mark::State(State::NeedsPerson);
        let question = Mark::State(State::Question);
        assert_eq!(
            unasked(
                &last,
                &with(
                    Is::Open,
                    "2026-11-05T00:00:00Z",
                    &[person.clone(), question]
                )
            ),
            Some(format!(
                "#670 carries {person:?} and no open ask: ask 400 was answered 2026-11-01T09:45 (\"superseded by a wording correction\"). Ask again, or report it held by that answer"
            ))
        );
        assert_eq!(
            unasked(&last, &with(Is::Open, "2026-10-24T21:42:06Z", &[])),
            Some("#670 is untouched since ask 400 was answered 2026-11-01T09:45 (\"superseded by a wording correction\"). Report it held by that answer, or ask again".into())
        );
        assert!(
            unasked(&last, &with(Is::Open, "2026-11-01T09:45:06Z", &[])).is_some(),
            "a change in the same second is the answer's own"
        );
        assert_eq!(
            unasked(
                &last,
                &with(
                    Is::Open,
                    "2026-11-02T00:00:00Z",
                    &[Mark::Act(tehas_ports::Act::Approve)]
                )
            ),
            None,
            "acted on since, and nothing waits"
        );
        assert_eq!(
            unasked(&last, &with(Is::Closed, "2026-10-01T00:00:00Z", &[person])),
            None,
            "a closed issue waits on nobody, whatever its marks say"
        );
        assert_eq!(
            unasked(&last, &Err("GitHub could not be reached".into())),
            Some("#670: not read, so not known to be settled: GitHub could not be reached".into())
        );
        let unread = Settled {
            answered_at: "yesterday".into(),
            ..last
        };
        assert!(
            unasked(&unread, &with(Is::Open, "2026-10-24T21:42:06Z", &[]))
                .is_some_and(|w| w.contains("does not read")),
            "an answer's time that does not read is never settled"
        );
    }
}
