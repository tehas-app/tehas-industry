//! The queue rule (spec `docs/specs/2026-10-29-millwright-chat.md`): the
//! order one factory's ready issues should start in, which the workshop sends
//! with `tehas order set`.
//!
//! Pure functions (AGENTS.md rule 4). The caller reads the factory and
//! GitHub, and applies the changes. The only label this decides is `epic`
//! (see `epic`).
//!
//! `awaiting` lists what waits for a person's approval, in start order.
//!
//! `milestone` names and numbers a managed factory's releases (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Milestones").
//!
//! `ticket` is a managed factory's one state per ticket and what each action
//! on it changes (spec `docs/specs/2026-11-05-ticket-state.md`).
//!
//! `line` is the per-pass record of one factory's line, and its table.
//!
//! `epic` says which issue's title marks it an epic, and when industry
//! writes the `epic` label. Epics live here, not in the factory.
//!
//! `blocked` is the one reading of a `tehas:blocked` marker: what holds a
//! ticket and what an epic's comments name as its parts.
//!
//! `fields` puts GitHub's own fields in step on a managed factory's tickets
//! (spec `docs/specs/2026-11-05-ticket-state.md`).
//!
//! `graph` holds the hard edges between issues, says when one more would
//! close a cycle, and who waits on whom through others.
//!
//! `plan` says what frees a queue that those edges hold for good: the links
//! to take back, the one question about each cycle, and what waits on a
//! person.
//!
//! `release` keeps the three releases of a factory whose milestones
//! industry keeps: current, next and the backlog, Auto release, the refill
//! of an empty next, and the roll after a minor release (spec
//! `docs/specs/2026-11-12-release-target.md`). Obeya plans with the same
//! three.
//!
//! `report` says why a queue stands still: the issues that something else
//! than an edge holds, each with why, and the report on a plan, with its
//! text.
//!
//! `paths` reads the paths an issue says it changes. `rank` holds an
//! issue whose paths meet running work or an issue ranked ahead of it: the
//! overlap hold lives here, in industry, and not in the factory.
//!
//! `login` says whether two GitHub logins are one account.
//!
//! `stall` learns which issues the dispatcher keeps refusing, so `rank`
//! leaves them out until tehas says why it does not start one.
//!
//! `check` says whether a report that the workshop left still counts, and the
//! exit code of a command that prints it.
//!
//! `told` keeps which lines of the report were said, so that each dead end is
//! said once while it stands.

/// A const text with each `{label::NAME}` replaced, when it is built, by
/// the label of that const of [`ticket`]: a usage, a question or a
/// model's prompt names a label and the word stays in `ticket.rs`.
///
/// ```
/// assert_eq!(queue::fill!("apply `{label::READY}`"), "apply `tehas:ready`");
/// ```
///
/// A placeholder that names no label stops the build:
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label::NOT_A_LABEL}");
/// ```
///
/// So does one written another way, in any case:
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label:READY}");
/// ```
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{Label::READY}");
/// ```
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label::READY");
/// ```
#[macro_export]
macro_rules! fill {
    ($text:expr) => {{
        const TEXT: &str = $text;
        const LEN: usize = $crate::ticket::filled_len(TEXT);
        const BYTES: [u8; LEN] = $crate::ticket::filled::<LEN>(TEXT);
        match ::core::str::from_utf8(&BYTES) {
            Ok(s) => s,
            Err(_) => panic!("a filled text is not UTF-8"),
        }
    }};
}

mod awaiting;
mod blocked;
mod budget;
mod check;
mod epic;
mod fields;
mod graph;
pub mod line;
pub mod login;
pub mod milestone;
mod order;
mod paths;
mod pick;
mod plan;
mod pull;
pub mod release;
mod report;
mod stall;
pub mod ticket;
mod told;

pub use awaiting::awaiting;
pub use blocked::{
    Held, Link as BlockedLink, Linked, Links, Note, Reads, Says, held_by, last_marker,
    link_numbers, links, marker, named,
};
pub use budget::{
    Asked, FIELDS_EVERY_SECS, SYNC_FLOOR_SECS, WRITES_PER_PASS, first, may_write, sync_wait,
};
pub use check::{OLDEST_REPORT, checked, code, counts, report_file};
pub use epic::{Read, titled, to_label};
pub use fields::{
    Changes, FORBIDDEN_HOLD_SECS, Fields, Link as FieldsLink, Options, Part as FieldsPart, Place,
    REFUSED_HOLD_SECS, Refused, fields, hard, retract, type_of,
};
pub use graph::{By, Core, Graph, Hard, Holds, MOST, TooMany, would_cycle};
pub use order::{Move, apply, describe, held_back, keep, put_back, reconcile, settle};
pub use paths::{has_spec, meets, path, paths, shared};
pub use pick::{
    Epic, Item, Order, Overlap, Picked, Pin, Standing, State, Unnamed, View, over, pick, places,
    rank,
};
pub use plan::{Ask, Pair, Plan, Root, Until, Why, plan};
pub use pull::{Mark, STATE_LABELS, STATE_MARKS, bare, issue_of, mark, mark_of, wanted, wanted_of};
pub use report::{
    At, Behind, Circle, Hold, Limit, Report, Verdict, behind, held_without_edge, person_at, report,
    started, text,
};
pub use stall::{Decided, SYNCS, Said, Seen, Stall, Stalls};
pub use told::Told;

