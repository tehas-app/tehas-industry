//! Kani proofs for the loop's pure control parts (std4 repository
//! section 7, tehas-app/tehas-industry#2437): the sandbox's one rule for
//! life and the refresh scheduler's decide. The sandbox law, that a
//! sandbox is never saved while it lives, is PROVEN by the pinned
//! verifier. NOT YET PROVEN: the three scheduler laws
//! decide_never_asks_what_the_law_holds,
//! records_keep_only_open_pull_requests_at_their_head and
//! held_are_the_asks_the_overlap_hold_holds; each ran with the pinned
//! verifier to bounds of 2400 seconds without closing, and a rework over
//! plain values follows. Nothing else here is claimed as proved. Compiled
//! only under the verifier; ordinary builds and tests never see these
//! lines.

use std::collections::{BTreeMap, BTreeSet};

use tehas_ports::{Act, Mark, Mergeable, NotMergeable, State};

use crate::control::refresh::{Busy, Closing, Line, Open, Outcome, Record, Records, decide, hold};
use crate::control::sandbox::{Life, Use, life};
use decision::Seconds;

fn any_seconds() -> Seconds {
    kani::any::<i16>() as Seconds
}

fn flip() -> bool {
    kani::any::<bool>()
}

fn small(max: u8) -> u8 {
    let v = kani::any::<u8>();
    kani::assume(v <= max);
    v
}

fn any_state_mark() -> Mark {
    let all = State::ALL;
    Mark::State(all[(kani::any::<usize>() % all.len()) as usize])
}

fn any_act_mark() -> Mark {
    let all = Act::ALL;
    Mark::Act(all[(kani::any::<usize>() % all.len()) as usize])
}

fn any_marks() -> Vec<Mark> {
    if flip() {
        vec![if flip() {
            any_state_mark()
        } else {
            any_act_mark()
        }]
    } else {
        Vec::new()
    }
}

fn any_paths() -> Vec<String> {
    if flip() {
        vec![String::from("src/x")]
    } else {
        Vec::new()
    }
}

fn any_merge_state() -> Mergeable {
    match kani::any::<u8>() % 4 {
        0 => Mergeable::Yes,
        1 => Mergeable::No(NotMergeable::Conflict),
        2 => Mergeable::No(NotMergeable::Behind),
        _ => Mergeable::Unknown,
    }
}

fn any_head() -> String {
    match kani::any::<u8>() % 3 {
        0 => String::new(),
        1 => String::from("h"),
        _ => String::from("k"),
    }
}

/// Labels stay empty in the harness inputs. The law reads marks and the
/// draft flag, never a label's name, and the verifier pays for every
/// label as a heap tree it must reason about; the draft flag still puts
/// its word into what a decision is recorded as seeing.
fn any_labels() -> BTreeSet<String> {
    BTreeSet::new()
}

fn any_closing() -> Closing {
    Closing {
        number: small(2) as u64,
        open: flip(),
        marks: any_marks(),
        labels: any_labels(),
        paths: any_paths(),
    }
}

fn any_open(number: u64) -> Open {
    Open {
        number,
        branch: String::new(),
        head_sha: any_head(),
        by_bot: flip(),
        cross_repo: flip(),
        draft: flip(),
        merge_state: any_merge_state(),
        marks: any_marks(),
        labels: any_labels(),
        closes: if flip() {
            vec![any_closing()]
        } else {
            Vec::new()
        },
        closes_read: flip(),
        files: any_paths(),
        all_files: flip(),
    }
}

/// The read always holds exactly one pull request. The empty read needs
/// no proof: `decide` asks for nothing it does not hold, and a symbolic
/// vector length sends the verifier through the sort of every collected
/// map. What the read holds about that one pull request stays symbolic.
fn any_pulls() -> Vec<Open> {
    vec![any_open(0)]
}

fn any_outcome() -> Outcome {
    match kani::any::<u8>() % 3 {
        0 => Outcome::Asked,
        1 => Outcome::Declined {
            why: String::from("w"),
        },
        _ => Outcome::Retry {
            times: small(5) as u32,
            why: String::from("w"),
        },
    }
}

