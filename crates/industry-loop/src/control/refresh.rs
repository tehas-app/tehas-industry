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
/// read changes: decision's, which the snapshot's count of an ask reads too.
pub use decision::RECHECK;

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
    /// The paths its body names ([`queue::paths`]).
    pub paths: Vec<String>,
    /// Its body has the `pi-spec v1` block that a factory of tehas 2.4 wants
    /// ([`queue::has_spec`]).
    pub spec: bool,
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

/// What the records-keeping decision reads of one record and the read, as
/// plain values: the head strings enter only through these two flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeepFacts {
    /// The read holds the record's pull request.
    pub open: bool,
    /// The pull request it holds is at the record's head.
    pub head_matches: bool,
}

/// Whether a record is kept: only records of open pull requests at their
/// current head, and all of those.
pub(crate) fn keep_record(f: &KeepFacts) -> bool {
    f.open && f.head_matches
}

/// The plain values the keeping reads of a record's head against the head
/// of the pull request the read holds under its number (None: it holds
/// none).
pub(crate) fn keep_facts(open_head: Option<&str>, record_head: &str) -> KeepFacts {
    KeepFacts {
        open: open_head.is_some(),
        head_matches: open_head == Some(record_head),
    }
}

/// One ask to send: `tehas refresh --pr <pr>`, for the head and the
/// labels it was decided at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pr: u64,
    pub head_sha: String,
    /// [`Open::seen`] when it was decided.
    pub seen: Vec<String>,
    /// [`Closing::spec`] of the issue it closes. Without it the caller asks
    /// the factory first whether it needs the block.
    pub spec: bool,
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
                // Whoever opens a pull request names its files.
                shared
                    .iter()
                    .map(|path| bounded::word(path))
                    .collect::<Vec<_>>()
                    .join(", "),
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

/// What the ask decision reads of one pull request, as plain values: each
/// mark test folded to the one flag of the mark it asks for, the closers
/// of its one issue held as a small number, and the head only as whether
/// it is empty. What the scheduler reads out of the marks, the closers map
/// and the strings, all of it, is these flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AskFacts {
    /// Its merge state is `No(Conflict)`: `Unknown`, while the site works
    /// it out, is not a conflict.
    pub conflict: bool,
    /// Opened by the factory's own account.
    pub by_bot: bool,
    /// Its branch is in a fork.
    pub cross_repo: bool,
    /// Its head sha is empty.
    pub head_empty: bool,
    /// Every issue it closes was read with its marks.
    pub closes_read: bool,
    /// It closes exactly one issue.
    pub one_close: bool,
    /// That issue is open.
    pub issue_open: bool,
    /// How many open pull requests close that issue, held at three once
    /// past it: the choice compares the count against one.
    pub closers: u8,
    /// Its own marks hold `State::Refreshing`: a refresh works on it.
    pub pr_refreshing: bool,
    /// The issue's marks hold `State::AwaitingMerge` or
    /// `State::NeedsPerson`.
    pub issue_wanted: bool,
    /// The issue's marks hold `State::Running`, `State::Escalated` or
    /// `Act::Plan`: the factory drops a request for those at the start.
    pub issue_blocked: bool,
}

/// Whether one pull request may be asked for a refresh, read of plain
/// values: what the code host says of the pull request, and what its one
/// issue's marks say. The overlap hold is the caller's other question, and
/// the record's timing its third; both can only take an ask away, never
/// add one.
pub(crate) fn ask_choice(f: &AskFacts) -> bool {
    f.conflict
        && f.by_bot
        && !f.cross_repo
        && !f.head_empty
        && f.closes_read
        && f.one_close
        && f.issue_open
        && f.closers == 1
        && !f.pr_refreshing
        && f.issue_wanted
        && !f.issue_blocked
}

