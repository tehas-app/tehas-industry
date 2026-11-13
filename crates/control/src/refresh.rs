//! Which of a factory's pull requests industry asks it to refresh
//! (tehas-industry#821). Industry schedules a refresh and the factory runs
//! it: the loop sends `tehasbot refresh --pr N` for each [`Ask`], and the
//! dispatcher checks the request again at the start.
//!
//! Pure (AGENTS.md rule 4). The caller reads the pull requests from GitHub,
//! runs the asks, and passes the clock in.
//!
//! Every managed factory is asked: `refresh-pr` and `refresh-pr-starts` are
//! among `factory_api::NEEDED` (tehas-industry#1041).

use std::collections::{BTreeMap, BTreeSet};

use decision::Seconds;
use factory_api::RefreshAsk;
use queue::ticket::label::{AWAITING_MERGE, ESCALATED, NEEDS_PERSON, PLAN, REFRESHING, RUNNING};
use serde::{Deserialize, Serialize};

/// How many asks in a row may fail at one head, one per read, before
/// industry says so and asks only every [`RETRY_AFTER`].
pub const RETRIES: u32 = 3;

/// How long after its last failed ask a pull request that failed
/// [`RETRIES`] times is asked again. A stopped machine or a slow GitHub
/// passes, so a pull request is never given up.
pub const RETRY_AFTER: Seconds = 3_600;

/// How long an ask the factory wrote or declined holds while nothing it
/// read changes. The factory's reasons hang on more than the head (a cycle
/// that starts, a second pull request, GitHub still computing), and the
/// scan industry replaced looked again every 10 minutes.
pub const RECHECK: Seconds = 600;

/// How long the factory's `demand.refreshHold` may say something before
/// `industry status` warns of it: a hold that lasts is a refresh nobody
/// runs (tehas-industry#1042).
pub const HOLD_WARN_AFTER: Seconds = 3_600;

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
    pub head_sha: String,
    /// Opened by the factory's own account.
    pub by_bot: bool,
    /// Its branch is in a fork.
    pub cross_repo: bool,
    pub draft: bool,
    pub mergeable: Mergeable,
    pub labels: BTreeSet<String>,
    pub closes: Vec<Closing>,
}

impl Pull {
    /// What a decision about it reads besides the head: whether it is a
    /// draft, its labels and its issues' labels. A change asks again.
    pub fn seen(&self) -> Vec<String> {
        let mut out: Vec<String> = self.labels.iter().map(|l| format!("pr {l}")).collect();
        if self.draft {
            out.push("pr draft".to_owned());
        }
        for c in &self.closes {
            out.extend(c.labels.iter().map(|l| format!("#{} {l}", c.number)));
        }
        out
    }
}

/// What came of the last ask for a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Outcome {
    /// The factory wrote the request.
    Asked,
    /// The factory said it does not refresh it, and why.
    Declined { why: String },
    /// The ask failed `times` reads in a row, and is made again: at the
    /// next read, or after [`RETRY_AFTER`] once it failed [`RETRIES`] times.
    Retry { times: u32, why: String },
}

/// The last ask for a pull request at its head. A new head drops it; a
/// change in what was read ([`Pull::seen`]) or its time running out
/// ([`decide`]) asks again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub head_sha: String,
    #[serde(default)]
    pub seen: Vec<String>,
    /// When the last ask was answered.
    pub at: Seconds,
    /// When the factory first took or declined an ask at this head. A
    /// failed ask carries the time of the record before it, so the first
    /// answer after failures starts it. None in a record from before it was
    /// kept, which reads as `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Seconds>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

impl Record {
    /// When the factory first took or declined an ask at this head.
    pub fn since(&self) -> Seconds {
        self.since.unwrap_or(self.at)
    }
}

/// Each pull request's last ask, by its number.
pub type Records = BTreeMap<u64, Record>;

/// One ask to send: `tehasbot refresh --pr <pr>`, for the head and the
/// labels it was decided at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pr: u64,
    pub head_sha: String,
    /// [`Pull::seen`] when it was decided.
    pub seen: Vec<String>,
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