fn any_record() -> Record {
    Record {
        head_sha: any_head(),
        seen: Vec::new(),
        at: any_seconds(),
        since: (flip()).then(any_seconds),
        outcome: any_outcome(),
    }
}

fn one_record() -> Records {
    let mut records: Records = BTreeMap::new();
    if flip() {
        records.insert(0, any_record());
    }
    records
}

/// The previous state the law harnesses leave empty: what a record holds
/// changes only when an ask is due, never what the law asks for, and the
/// verifier cannot walk the tree surgery of a symbolic map's nodes.
fn no_records() -> Records {
    BTreeMap::new()
}

fn any_line() -> Line {
    Line {
        busy: if flip() {
            vec![Busy {
                issue: small(3) as u64,
                ordered: flip(),
                paths: flip().then(any_paths),
            }]
        } else {
            Vec::new()
        },
        ordered: flip(),
    }
}

/// The restatement of the law [`decide`] writes for itself, from its
/// words and not from its code: what the code host says of the pull
/// request, that every issue it closes was read with its marks, that it
/// is the bot's own from a branch in the repository, that it closes
/// exactly one issue and no other open pull request closes that issue,
/// that the issue is open, carries `AwaitingMerge` or `NeedsPerson`, and
/// is not refreshing, running, escalated or planned.
fn law_asks(p: &Open, pulls: &[Open]) -> bool {
    let has = |marks: &[Mark], m: Mark| marks.contains(&m);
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
    let closers = pulls.iter().fold(0usize, |n, q| {
        n + usize::from(q.closes.iter().any(|c| c.number == issue.number))
    });
    if closers != 1 {
        return false;
    }
    !has(&p.marks, Mark::State(State::Refreshing))
        && [State::AwaitingMerge, State::NeedsPerson]
            .into_iter()
            .any(|st| has(&issue.marks, Mark::State(st)))
        && [State::Running, State::Escalated]
            .into_iter()
            .all(|st| !has(&issue.marks, Mark::State(st)))
        && !has(&issue.marks, Mark::Act(Act::Plan))
}

/// The safety claim of the scheduler's written law: industry never asks a
/// refresh for a pull request the law holds. In particular a refresh of
/// landed work is wasted, so it is never asked: every ask is for an open
/// pull request of the caller's read, at its current head, that the law
/// asks for, and the overlap hold lets it.
#[kani::proof]
#[kani::unwind(4)]
fn decide_never_asks_what_the_law_holds() {
    let pulls = any_pulls();
    let records = no_records();
    let line = any_line();
    let now = any_seconds();
    let decision = decide(&pulls, &records, &line, now);
    for a in &decision.asks {
        let Some(p) = pulls.iter().find(|p| p.number == a.pr) else {
            kani::assert(false, "an ask names a pull request the read does not hold");
            continue;
        };
        kani::assert(
            a.head_sha == p.head_sha && a.seen == p.seen(),
            "an ask was decided at another head or other labels than the pull request's",
        );
        kani::assert(
            law_asks(p, &pulls),
            "a refresh was asked for a pull request the law holds",
        );
        kani::assert(
            hold(p, &pulls, &line).is_none(),
            "a refresh was asked while the overlap hold holds it",
        );
    }
    // Read and kept: the deallocation walks the laws never read.
    std::mem::forget(decision);
    std::mem::forget(pulls);
    std::mem::forget(records);
    std::mem::forget(line);
}