/// The plain values [`ask_choice`] reads of `p`: its own flags, its one
/// issue's marks as the three flags they answer, and the closers of that
/// issue counted over every `pulls` close entry, the same count the old
/// closers map held.
pub(crate) fn ask_facts(p: &Open, pulls: &[Open]) -> AskFacts {
    let has = |marks: &[Mark], m: Mark| marks.contains(&m);
    let issue = p.closes.first();
    AskFacts {
        conflict: p.merge_state == Mergeable::No(NotMergeable::Conflict),
        by_bot: p.by_bot,
        cross_repo: p.cross_repo,
        head_empty: p.head_sha.is_empty(),
        closes_read: p.closes_read,
        one_close: p.closes.len() == 1,
        issue_open: issue.is_some_and(|i| i.open),
        closers: issue.map_or(0, |i| {
            pulls
                .iter()
                .flat_map(|q| q.closes.iter())
                .filter(|c| c.number == i.number)
                .count()
                .min(3) as u8
        }),
        pr_refreshing: has(&p.marks, Mark::State(State::Refreshing)),
        issue_wanted: issue.is_some_and(|i| {
            [State::AwaitingMerge, State::NeedsPerson]
                .into_iter()
                .any(|st| has(&i.marks, Mark::State(st)))
        }),
        issue_blocked: issue.is_some_and(|i| {
            [
                Mark::State(State::Running),
                Mark::State(State::Escalated),
                Mark::Act(Act::Plan),
            ]
            .into_iter()
            .any(|m| has(&i.marks, m))
        }),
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

/// One busy issue's plain values, as the overlap hold reads it. The busy
/// issue's number, its ordered flag and the shared paths stay with
/// [`hold`]: the choice itself needs only these flags, so the verifier
/// proves the law of values it need not walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BusyFacts {
    /// The busy issue's body was read.
    pub body_read: bool,
    /// Another open pull request closes this issue and its files were not
    /// all read: they may meet.
    pub closer_unread: bool,
    /// The busy side has a path to compare: its body's, or a closer's.
    pub theirs: bool,
    /// The pull request's files were all read.
    pub all_files: bool,
    /// The two sides share a path ([`queue::shared`]).
    pub shares: bool,
}

/// The overlap-hold question as plain values: whether the pull request has
/// anything to compare, whether the factory holds a start order, and the
/// one busy issue under question (None: the line holds none outside the
/// issues the pull request itself closes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoldFacts {
    /// The pull request names a path, or its files were not all read and
    /// may name one.
    pub compare: bool,
    /// The factory holds a start order with `--only`.
    pub ordered: bool,
    pub busy: Option<BusyFacts>,
}

/// Why the overlap hold holds, as the choice sees it, without the busy
/// issue's number, its ordered flag and the shared paths, which [`hold`]
/// attaches to make a [`By`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoldKind {
    NoOrder,
    Unread,
    Meets,
}

/// The plain values the overlap hold reads of the busy issue `b` against
/// `p`, and the shared paths behind its `shares` flag: `b`'s body's paths
/// and the files of the other open pull requests that close it, compared
/// with `p`'s by [`queue::shared`]. The paths ride along for [`hold`]'s
/// answer alone; the choice reads only the flags.
pub(crate) fn busy_facts(b: &Busy, p: &Open, pulls: &[Open]) -> (BusyFacts, Vec<String>) {
    let body_read = b.paths.is_some();
    let mut theirs: Vec<String> = b.paths.clone().unwrap_or_default();
    let mut closer_unread = false;
    if body_read {
        for q in pulls
            .iter()
            .filter(|q| q.number != p.number && q.closes.iter().any(|c| c.number == b.issue))
        {
            if !q.all_files {
                closer_unread = true;
                break;
            }
            theirs.extend(q.files.iter().cloned());
        }
    }
    let shared = if body_read && !closer_unread && !theirs.is_empty() && p.all_files {
        queue::shared(&p.paths(), &theirs)
    } else {
        Vec::new()
    };
    (
        BusyFacts {
            body_read,
            closer_unread,
            theirs: !theirs.is_empty(),
            all_files: p.all_files,
            shares: !shared.is_empty(),
        },
        shared,
    )
}

/// Whether a refresh of the pull request may be asked while the line
/// stands: the overlap hold's rule, read of plain values. None lets the
/// ask pass.
pub(crate) fn hold_choice(f: &HoldFacts) -> Option<HoldKind> {
    if !f.compare {
        return None;
    }
    if !f.ordered {
        return Some(HoldKind::NoOrder);
    }
    let b = f.busy?;
    if !b.body_read || b.closer_unread {
        return Some(HoldKind::Unread);
    }
    if !b.theirs {
        return None;
    }
    if !b.all_files {
        return Some(HoldKind::Unread);
    }
    b.shares.then_some(HoldKind::Meets)
}

