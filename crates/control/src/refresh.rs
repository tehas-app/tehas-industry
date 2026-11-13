//! Which of a factory's pull requests industry asks it to refresh
//! (tehas-industry#821). Industry schedules a refresh and the factory runs
//! it: the loop sends `tehasbot refresh --pr N` for each [`Ask`], and the
//! dispatcher checks the request again at the start.
//!
//! Pure (AGENTS.md rule 4). The caller reads the pull requests from GitHub,
//! runs the asks, and passes the clock in.
//!
//! Only a factory that lists both `refresh-pr` and `refresh-pr-starts` is
//! asked. An older one keeps its own timed scan (`TEHAS_REFRESH_CONFLICTS`)
//! until `factory_api::LOWEST` reaches v0.29.0 (tehas-industry#1041).

use std::collections::{BTreeMap, BTreeSet};

use decision::Seconds;
use factory_api::{REFRESH_PR, REFRESH_PR_STARTS, RefreshAsk};
use queue::pull::issue_of;
use queue::ticket::label::{ESCALATED, PLAN, REFRESHING, RUNNING};
use serde::{Deserialize, Serialize};

/// How many asks in a row may fail with exit 1 at one head before industry
/// stops asking at that head and says so.
pub const RETRIES: u32 = 3;

/// What GitHub says of a pull request's merge with its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mergeable {
    Conflicting,
    Mergeable,
    /// GitHub computes it lazily: read again at the next read.
    Unknown,
}

impl Mergeable {
    /// GitHub's word. Anything else is read as not known yet.
    pub fn from_github(word: &str) -> Mergeable {
        match word {
            "CONFLICTING" => Mergeable::Conflicting,
            "MERGEABLE" => Mergeable::Mergeable,
            _ => Mergeable::Unknown,
        }
    }
}

/// An issue a pull request closes, with its labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closing {
    pub number: u64,
    pub labels: BTreeSet<String>,
}

/// One open pull request of the factory's repository, as GitHub said it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub head_ref: String,
    pub head_sha: String,
    /// Opened by the factory's own account.
    pub by_bot: bool,
    /// Its branch is in a fork.
    pub cross_repo: bool,
    pub mergeable: Mergeable,
    pub labels: BTreeSet<String>,
    pub closes: Vec<Closing>,
}

/// What came of the last ask for a pull request, at one head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Outcome {
    /// The factory wrote the request.
    Asked,
    /// The factory said it does not refresh it, and why.
    Declined { why: String },
    /// The ask failed `times` turns in a row, and is made again.
    Retry { times: u32, why: String },
    /// It failed [`RETRIES`] times: no more asks at this head.
    GaveUp { why: String },
}

/// The last ask for a pull request. A new head replaces it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub head_sha: String,
    pub at: Seconds,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// Each pull request's last ask, by its number.
pub type Records = BTreeMap<u64, Record>;

/// One ask to send: `tehasbot refresh --pr <pr>`, for the head it was
/// decided at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pr: u64,
    pub head_sha: String,
}

/// What [`decide`] gives back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub asks: Vec<Ask>,
    /// The records to keep: only those of open pull requests at their
    /// current head.
    pub records: Records,
}

/// What one ask answered: the factory's word, and the text that came with
/// it for the log (its standard error, or why the command did not run).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub ask: Ask,
    pub result: RefreshAsk,
    pub said: String,
}

/// Whether industry schedules this factory's refreshes: it lists both
/// features. The one place an older factory's path differs.
pub fn by_industry(features: &[String]) -> bool {
    [REFRESH_PR, REFRESH_PR_STARTS]
        .iter()
        .all(|f| features.iter().any(|g| g == f))
}

/// The asks to send for one factory with `features`, from its open `pulls`
/// and the `records` of earlier asks.
///
/// A pull request is asked for when GitHub says it conflicts, it is the
/// bot's own from a branch in the repository, it closes exactly the one
/// issue its branch names, and no other open pull request closes that issue.
/// Not while a refresh works on it, nor while the issue runs, is escalated
/// or is planned. The factory checks the rest and declines with its reason.
/// Each head is asked for once, unless the ask failed and may be retried.
pub fn decide(pulls: &[Pull], features: &[String], records: &Records) -> Decision {
    let open: BTreeMap<u64, &Pull> = pulls.iter().map(|p| (p.number, p)).collect();
    let records: Records = records
        .iter()
        .filter(|(n, r)| open.get(n).is_some_and(|p| p.head_sha == r.head_sha))
        .map(|(n, r)| (*n, r.clone()))
        .collect();
    if !by_industry(features) {
        return Decision {
            asks: Vec::new(),
            records,
        };
    }
    let mut closers: BTreeMap<u64, u32> = BTreeMap::new();
    for p in pulls {
        for c in &p.closes {
            *closers.entry(c.number).or_default() += 1;
        }
    }
    let asks = pulls
        .iter()
        .filter(|p| askable(p, &closers))
        .filter(|p| match records.get(&p.number).map(|r| &r.outcome) {
            None => true,
            Some(Outcome::Retry { times, .. }) => *times < RETRIES,
            Some(_) => false,
        })
        .map(|p| Ask {
            pr: p.number,
            head_sha: p.head_sha.clone(),
        })
        .collect();
    Decision { asks, records }
}

fn askable(p: &Pull, closers: &BTreeMap<u64, u32>) -> bool {
    if p.mergeable != Mergeable::Conflicting || !p.by_bot || p.cross_repo || p.head_sha.is_empty() {
        return false;
    }
    let [issue] = p.closes.as_slice() else {
        return false;
    };
    if issue_of(&p.head_ref) != Some(issue.number) || closers.get(&issue.number) != Some(&1) {
        return false;
    }
    !p.labels.contains(REFRESHING)
        && ![RUNNING, ESCALATED, PLAN]
            .iter()
            .any(|l| issue.labels.contains(*l))
}

/// What the factory's answers make of `records`, at `now`, and the lines
/// to warn with. An answer for a pull request at another head than the
/// record's starts a new record.
pub fn settle(records: &Records, answers: &[Answer], now: Seconds) -> (Records, Vec<String>) {
    let mut records = records.clone();
    let mut warnings = Vec::new();
    for a in answers {
        let pr = a.ask.pr;
        let short = short(&a.ask.head_sha);
        let earlier = records
            .get(&pr)
            .filter(|r| r.head_sha == a.ask.head_sha)
            .map(|r| r.outcome.clone());
        let outcome = match &a.result {
            RefreshAsk::Written => Outcome::Asked,
            RefreshAsk::Declined(why) => Outcome::Declined { why: why.clone() },
            RefreshAsk::Retry => {
                let times = match earlier {
                    Some(Outcome::Retry { times, .. }) => times + 1,
                    _ => 1,
                };
                if times >= RETRIES {
                    warnings.push(format!(
                        "refresh of #{pr} at {short} not asked: {times} tries failed: {}; asked again at its next head",
                        a.said
                    ));
                    Outcome::GaveUp {
                        why: a.said.clone(),
                    }
                } else {
                    Outcome::Retry {
                        times,
                        why: a.said.clone(),
                    }
                }
            }
            RefreshAsk::Broken(code) => {
                warnings.push(format!(
                    "tehasbot refresh exits {code}: {}; no refresh asked this turn",
                    a.said
                ));
                continue;
            }
        };
        records.insert(
            pr,
            Record {
                head_sha: a.ask.head_sha.clone(),
                at: now,
                outcome,
            },
        );
    }
    (records, warnings)
}

/// A head's first seven characters, as GitHub shows a commit.
pub fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}