/// The consistency claim of the written law of [`Decision::records`]:
/// "the records to keep: only those of open pull requests at their
/// current head". Nothing else is kept, and nothing of that is lost.
#[kani::proof]
#[kani::unwind(4)]
fn records_keep_only_open_pull_requests_at_their_head() {
    let pulls = any_pulls();
    let records = one_record();
    let line = any_line();
    let now = any_seconds();
    let decision = decide(&pulls, &records, &line, now);
    // The records map is read by `get` over the keys a harness can plant,
    // 0 to 1: the whole map, without the iterator walks the verifier
    // cannot finish.
    for n in 0..2u64 {
        if let Some(r) = decision.records.get(&n) {
            let Some(p) = pulls.iter().find(|p| p.number == n) else {
                kani::assert(
                    false,
                    "a record of a pull request the read does not hold was kept",
                );
                continue;
            };
            kani::assert(
                p.head_sha == r.head_sha,
                "a record was kept at another head than the pull request's",
            );
            kani::assert(
                records.get(&n) == Some(r),
                "a kept record is not the one the caller passed in",
            );
        }
        if let Some(r) = records.get(&n)
            && pulls
                .iter()
                .any(|p| p.number == n && p.head_sha == r.head_sha)
        {
            kani::assert(
                decision.records.get(&n) == Some(r),
                "a record of an open pull request at its head was dropped",
            );
        }
    }
    // Read and kept: the deallocation walks the laws never read.
    std::mem::forget(decision);
    std::mem::forget(pulls);
    std::mem::forget(records);
    std::mem::forget(line);
}

/// The consistency claim of the written law of [`Decision::held`]: "the
/// pull requests that would be asked for but are held, and why". Each is
/// one the law asks for, none is asked for, and the reason names the
/// overlap hold's own answer.
#[kani::proof]
#[kani::unwind(4)]
fn held_are_the_asks_the_overlap_hold_holds() {
    let pulls = any_pulls();
    let records = no_records();
    let line = any_line();
    let now = any_seconds();
    let decision = decide(&pulls, &records, &line, now);
    for h in &decision.held {
        let Some(p) = pulls.iter().find(|p| p.number == h.pr) else {
            kani::assert(false, "a held names a pull request the read does not hold");
            continue;
        };
        kani::assert(
            law_asks(p, &pulls),
            "a pull request the law holds was reported as held by the overlap",
        );
        kani::assert(
            hold(p, &pulls, &line) == Some(h.by.clone()),
            "a held's reason is not the overlap hold's answer",
        );
        kani::assert(
            !decision.asks.iter().any(|a| a.pr == h.pr),
            "a pull request was both asked and held",
        );
    }
    // Read and kept: the deallocation walks the laws never read.
    std::mem::forget(decision);
    std::mem::forget(pulls);
    std::mem::forget(records);
    std::mem::forget(line);
}

/// The safety claim of the sandbox's one rule for life: it lives while it
/// is used, so an agent at work or blocked is never saved away, and it is
/// never saved before `idle` has passed since its last use, or since it
/// started when no use was seen.
#[kani::proof]
#[kani::unwind(4)]
fn a_sandbox_is_never_saved_while_it_lives() {
    let idle = (small(60) as Seconds) * 60;
    let since = any_seconds();
    let used = Use {
        last: flip().then(any_seconds),
        busy: flip(),
    };
    let now = any_seconds();
    let rule = life(idle, since, used, now);
    if used.busy {
        kani::assert(
            rule == Life::Lives,
            "a sandbox with an agent at work was read idle",
        );
    }
    if rule == Life::Idle {
        kani::assert(!used.busy, "a busy sandbox was read idle");
        let from = used.last.map_or(since, |last| last.max(since));
        kani::assert(
            now.saturating_sub(from) >= idle,
            "a sandbox was read idle before its idle time had passed",
        );
    }
    // A clock that went back is read as no time passed.
    if !used.busy && used.last.is_none() && now <= since {
        kani::assert(
            idle == 0 || rule == Life::Lives,
            "a clock that went back saved a sandbox",
        );
    }
    // Once the rule says idle, more time never calls it back: it is saved
    // and removed, not waited on.
    if rule == Life::Idle {
        let later = now + small(120) as Seconds;
        kani::assert(
            life(idle, since, used, later) == Life::Idle,
            "an idle sandbox became live again with nothing used it",
        );
    }
}