/// Why no refresh of `p` may be asked while `line` stands, if one may not.
/// `pulls` are the open pull requests: a busy issue's paths are its body's
/// and the files of the pull requests that close it, as
/// `millwright::overlap` reads them. The issues `p` closes are its own work.
/// A pull request with no paths, every file read, is never held: nothing
/// can be compared, as an issue that names no paths is never held in the
/// queue. A busy issue whose paths are none is passed by for the same
/// reason.
///
/// The decision is [`hold_choice`], proved over its plain values. This
/// reads the maps, sets and strings into those values and attaches the
/// busy issue's number, its ordered flag and the shared paths to the
/// answer. The wiring is pinned by ordinary tests, not by the proof.
pub fn hold(p: &Open, pulls: &[Open], line: &Line) -> Option<By> {
    let ours = p.paths();
    let compare = !(ours.is_empty() && p.all_files);
    if hold_choice(&HoldFacts {
        compare,
        ordered: line.ordered,
        busy: None,
    })
    .is_some()
    {
        return Some(By::NoOrder);
    }
    if !compare {
        return None;
    }
    let own = |n: u64| p.closes.iter().any(|c| c.number == n);
    for b in line.busy.iter().filter(|b| !own(b.issue)) {
        let (f, shared) = busy_facts(b, p, pulls);
        match hold_choice(&HoldFacts {
            compare,
            ordered: line.ordered,
            busy: Some(f),
        }) {
            // An unordered line was answered before the loop, and no
            // other input answers NoOrder, so only these two answers can
            // come back here; the kinds are named because the match must
            // name every one.
            None | Some(HoldKind::NoOrder) => continue,
            Some(HoldKind::Unread) => {
                return Some(By::Unread {
                    issue: b.issue,
                    ordered: b.ordered,
                });
            }
            Some(HoldKind::Meets) => {
                return Some(By::Meets {
                    issue: b.issue,
                    ordered: b.ordered,
                    shared,
                });
            }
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
///
/// The ask decision is [`ask_choice`] over the plain values [`ask_facts`]
/// reads of each pull request, then [`hold`], then the record's timing;
/// the timing can only take asks away, never add one. The records kept are
/// [`keep_record`]'s answer on what [`keep_facts`] reads of each. The
/// wiring of both is pinned by ordinary tests, not by the proofs.
pub fn decide(pulls: &[Open], records: &Records, line: &Line, now: Seconds) -> Decision {
    let open: BTreeMap<u64, &Open> = pulls.iter().map(|p| (p.number, p)).collect();
    let mut records: Records = records
        .iter()
        .filter(|(n, r)| {
            keep_record(&keep_facts(
                open.get(n).map(|p| p.head_sha.as_str()),
                &r.head_sha,
            ))
        })
        .map(|(n, r)| (*n, r.clone()))
        .collect();
    let mut held = Vec::new();
    let asks = pulls
        .iter()
        .filter(|p| ask_choice(&ask_facts(p, pulls)))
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
            spec: p.closes.iter().all(|c| c.spec),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The bot's conflicting pull request `n`, closing open issue `n` that
    /// awaits merge, at head `h`, every file read and no path named.
    fn pull(n: u64) -> Open {
        Open {
            number: n,
            branch: String::new(),
            head_sha: "h".to_owned(),
            by_bot: true,
            cross_repo: false,
            draft: false,
            merge_state: Mergeable::No(NotMergeable::Conflict),
            marks: Vec::new(),
            labels: Default::default(),
            closes: vec![Closing {
                number: n,
                open: true,
                marks: vec![Mark::State(State::AwaitingMerge)],
                labels: Default::default(),
                paths: Vec::new(),
                spec: true,
            }],
            closes_read: true,
            files: Vec::new(),
            all_files: true,
        }
    }

    /// The pull request of [`pull`] `n` that names the path `f`.
    fn naming(n: u64, f: &str) -> Open {
        Open {
            files: vec![f.to_owned()],
            ..pull(n)
        }
    }

    fn asked(pulls: &[Open]) -> Vec<u64> {
        decide(pulls, &Records::new(), &Line::default(), 200)
            .asks
            .iter()
            .map(|a| a.pr)
            .collect()
    }

    /// The facts of an askable pull request, one per flag.
    fn askable_facts() -> AskFacts {
        AskFacts {
            conflict: true,
            by_bot: true,
            cross_repo: false,
            head_empty: false,
            closes_read: true,
            one_close: true,
            issue_open: true,
            closers: 1,
            pr_refreshing: false,
            issue_wanted: true,
            issue_blocked: false,
        }
    }

    /// The choice reads every flag of the law: one flip turns the ask off,
    /// so no flag can go unread, and the closers count only asks at one.
    #[test]
    fn ask_choice_flips_on_each_plain_flag() {
        assert!(ask_choice(&askable_facts()));
        let mut f = askable_facts();
        f.conflict = false;
        assert!(!ask_choice(&f), "conflict");
        let mut f = askable_facts();
        f.by_bot = false;
        assert!(!ask_choice(&f), "bot");
        let mut f = askable_facts();
        f.cross_repo = true;
        assert!(!ask_choice(&f), "fork");
        let mut f = askable_facts();
        f.head_empty = true;
        assert!(!ask_choice(&f), "head");
        let mut f = askable_facts();
        f.closes_read = false;
        assert!(!ask_choice(&f), "closes read");
        let mut f = askable_facts();
        f.one_close = false;
        assert!(!ask_choice(&f), "one close");
        let mut f = askable_facts();
        f.issue_open = false;
        assert!(!ask_choice(&f), "issue open");
        let mut f = askable_facts();
        f.pr_refreshing = true;
        assert!(!ask_choice(&f), "refreshing");
        let mut f = askable_facts();
        f.issue_wanted = false;
        assert!(!ask_choice(&f), "wanted");
        let mut f = askable_facts();
        f.issue_blocked = true;
        assert!(!ask_choice(&f), "blocked");
        for times in [0u8, 2, 3] {
            let mut f = askable_facts();
            f.closers = times;
            assert!(!ask_choice(&f), "closers {times}");
        }
    }

    /// The one pull request of [`pull`] changed by `change`: `decide` must
    /// ask for it exactly when `ask_choice` allows the facts `ask_facts`
    /// reads of the same shape.
    fn shape_agrees(what: &str, change: impl FnOnce(&mut Open)) {
        let mut p = pull(1);
        change(&mut p);
        let pulls = vec![p.clone()];
        assert_eq!(
            asked(&pulls).contains(&1),
            ask_choice(&ask_facts(&p, &pulls)),
            "{what}"
        );
    }

    /// The scheduler's ask path runs through [`ask_facts`] and
    /// [`ask_choice`]: each shape of the one pull request is asked for
    /// exactly when the choice allows the facts the read derives of it,
    /// and a second closer takes the ask from both pull requests.
    #[test]
    fn decide_asks_exactly_where_ask_choice_allows() {
        assert_eq!(asked(&[pull(1)]), [1]);
        shape_agrees("a person's", |p| p.by_bot = false);
        shape_agrees("from a fork", |p| p.cross_repo = true);
        shape_agrees("no head", |p| p.head_sha.clear());
        shape_agrees("marks unread", |p| p.closes_read = false);
        shape_agrees("closes nothing", |p| p.closes.clear());
        shape_agrees("closes two", |p| {
            p.closes.push(Closing {
                number: 9,
                open: true,
                marks: Vec::new(),
                labels: Default::default(),
                paths: Vec::new(),
                spec: true,
            });
        });
        shape_agrees("the issue closed", |p| p.closes[0].open = false);
        shape_agrees("a refresh works on it", |p| {
            p.marks = vec![Mark::State(State::Refreshing)];
        });
        shape_agrees("the issue runs", |p| {
            p.closes[0].marks = vec![Mark::State(State::Running)];
        });
        shape_agrees("the issue awaits a person", |p| {
            p.closes[0].marks = vec![Mark::State(State::NeedsPerson)];
        });
        shape_agrees("the issue is planned", |p| {
            p.closes[0].marks = vec![Mark::Act(Act::Plan)];
        });
        shape_agrees("the issue carries nothing", |p| {
            p.closes[0].marks = Vec::new();
        });
        let two = vec![
            pull(1),
            Open {
                number: 2,
                ..pull(1)
            },
        ];
        assert!(asked(&two).is_empty());
        for p in &two {
            assert!(!ask_choice(&ask_facts(p, &two)), "a second closer");
        }
    }

    /// The keeping reads each flag, and [`keep_facts`] reads the heads the
    /// same way: kept only for an open pull request at the record's head.
    #[test]
    fn keep_record_flips_on_each_plain_flag() {
        assert!(keep_record(&KeepFacts {
            open: true,
            head_matches: true
        }));
        assert!(!keep_record(&KeepFacts {
            open: false,
            head_matches: true
        }));
        assert!(!keep_record(&KeepFacts {
            open: true,
            head_matches: false
        }));
        assert!(!keep_record(&KeepFacts {
            open: false,
            head_matches: false
        }));
        assert_eq!(
            keep_facts(Some("h"), "h"),
            KeepFacts {
                open: true,
                head_matches: true
            }
        );
        assert_eq!(
            keep_facts(Some("h"), "k"),
            KeepFacts {
                open: true,
                head_matches: false
            }
        );
        assert_eq!(
            keep_facts(None, "h"),
            KeepFacts {
                open: false,
                head_matches: false
            }
        );
    }

    /// The scheduler's records path runs through [`keep_facts`] and
    /// [`keep_record`]: a record is kept exactly when the choice keeps the
    /// facts the read derives of its head, and a kept record is the one
    /// that was passed in, of which only `seen` may be refreshed.
    #[test]
    fn decide_keeps_records_exactly_where_keep_record_keeps() {
        let rec = |head: &str| Record {
            head_sha: head.to_owned(),
            seen: Vec::new(),
            at: 100,
            since: Some(100),
            outcome: Outcome::Asked,
        };
        let mut input: Records = BTreeMap::new();
        input.insert(1, rec("h"));
        input.insert(2, rec("h"));
        input.insert(3, rec("h"));
        let pulls = vec![
            pull(1),
            Open {
                number: 2,
                head_sha: "moved".to_owned(),
                ..pull(2)
            },
        ];
        let decision = decide(&pulls, &input, &Line::default(), 200);
        for n in 1..=3u64 {
            let open_head = pulls
                .iter()
                .find(|p| p.number == n)
                .map(|p| p.head_sha.as_str());
            let want = input
                .get(&n)
                .is_some_and(|r| keep_record(&keep_facts(open_head, &r.head_sha)));
            assert_eq!(decision.records.contains_key(&n), want, "record {n}");
            if want {
                let kept = &decision.records[&n];
                let was = &input[&n];
                assert_eq!(kept.head_sha, was.head_sha);
                assert_eq!(kept.at, was.at);
                assert_eq!(kept.since, was.since);
                assert_eq!(kept.outcome, was.outcome);
            }
        }
    }

    /// The choice reads every flag of the overlap hold, and answers with
    /// the kind the law gives each shape.
    #[test]
    fn hold_choice_flips_on_each_plain_flag() {
        let meeting = || HoldFacts {
            compare: true,
            ordered: true,
            busy: Some(BusyFacts {
                body_read: true,
                closer_unread: false,
                theirs: true,
                all_files: true,
                shares: true,
            }),
        };
        assert_eq!(hold_choice(&meeting()), Some(HoldKind::Meets));
        let mut f = meeting();
        f.compare = false;
        assert_eq!(hold_choice(&f), None, "nothing to compare");
        let mut f = meeting();
        f.ordered = false;
        assert_eq!(hold_choice(&f), Some(HoldKind::NoOrder), "no start order");
        let mut f = meeting();
        f.busy.as_mut().unwrap().body_read = false;
        assert_eq!(hold_choice(&f), Some(HoldKind::Unread), "body unread");
        let mut f = meeting();
        f.busy.as_mut().unwrap().closer_unread = true;
        assert_eq!(hold_choice(&f), Some(HoldKind::Unread), "closer unread");
        let mut f = meeting();
        f.busy.as_mut().unwrap().theirs = false;
        assert_eq!(hold_choice(&f), None, "no paths to compare");
        let mut f = meeting();
        f.busy.as_mut().unwrap().all_files = false;
        assert_eq!(hold_choice(&f), Some(HoldKind::Unread), "files unread");
        let mut f = meeting();
        f.busy.as_mut().unwrap().shares = false;
        assert_eq!(hold_choice(&f), None, "no path shared");
        // The line under no busy question: the pull request's own read only.
        assert_eq!(
            hold_choice(&HoldFacts {
                compare: true,
                ordered: false,
                busy: None
            }),
            Some(HoldKind::NoOrder)
        );
        assert_eq!(
            hold_choice(&HoldFacts {
                compare: true,
                ordered: true,
                busy: None
            }),
            None
        );
        assert_eq!(
            hold_choice(&HoldFacts {
                compare: false,
                ordered: false,
                busy: None
            }),
            None
        );
    }

    /// `hold` walked by hand, from the same read [`busy_facts`] and the
    /// same choice [`hold_choice`] the scheduler calls.
    fn replay(p: &Open, pulls: &[Open], line: &Line) -> Option<By> {
        let ours = p.paths();
        let compare = !(ours.is_empty() && p.all_files);
        if hold_choice(&HoldFacts {
            compare,
            ordered: line.ordered,
            busy: None,
        })
        .is_some()
        {
            return Some(By::NoOrder);
        }
        if !compare {
            return None;
        }
        for b in line
            .busy
            .iter()
            .filter(|b| !p.closes.iter().any(|c| c.number == b.issue))
        {
            let (f, shared) = busy_facts(b, p, pulls);
            match hold_choice(&HoldFacts {
                compare,
                ordered: line.ordered,
                busy: Some(f),
            }) {
                None | Some(HoldKind::NoOrder) => continue,
                Some(HoldKind::Unread) => {
                    return Some(By::Unread {
                        issue: b.issue,
                        ordered: b.ordered,
                    });
                }
                Some(HoldKind::Meets) => {
                    return Some(By::Meets {
                        issue: b.issue,
                        ordered: b.ordered,
                        shared,
                    });
                }
            }
        }
        None
    }

    /// The scheduler's overlap path runs through [`busy_facts`] and
    /// [`hold_choice`]: on each shape of the line `hold` answers as the
    /// choice does, both on the facts the read derives for the same busy
    /// issue, and no shape of the law goes untested.
    #[test]
    fn hold_answers_hold_choice_on_the_same_facts() {
        let closer_not_read = || Open {
            number: 3,
            closes: vec![Closing {
                number: 7,
                open: true,
                marks: Vec::new(),
                labels: Default::default(),
                paths: Vec::new(),
                spec: true,
            }],
            all_files: false,
            ..pull(3)
        };
        let busy = |issue: u64, paths: Option<Vec<&str>>| Busy {
            issue,
            ordered: true,
            paths: paths.map(|v| v.iter().map(|p| (*p).to_owned()).collect()),
        };
        /// One shape of the question: `hold` and the replay from the same
        /// read and choice must both answer `want`.
        fn check_hold(what: &str, p: Open, extra: Vec<Open>, line: Line, want: Option<By>) {
            let mut pulls = vec![p.clone()];
            pulls.extend(extra);
            assert_eq!(hold(&p, &pulls, &line), want, "{what}");
            assert_eq!(replay(&p, &pulls, &line), want, "{what}");
        }
        check_hold(
            "the factory holds no start order",
            naming(1, "src/a"),
            Vec::new(),
            Line {
                busy: Vec::new(),
                ordered: false,
            },
            Some(By::NoOrder),
        );
        check_hold(
            "nothing to compare",
            pull(1),
            Vec::new(),
            Line {
                busy: vec![busy(7, Some(vec!["src/a"]))],
                ordered: true,
            },
            None,
        );
        check_hold(
            "the busy body was not read",
            naming(1, "src/a"),
            Vec::new(),
            Line {
                busy: vec![busy(7, None)],
                ordered: true,
            },
            Some(By::Unread {
                issue: 7,
                ordered: true,
            }),
        );
        check_hold(
            "the busy issue names no paths",
            naming(1, "src/a"),
            Vec::new(),
            Line {
                busy: vec![busy(7, Some(vec![]))],
                ordered: true,
            },
            None,
        );
        check_hold(
            "a closer's files were not read",
            naming(1, "src/a"),
            vec![closer_not_read()],
            Line {
                busy: vec![busy(7, Some(vec!["src/b"]))],
                ordered: true,
            },
            Some(By::Unread {
                issue: 7,
                ordered: true,
            }),
        );
        check_hold(
            "the sides meet",
            naming(1, "src/a"),
            Vec::new(),
            Line {
                busy: vec![busy(7, Some(vec!["src/a"]))],
                ordered: true,
            },
            Some(By::Meets {
                issue: 7,
                ordered: true,
                shared: vec!["src/a".to_owned()],
            }),
        );
        check_hold(
            "the sides do not meet",
            naming(1, "src/a"),
            Vec::new(),
            Line {
                busy: vec![busy(7, Some(vec!["src/z"]))],
                ordered: true,
            },
            None,
        );
        check_hold(
            "the pull request's files were not read",
            Open {
                all_files: false,
                ..naming(1, "src/a")
            },
            Vec::new(),
            Line {
                busy: vec![busy(7, Some(vec!["src/b"]))],
                ordered: true,
            },
            Some(By::Unread {
                issue: 7,
                ordered: true,
            }),
        );
    }
}
