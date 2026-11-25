//! Which of a factory's pull requests industry asks it to refresh
//! (tehas-industry#821). Industry schedules a refresh and the factory runs
//! it: the loop sends `tehas refresh --pr N` for each [`Ask`], and the
//! dispatcher checks the request again at the start.
//!
//! Pure (AGENTS.md rule 4). The caller reads the pull requests through the
//! code host's port (tehas-ports' `Board::open_changes`), each as an
//! [`Open`], runs the asks, and passes the clock in.
//!
//! Every managed factory is asked: `refresh-pr` is among
//! `factory_api::NEEDED` (tehas-industry#1041), and every release that names
//! it starts a refresh asked while the factory's own scan is off.
//!
//! The overlap hold (tehas-industry#824): no refresh is asked for a pull
//! request whose paths meet those of an issue a cycle runs on or the start
//! order lets start ([`Line`]). The workshop holds the other way: it keeps an
//! issue out of the start order while a refresh of a pull request whose
//! paths meet it is asked or running. Both read paths by the queue's one
//! rule, [`queue::paths`], which `industry-millwright overlap` reads by too.

use std::collections::{BTreeMap, BTreeSet};

use decision::Seconds;
use factory_api::RefreshAsk;
use serde::{Deserialize, Serialize};
use tehas_ports::{Act, Mark, Mergeable, NotMergeable, State};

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

/// An issue a pull request closes, with its marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closing {
    pub number: u64,
    /// The issue is open. A closed one's work landed or is not wanted, so
    /// a pull request that closes it is never asked for
    /// (tehas-industry#1486).
    pub open: bool,
    pub marks: Vec<Mark>,
    /// Its marks by their label names, as the site spells them: what a
    /// record's [`Open::seen`] keeps, so a record 1.x wrote reads as the
    /// same marks. Only `seen` reads it; the rules read `marks`.
    pub labels: BTreeSet<String>,
    /// The paths its body names ([`queue::paths::paths`]).
    pub paths: Vec<String>,
}

/// One open pull request of the factory's repository, as the scheduler
/// reads it: the code host's `ChangeDigest` and what the read joined to it
/// (its files, the issues it closes and their marks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub number: u64,
    /// The branch it merges from.
    pub branch: String,
    pub head_sha: String,
    /// Opened by the factory's own account.
    pub by_bot: bool,
    /// Its branch is in a fork.
    pub cross_repo: bool,
    pub draft: bool,
    /// Whether it can merge now. Only `No(Conflict)` asks a refresh;
    /// `Unknown`, while the site works it out, is neither a conflict nor
    /// mergeable, and is read again at the next read.
    pub merge_state: Mergeable,
    pub marks: Vec<Mark>,
    /// Its marks by their label names, as the site spells them, for
    /// [`Open::seen`] alone.
    pub labels: BTreeSet<String>,
    pub closes: Vec<Closing>,
    /// The marks of every issue in `closes` were read. One whose marks were
    /// not is in `closes` with none: the pull request is never asked for,
    /// and the review count reads its issue's marks as unseen.
    pub closes_read: bool,
    /// The files it changes, as far as they were read.
    pub files: Vec<String>,
    /// Every changed file was read. A pull request with more files than
    /// one read takes may change anything.
    pub all_files: bool,
}

impl Open {
    /// The paths it changes: its files and the paths its issues' bodies
    /// name.
    pub fn paths(&self) -> Vec<String> {
        let mut out = self.files.clone();
        for c in &self.closes {
            out.extend(c.paths.iter().cloned());
        }
        out
    }

    /// What a decision about it reads besides the head: whether it is a
    /// draft, its labels and its issues' labels, each by its label name in
    /// sorted order, as 1.x wrote it into a record, so a record written
    /// before the ports reads as seen for the same marks. A change asks
    /// again.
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
/// change in what was read ([`Open::seen`]) or its time running out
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

/// One ask to send: `tehas refresh --pr <pr>`, for the head and the
/// labels it was decided at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pr: u64,
    pub head_sha: String,
    /// [`Open::seen`] when it was decided.
    pub seen: Vec<String>,
}

/// An issue whose paths no refresh may meet: a cycle runs on it, or the
/// start order lets it start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy {
    pub issue: u64,
    /// The start order lets it start; false: a cycle runs on it.
    pub ordered: bool,
    /// The paths its body names. None when its body was not read.
    pub paths: Option<Vec<String>>,
}

/// What the overlap hold reads of a factory's line, besides its pull
/// requests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The issues running and those the start order lets start.
    pub busy: Vec<Busy>,
    /// The factory holds a start order with `--only`, so no issue outside
    /// it starts. Without one any ready issue may start.
    pub ordered: bool,
}

/// Why a refresh is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// Its paths meet those of `issue`, which runs or, with `ordered`, the
    /// start order lets start.
    Meets {
        issue: u64,
        ordered: bool,
        shared: Vec<String>,
    },
    /// `issue` runs or may start, and its body or the pull request's files
    /// were not all read: they may meet.
    Unread { issue: u64, ordered: bool },
    /// The factory holds no start order with `--only`: any ready issue may
    /// start.
    NoOrder,
}

/// A pull request [`decide`] asks no refresh for, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub pr: u64,
    pub by: By,
}

impl Held {
    /// Why, for `industry status` and the log.
    pub fn says(&self) -> String {
        let what = |ordered: bool| {
            if ordered {
                "the start order lets it start"
            } else {
                "it runs"
            }
        };
        match &self.by {
            By::Meets {
                issue,
                ordered,
                shared,
            } => format!(
                "refresh of #{} held: it changes {} too, and #{issue}: {}",
                self.pr,
                shared.join(", "),
                what(*ordered)
            ),
            By::Unread { issue, ordered } => format!(
                "refresh of #{} held: its paths or those of #{issue} are not all read, and #{issue}: {}",
                self.pr,
                what(*ordered)
            ),
            By::NoOrder => format!(
                "refresh of #{} held: the factory holds no start order, so any ready issue may start",
                self.pr
            ),
        }
    }
}

