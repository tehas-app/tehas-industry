//! Kani proofs for the loop's pure control parts (std4 repository
//! section 7, tehas-app/tehas-industry#2437): the sandbox's one rule for
//! life and the refresh scheduler's three laws. The scheduler laws are
//! proved over plain arguments: the decision functions of `refresh` take
//! small values, booleans, a small count and a choice, and the proofs
//! reason about those values, not over the scheduler's maps, sets and
//! strings. Ordinary tests beside the decision functions pin that the
//! scheduler reads its heap into exactly these values and decides through
//! them. They prove the laws the two modules write beside themselves, and
//! nothing else. Compiled only under the verifier; ordinary builds and
//! tests never see these lines.

use crate::control::refresh::{
    AskFacts, BusyFacts, HoldFacts, HoldKind, KeepFacts, ask_choice, hold_choice, keep_record,
};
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

fn any_ask_facts() -> AskFacts {
    AskFacts {
        conflict: flip(),
        by_bot: flip(),
        cross_repo: flip(),
        head_empty: flip(),
        closes_read: flip(),
        one_close: flip(),
        issue_open: flip(),
        closers: small(3),
        pr_refreshing: flip(),
        issue_wanted: flip(),
        issue_blocked: flip(),
    }
}

fn any_busy_facts() -> BusyFacts {
    BusyFacts {
        body_read: flip(),
        closer_unread: flip(),
        theirs: flip(),
        all_files: flip(),
        shares: flip(),
    }
}

fn any_hold_facts() -> HoldFacts {
    HoldFacts {
        compare: flip(),
        ordered: flip(),
        busy: flip().then(any_busy_facts),
    }
}

fn any_keep_facts() -> KeepFacts {
    KeepFacts {
        open: flip(),
        head_matches: flip(),
    }
}

/// The restatement of the scheduler's written law, from its words and not
/// from its code, over the plain values [`ask_choice`] takes: a refresh is
/// asked for a pull request when the code host says it conflicts, it is
/// the bot's own from a branch in the repository, its head is there, every
/// issue it closes was read with its marks, it closes exactly one issue
/// and no other open pull request closes that issue, that issue is open
/// and awaits merge or a person, no refresh works on the pull request, and
/// the issue does not run, is escalated or is planned.
fn law_asks_plain(f: &AskFacts) -> bool {
    let host_says_conflict = f.conflict;
    let the_bot_s_own_in_the_repository = f.by_bot && !f.cross_repo;
    let head_is_there = !f.head_empty;
    let marks_are_read = f.closes_read;
    let one_issue_and_no_other_closer = f.one_close && f.closers == 1;
    let issue_open_and_awaiting = f.issue_open && f.issue_wanted && !f.issue_blocked;
    let no_refresh_works_on_it = !f.pr_refreshing;
    host_says_conflict
        && the_bot_s_own_in_the_repository
        && head_is_there
        && marks_are_read
        && one_issue_and_no_other_closer
        && issue_open_and_awaiting
        && no_refresh_works_on_it
}

/// The safety claim of the scheduler's written law, over plain arguments:
/// whatever [`ask_choice`] and [`hold_choice`] together let through is what
/// the law, restated beside this proof, asks for, and what the law holds
/// is never let through. It reasons about the eleven plain values of
/// [`AskFacts`] (ten booleans and the closers count to three) and the
/// seven booleans of [`HoldFacts`], with one busy question at a time and
/// no heap at all. What the scheduler reads of its marks, maps and strings
/// is exactly these values, and its ask path really calls these two
/// choices: the ordinary tests
/// `decide_asks_exactly_where_ask_choice_allows`,
/// `ask_choice_flips_on_each_plain_flag` and
/// `hold_answers_hold_choice_on_the_same_facts` pin that.
#[kani::proof]
#[kani::unwind(4)]
fn decide_never_asks_what_the_law_holds() {
    let f = any_ask_facts();
    let h = any_hold_facts();
    let asked = ask_choice(&f) && hold_choice(&h).is_none();
    if asked {
        kani::assert(
            law_asks_plain(&f),
            "a refresh was asked for a pull request the law holds",
        );
    }
    kani::assert(
        ask_choice(&f) == law_asks_plain(&f),
        "the ask choice is not the written law: it asks, or holds, what the law does not",
    );
}

/// The consistency claim of the written law of the decision's records:
/// "the records to keep: only those of open pull requests at their current
/// head", over plain arguments. The keeping is [`keep_record`] on the two
/// booleans of [`KeepFacts`]: kept exactly when the read holds the
/// record's pull request and holds it at the record's head, and nothing
/// else is kept. What the scheduler reads of a record's head string and
/// its map of open pull requests is exactly these two flags, and its
/// records path really calls this choice: the ordinary tests
/// `decide_keeps_records_exactly_where_keep_record_keeps` and
/// `keep_record_flips_on_each_plain_flag` pin that.
#[kani::proof]
#[kani::unwind(4)]
fn records_keep_only_open_pull_requests_at_their_head() {
    let f = any_keep_facts();
    let kept = keep_record(&f);
    kani::assert(
        !kept || (f.open && f.head_matches),
        "a record was kept of a pull request the read does not hold, or at another head than the pull request's",
    );
    kani::assert(
        f.open && f.head_matches || !kept,
        "a record of an open pull request at its head was dropped",
    );
}

/// The consistency claim of the written law of the decision's held list:
/// "the pull requests that would be asked for but are held, and why", over
/// plain arguments. Of what [`ask_choice`] would ask, [`hold_choice`]
/// makes each pull request held or asked, never both and never neither,
/// and the kind the hold gives is the answer its own flags warrant: the
/// start order blamed only when it stands open, unread only of a side
/// really unread, and a meeting only of paths the flags say share. What
/// the scheduler reads of its path vectors and closer pull requests is
/// exactly these flags, and its overlap path really calls this choice: the
/// ordinary tests `hold_answers_hold_choice_on_the_same_facts` and
/// `hold_choice_flips_on_each_plain_flag` pin that.
#[kani::proof]
#[kani::unwind(4)]
fn held_are_the_asks_the_overlap_hold_holds() {
    let f = any_ask_facts();
    let h = any_hold_facts();
    let would_ask = ask_choice(&f);
    let held = would_ask && hold_choice(&h).is_some();
    let asked = would_ask && hold_choice(&h).is_none();
    kani::assert(!(held && asked), "a pull request was both asked and held");
    if would_ask {
        kani::assert(
            held || asked,
            "an ask the overlap hold holds was neither asked nor held",
        );
    }
    match hold_choice(&h) {
        None => {
            if h.compare {
                kani::assert(
                    h.ordered,
                    "a pass although the factory holds no start order",
                );
                if let Some(b) = h.busy
                    && b.body_read
                    && !b.closer_unread
                    && b.theirs
                    && b.all_files
                {
                    kani::assert(!b.shares, "a pass although the paths meet");
                }
            }
        }
        Some(HoldKind::NoOrder) => kani::assert(
            h.compare && !h.ordered,
            "the start order was blamed although it stands or nothing was to compare",
        ),
        Some(HoldKind::Unread) => kani::assert(
            h.compare
                && h.ordered
                && h.busy
                    .is_some_and(|b| !b.body_read || b.closer_unread || (b.theirs && !b.all_files)),
            "a hold called unread a side that was read",
        ),
        Some(HoldKind::Meets) => kani::assert(
            h.compare
                && h.ordered
                && h.busy.is_some_and(|b| {
                    b.body_read && !b.closer_unread && b.theirs && b.all_files && b.shares
                }),
            "a hold said the paths meet although the flags say they do not",
        ),
    }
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