/// `repo` as its owner and name, each only letters, digits and `-_.`, so
/// either can go into a URL path as it is.
pub fn split_repo(repo: &str) -> Result<(&str, &str), String> {
    match repo.split_once('/') {
        Some((owner, name)) if repo_part(owner) && repo_part(name) => Ok((owner, name)),
        _ => Err(format!("{repo:?} is not owner/name")),
    }
}

/// Whether `s` can be one half of `owner/name`, or an app's slug.
fn repo_part(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Seconds since the epoch of a GitHub time, `YYYY-MM-DDTHH:MM:SSZ`.
pub fn epoch_of(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from the civil date, by Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

// The rate limit's words, and the loop that says a hold or an outage once:
// kept here so a reader of a held budget names it without reaching the
// adapter. The adapter's own copy goes when the crate does.

/// What a spent budget's words say after the code host's name.
macro_rules! spent_words {
    () => {
        "rate limit for this app is spent"
    };
}
/// What an outage's words say after the code host's name.
macro_rules! unreachable_words {
    () => {
        "could not be reached"
    };
}

/// The words every reason of a held request starts with.
const SPENT: &str = concat!("GitHub's ", spent_words!());
/// The line a loop logs once a hold it said has ended.
pub const RENEWED: &str = "GitHub's rate limit for this app is renewed; reads go out again";
/// The words a reason holds when GitHub could not be reached in time
/// (`Outcome::Unavailable`: an outage, a timeout), which a caller writes
/// and a [`Notice`] reads as a passing failure.
pub const UNREACHABLE: &str = concat!("GitHub ", unreachable_words!());

/// What a [`Notice`] says when a pass works after an outage it said.
pub const WORKS_AGAIN: &str = "it works again";

/// The reason of a request held until `until`, seconds since the epoch,
/// with the code host named by `host_s`, its possessive ("GitHub's", or
/// "the code host's" for a reader whose words never name the product).
pub fn spent_named(host_s: &str, until: i64) -> String {
    format!("{host_s} {} until {}", spent_words!(), clock(until))
}

/// The time of day of `at`, seconds since the epoch: "12:04 UTC".
fn clock(at: i64) -> String {
    let day = at.rem_euclid(86_400);
    format!("{:02}:{:02} UTC", day / 3600, (day % 3600) / 60)
}

/// `UNREACHABLE`'s words with the code host named by `host` ("GitHub", or
/// "the code host" for a reader whose words never name the product).
pub fn unreachable_named(host: &str) -> String {
    format!("{host} {}", unreachable_words!())
}

/// Whether `reason` is, or holds, the reason of a held request.
pub fn is_spent(reason: &str) -> bool {
    reason.contains(SPENT)
}

/// What a loop that reads GitHub over and over logs of a hold or an
/// outage: each once when it starts and once when it ends, not on every
/// pass, so a code host that times out or holds the App's requests for an
/// hour makes one line, and one more when it answers again. An outage is
/// said again when its words change. Any other failure (a credential
/// GitHub no longer takes, a refusal, a project not found) is one an
/// operator must act on, so it is said on every pass, as in 1.x.
#[derive(Debug, Default)]
pub struct Notice {
    said: Option<Spoke>,
}

/// What a [`Notice`] last said and swallows a repeat of.
#[derive(Debug, PartialEq, Eq)]
enum Spoke {
    /// A hold of the App's requests (a spent budget), whatever its time.
    Hold,
    /// An outage or a timeout, by its reason.
    Outage(String),
}

impl Notice {
    /// The line to log for a pass that failed with `why`, if any: none when
    /// the last line said a hold, for any time, or the same outage.
    pub fn failed(&mut self, why: &str) -> Option<String> {
        let now = if is_spent(why) {
            Spoke::Hold
        } else if why.contains(UNREACHABLE) {
            Spoke::Outage(why.to_owned())
        } else {
            self.said = None;
            return Some(why.to_owned());
        };
        if self.said.as_ref() == Some(&now) {
            return None;
        }
        self.said = Some(now);
        Some(why.to_owned())
    }

    /// The line to log for a pass that worked: [`RENEWED`] after a hold
    /// this notice said, [`WORKS_AGAIN`] after an outage.
    pub fn worked(&mut self) -> Option<&'static str> {
        match self.said.take()? {
            Spoke::Hold => Some(RENEWED),
            Spoke::Outage(_) => Some(WORKS_AGAIN),
        }
    }
}