/// What [`decide`] gives back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub asks: Vec<Ask>,
    /// The pull requests that would be asked for but are held, and why.
    pub held: Vec<Held>,
    /// The records to keep: only those of open pull requests at their
    /// current head.
    pub records: Records,
}

/// Why no refresh of `p` may be asked while `line` stands, if one may not.
/// `pulls` are the open pull requests: a busy issue's paths are its body's
/// and the files of the pull requests that close it, as
/// `millwright::overlap` reads them. The issues `p` closes are its own work.
/// A pull request with no paths, every file read, is never held: nothing
/// can be compared, as an issue that names no paths is never held in the
/// queue. A busy issue whose paths are none is passed by for the same
/// reason.
pub fn hold(p: &Open, pulls: &[Open], line: &Line) -> Option<By> {
    let ours = p.paths();
    if ours.is_empty() && p.all_files {
        return None;
    }
    if !line.ordered {
        return Some(By::NoOrder);
    }
    let own = |n: u64| p.closes.iter().any(|c| c.number == n);
    for b in line.busy.iter().filter(|b| !own(b.issue)) {
        let Some(body) = &b.paths else {
            return Some(By::Unread {
                issue: b.issue,
                ordered: b.ordered,
            });
        };
        let mut theirs = body.clone();
        for q in pulls
            .iter()
            .filter(|q| q.number != p.number && q.closes.iter().any(|c| c.number == b.issue))
        {
            if !q.all_files {
                return Some(By::Unread {
                    issue: b.issue,
                    ordered: b.ordered,
                });
            }
            theirs.extend(q.files.iter().cloned());
        }
        if theirs.is_empty() {
            continue;
        }
        if !p.all_files {
            return Some(By::Unread {
                issue: b.issue,
                ordered: b.ordered,
            });
        }
        let shared = queue::paths::shared(&ours, &theirs);
        if !shared.is_empty() {
            return Some(By::Meets {
                issue: b.issue,
                ordered: b.ordered,
                shared,
            });
        }
    }
    None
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
/// A pull request is asked for when the code host says it conflicts (a
/// merge state of `No(Conflict)`; `Unknown` is not), every issue it closes
/// was read with its marks, it is the
/// bot's own from a branch in the repository, it closes exactly one issue,
/// and no other open pull request closes that issue, and that issue is
/// open: a refresh of landed work is wasted. The branch's name is
/// not read: a cycle's `finish/issue-<n>` draft or `lean/issue-<n>` is
/// asked for as `feature/issue-<n>` is, as the factory's own scan did. The
/// issue carries `State::AwaitingMerge` or, after a handoff,
/// `State::NeedsPerson`. Not while a refresh works on it, nor while the
/// issue runs, is escalated or is planned: the factory drops a request for
/// those at the start, so asking would only be declined. It checks the rest
/// (a draft among them) and declines with its reason. Nor while [`hold`]
/// holds it for `line`: it is then in [`Decision::held`].
///
/// A record holds while the pull request is open at the same head. A
/// change in [`Open::seen`] asks again at once. Otherwise a written or
/// declined ask is made again after [`RECHECK`], and a failed one at the
/// next read, or after [`RETRY_AFTER`] once it failed [`RETRIES`] times. A
/// record from later than `now` is due, so a clock set back never stops the
/// asks.
pub fn decide(pulls: &[Open], records: &Records, line: &Line, now: Seconds) -> Decision {
    let open: BTreeMap<u64, &Open> = pulls.iter().map(|p| (p.number, p)).collect();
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
    let mut held = Vec::new();
    let asks = pulls
        .iter()
        .filter(|p| askable(p, &closers))
        .filter(|p| match hold(p, pulls, line) {
            Some(by) => {
                held.push(Held { pr: p.number, by });
                false
            }
            None => true,
        })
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
    Decision {
        asks,
        held,
        records,
    }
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

fn askable(p: &Open, closers: &BTreeMap<u64, u32>) -> bool {
    if p.merge_state != Mergeable::No(NotMergeable::Conflict)
        || !p.by_bot
        || p.cross_repo
        || p.head_sha.is_empty()
        || !p.closes_read
    {
        return false;
    }
    let [issue] = p.closes.as_slice() else {
        return false;
    };
    if !issue.open {
        return false;
    }
    if closers.get(&issue.number) != Some(&1) {
        return false;
    }
    let has = |marks: &[Mark], m: Mark| marks.contains(&m);
    !has(&p.marks, Mark::State(State::Refreshing))
        && [State::AwaitingMerge, State::NeedsPerson]
            .into_iter()
            .any(|st| has(&issue.marks, Mark::State(st)))
        && ![
            Mark::State(State::Running),
            Mark::State(State::Escalated),
            Mark::Act(Act::Plan),
        ]
        .into_iter()
        .any(|m| has(&issue.marks, m))
}

/// What the factory's answers make of `records`, at `now`, and the lines
/// to warn with. An answer for a pull request at another head than the
/// record's starts a new record; one at the same head keeps its
/// [`Record::since`], unless the ask before it failed. Failed asks count in a row only at the same
/// [`Open::seen`], and warn once, at the [`RETRIES`]th.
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
                    "tehas refresh exits {code}: {}; no refresh asked this turn",
                    a.said
                ));
                continue;
            }
            // An answer this does not know asked nothing it can count on.
            _ => {
                warnings.push(format!(
                    "tehas refresh answered in a way industry does not know: {}; no refresh asked this turn",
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