/// The asks to send at `now` for one factory, from its open `pulls` and
/// the `records` of earlier asks.
///
/// A pull request is asked for when GitHub says it conflicts, it is the
/// bot's own from a branch in the repository, it closes exactly one issue,
/// and no other open pull request closes that issue. The branch's name is
/// not read: a cycle's `finish/issue-<n>` draft or `lean/issue-<n>` is
/// asked for as `feature/issue-<n>` is, as the factory's own scan did. The issue carries `tehas:awaiting-merge` or, after a handoff,
/// `needs-human-attention`. Not while a refresh works on it, nor while the
/// issue runs, is escalated or is planned: the factory drops a request for
/// those at the start, so asking would only be declined. It checks the rest
/// (a draft among them) and declines with its reason.
///
/// A record holds while the pull request is open at the same head. A
/// change in [`Pull::seen`] asks again at once. Otherwise a written or
/// declined ask is made again after [`RECHECK`], and a failed one at the
/// next read, or after [`RETRY_AFTER`] once it failed [`RETRIES`] times. A
/// record from later than `now` is due, so a clock set back never stops the
/// asks.
pub fn decide(pulls: &[Pull], records: &Records, now: Seconds) -> Decision {
    let open: BTreeMap<u64, &Pull> = pulls.iter().map(|p| (p.number, p)).collect();
    let mut records: Records = records
        .iter()
        .filter(|(n, r)| open.get(n).is_some_and(|p| p.head_sha == r.head_sha))
        .map(|(n, r)| (*n, r.clone()))
        .collect();
    let mut closers: BTreeMap<u64, u32> = BTreeMap::new();
    for p in pulls {
        for c in &p.closes {
            *closers.entry(c.number).or_default() += 1;
        }
    }
    let asks = pulls
        .iter()
        .filter(|p| askable(p, &closers))
        .filter(|p| {
            records
                .get(&p.number)
                .is_none_or(|r| r.seen != p.seen() || due(r, now))
        })
        .map(|p| Ask {
            pr: p.number,
            head_sha: p.head_sha.clone(),
            seen: p.seen(),
        })
        .collect::<Vec<_>>();
    // A record not asked for keeps what this read saw, so a label that goes
    // on and off again between reads asks again when it is back.
    for (n, r) in &mut records {
        if !asks.iter().any(|a| a.pr == *n)
            && let Some(p) = open.get(n)
        {
            r.seen = p.seen();
        }
    }
    Decision { asks, records }
}

/// Whether the pull request of record `r` is asked for again at `now`.
fn due(r: &Record, now: Seconds) -> bool {
    let after = match &r.outcome {
        Outcome::Retry { times, .. } if *times < RETRIES => return true,
        Outcome::Retry { .. } => RETRY_AFTER,
        Outcome::Asked | Outcome::Declined { .. } => RECHECK,
    };
    r.at > now || now - r.at >= after
}

fn askable(p: &Pull, closers: &BTreeMap<u64, u32>) -> bool {
    if p.mergeable != Mergeable::Conflicting || !p.by_bot || p.cross_repo || p.head_sha.is_empty() {
        return false;
    }
    let [issue] = p.closes.as_slice() else {
        return false;
    };
    if closers.get(&issue.number) != Some(&1) {
        return false;
    }
    !p.labels.contains(REFRESHING)
        && [AWAITING_MERGE, NEEDS_PERSON]
            .iter()
            .any(|l| issue.labels.contains(*l))
        && ![RUNNING, ESCALATED, PLAN]
            .iter()
            .any(|l| issue.labels.contains(*l))
}

/// What the factory's answers make of `records`, at `now`, and the lines
/// to warn with. An answer for a pull request at another head than the
/// record's starts a new record; one at the same head keeps its
/// [`Record::since`], unless the ask before it failed. Failed asks count in a row only at the same
/// [`Pull::seen`], and warn once, at the [`RETRIES`]th.
pub fn settle(records: &Records, answers: &[Answer], now: Seconds) -> (Records, Vec<String>) {
    let mut records = records.clone();
    let mut warnings = Vec::new();
    for a in answers {
        let pr = a.ask.pr;
        let short = short(&a.ask.head_sha);
        let head = records.get(&pr).filter(|r| r.head_sha == a.ask.head_sha);
        let earlier = head
            .filter(|r| r.seen == a.ask.seen)
            .map(|r| r.outcome.clone());
        let outcome = match &a.result {
            RefreshAsk::Written => Outcome::Asked,
            RefreshAsk::Declined(why) => Outcome::Declined { why: why.clone() },
            RefreshAsk::Retry => {
                let times = match earlier {
                    Some(Outcome::Retry { times, .. }) => times.saturating_add(1),
                    _ => 1,
                };
                if times == RETRIES {
                    warnings.push(format!(
                        "refresh of #{pr} at {short} not asked: {times} tries failed: {}; asked again every {} min while it fails",
                        a.said,
                        RETRY_AFTER / 60
                    ));
                }
                Outcome::Retry {
                    times,
                    why: a.said.clone(),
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
        // Only an answered ask starts the clock: a failed one never reached
        // the factory. A failure carries the clock it found; an answer after
        // failures starts it now.
        let since = match (&outcome, head) {
            (Outcome::Retry { .. }, Some(r)) => r.since(),
            (_, Some(r)) if !matches!(r.outcome, Outcome::Retry { .. }) => r.since(),
            _ => now,
        };
        records.insert(
            pr,
            Record {
                head_sha: a.ask.head_sha.clone(),
                seen: a.ask.seen.clone(),
                at: now,
                since: Some(since),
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
