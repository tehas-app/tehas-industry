//! What somebody who is not signed in gets of a factory with a public
//! repository, and nothing else makes it: of the status, of what millwright
//! did, of the token use and of the milestones.
//!
//! Each function here writes down what they get, value by value. A field that
//! is new does not compile until it is named here, or is left out of the JSON
//! ones, so that somebody has said that anybody may read it. Two kinds of
//! value are not for anybody:
//!
//! - the name or the login of a person. A person's local work is told as one
//!   sum, whose person is [`SOMEBODY`];
//! - a sentence that a person or an agent wrote, and the text of an error, as
//!   an address or a path can stand in either. In its place are words of the
//!   workshop's own, which say as much as the kind of the thing does.
//!
//! What industry reads from the repository itself, as the title of an issue or
//! of a milestone, is public there and is here too.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use queue::line::{Counts, Holds, Queue, Record, Shift, Slots};
use serde::Serialize;
use wire::alerts;
use workshop_sync::Act;
use workshop_sync::milestones::{
    BumpRead, Buttons, INDUSTRY, Kind, Pending, Row as Issue, Shown, View, public,
};

use crate::ui::spent::{self, LiveLine, Seconds};

use super::auth;
use super::readable::{Readable, Reader};
use super::seen::Row;

/// The person of the sum of people's local work: no name can be written so.
const SOMEBODY: &str = "*";

/// Whether an answer is for somebody the workshop knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    /// A signed-in person, or whoever comes to a workshop with no sign-in.
    Somebody,
    Nobody,
}

impl To {
    /// What is of no one factory. Who has each of theirs as anybody does has this so too.
    pub(super) fn of(who: &Reader) -> To {
        match who.may.whole() || (who.login.is_some() && !who.may.all_as_anybody()) {
            true => To::Somebody,
            false => To::Nobody,
        }
    }

    /// The same for the person of a call, who may read those of `may`.
    pub(crate) fn now(person: Option<&auth::Person>, may: &Readable, f: &str) -> To {
        match person.is_some() && !may.as_anybody(f) {
            true => To::Somebody,
            false => To::Nobody,
        }
    }

    /// What is of the factory `f`: a person is somebody there by their own right alone.
    pub(super) fn by_right(who: &Reader, f: &str) -> To {
        match who.may.whole() || (who.login.is_some() && !who.may.as_anybody(f)) {
            true => To::Somebody,
            false => To::Nobody,
        }
    }

    /// A live line for them.
    pub(super) fn live(self, line: LiveLine) -> LiveLine {
        match self {
            To::Somebody => line,
            To::Nobody => live(&line),
        }
    }

    /// The Milestones view as its pass read it last, or why there is none: no
    /// pass has ended yet, or it did not read.
    pub(super) fn milestones(self, read: Option<&Result<View, String>>) -> Milestones<'_> {
        match (self, read) {
            (To::Somebody, Some(Ok(view))) => Milestones::View(Drawn::Whole(view)),
            (To::Somebody, Some(Err(why))) => Milestones::Error(why.clone()),
            (To::Somebody, None) => Milestones::Error(super::not_read_yet()),
            (To::Nobody, Some(Ok(view))) => Milestones::View(Drawn::Short(Box::new(short(view)))),
            (To::Nobody, _) => Milestones::Error(NO_VIEW.to_owned()),
        }
    }
}

/// Said before the first read and after one that failed, as it is true of both.
const NO_VIEW: &str = "There are no milestones to show now. They are read every few minutes.";

/// The status, of the factories that are in it.
pub(super) fn status(v: wire::View) -> wire::View {
    wire::View {
        api: v.api,
        at: v.at,
        pools: v.pools.into_iter().map(pool).collect(),
        liveness: v.liveness.into_iter().map(part).collect(),
        alerts: Vec::new(),
        features: v.features,
        lines: v.lines.into_iter().map(line).collect(),
        disk: None,
        skill_repos: Vec::new(),
        view_lists: Vec::new(),
        events: Vec::new(),
        apis: Default::default(),
        annexes: v.annexes.into_iter().map(annex).collect(),
    }
}

/// The same status for somebody, with what is of the factories that they have as anybody
/// does, by `anybodys`, as anybody has it.
pub(super) fn status_in_part(mut v: wire::View, anybodys: impl Fn(&str) -> bool) -> wire::View {
    fn each<T>(all: &mut Vec<T>, is: impl Fn(&T) -> bool, short: fn(T) -> T) {
        let old = std::mem::take(all).into_iter();
        all.extend(old.map(|one| if is(&one) { short(one) } else { one }));
    }
    for pool in &mut v.pools {
        each(&mut pool.factories, |f| anybodys(&f.name), factory);
    }
    let of = |f: &Option<String>| f.as_deref().is_some_and(&anybodys);
    each(&mut v.liveness, |p| of(&p.factory), part);
    each(&mut v.lines, |l| anybodys(&l.factory), line);
    let some = |a: &wire::Annex| a.factories.iter().any(|f| anybodys(f));
    each(&mut v.annexes, some, annex);
    v
}

fn pool(p: wire::Pool) -> wire::Pool {
    wire::Pool {
        name: p.name,
        ceiling: p.ceiling,
        max_wait: p.max_wait,
        factories: p.factories.into_iter().map(factory).collect(),
    }
}

fn factory(f: wire::Factory) -> wire::Factory {
    wire::Factory {
        name: f.name,
        priority: f.priority,
        tag: f.tag,
        installed: f.installed,
        running: f.running,
        cycles: f.cycles,
        plan: f.plan,
        // One of the loop's own words, `decision::Why`.
        why: f.why,
        held: f.held,
        passed_over: f.passed_over,
        waiting: f.waiting,
        stuck: f.stuck,
        stuck_for: f.stuck_for,
        blockers: Vec::new(),
        problem: f.problem.map(|_| "It has a problem.".to_owned()),
        limit_at: f.limit_at,
        hold: None,
        analytics: None,
        versions: None,
        alerts: f.alerts.into_iter().map(alert).collect(),
        refreshes: Default::default(),
        adapter: Default::default(),
    }
}

fn alert(a: alerts::Alert) -> alerts::Alert {
    let text = match a.kind {
        alerts::Kind::Paused => "It takes no new work.",
        alerts::Kind::Frozen => "Issues wait, and no cycle has started or ended for a while.",
        alerts::Kind::HeldByOne => "One issue holds up the others.",
        alerts::Kind::Liveness => "A part of industry that it needs is failing.",
    };
    alerts::Alert {
        kind: a.kind,
        since: a.since,
        text: text.to_owned(),
        link: String::new(),
    }
}

fn part(p: wire::Part) -> wire::Part {
    wire::Part {
        name: p.name,
        factory: p.factory,
        failing_since: p.failing_since,
        why: p.why.map(|_| "it did not pass its check".to_owned()),
    }
}

fn line(l: wire::Line) -> wire::Line {
    wire::Line {
        factory: l.factory,
        record: l.record.map(record),
        problem: l.problem.map(|_| "no record".to_owned()),
    }
}

/// Numbers, times and two short words of industry's own: a day, and what ended
/// a shift.
fn record(r: Record) -> Record {
    Record {
        factory: r.factory,
        at: r.at,
        fresh_for: r.fresh_for,
        queue: r.queue.map(|q| Queue {
            read_at: q.read_at,
            slots: Slots {
                lanes: q.slots.lanes,
                allowed: q.slots.allowed,
                busy: q.slots.busy,
                busy_unsure: q.slots.busy_unsure,
            },
            counts: Counts {
                can_start: q.counts.can_start,
                needs_approval: q.counts.needs_approval,
                waits: q.counts.waits,
                stuck: q.counts.stuck,
                running: q.counts.running,
                held: q.counts.held,
                in_review: q.counts.in_review,
            },
            oldest_approval: q.oldest_approval,
        }),
        shift: r.shift.map(|s| Shift {
            started: s.started,
            minutes: s.minutes,
            start_context: s.start_context,
            peak: s.peak,
            last_end: s.last_end,
        }),
        holds: r.holds.map(|h| Holds {
            day: h.day,
            count: h.count,
        }),
    }
}

fn annex(a: wire::Annex) -> wire::Annex {
    wire::Annex {
        name: a.name,
        factories: a.factories,
        release: a.release,
        reachable: a.reachable,
        view_list_at: a.view_list_at,
        fault: a.fault.map(|_| "the last ask of it failed".to_owned()),
        plugins: Vec::new(),
        plugins_fault: None,
        door_fault: None,
    }
}

/// One thing millwright did. The verb is the agent's own word too.
pub(super) fn act(a: Act) -> Act {
    Act {
        seq: a.seq,
        at: a.at,
        factory: a.factory,
        issue: a.issue,
        verb: "changed".to_owned(),
        detail: String::new(),
    }
}

fn live(line: &LiveLine) -> LiveLine {
    LiveLine {
        at: line.at.clone(),
        live_at: line.live_at.clone(),
        in_flight: line.in_flight.as_deref().map(rows),
        seconds: line.seconds.as_ref().map(|s| Seconds {
            end: s.end.clone(),
            rows: rows(&s.rows),
        }),
    }
}

/// `rows`, those of people's local work added up for each time, factory, pool
/// and model.
pub(super) fn rows<R: Row>(rows: &[R]) -> Vec<R> {
    added(rows.iter().map(|r| r.by(person(r.person()))))
}

fn person(name: &str) -> &'static str {
    match name {
        "" | spent::NO_PERSON => spent::NO_PERSON,
        _ => SOMEBODY,
    }
}

/// `rows`, those that are alike but for their numbers added up into the first
/// of them.
pub(super) fn added<R: Row>(rows: impl IntoIterator<Item = R>) -> Vec<R> {
    let mut out: Vec<R> = Vec::new();
    let mut at = HashMap::new();
    for row in rows {
        match at.entry(row.key()) {
            Entry::Vacant(e) => {
                e.insert(out.len());
                out.push(row);
            }
            Entry::Occupied(e) => out[*e.get()].add(&row),
        }
    }
    out
}

/// What the Milestones page reads: the view, or why there is none.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Milestones<'a> {
    View(Drawn<'a>),
    Error(String),
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Drawn<'a> {
    Whole(&'a View),
    Short(Box<Short<'a>>),
}

/// The Milestones view, as its page reads it. Its releases and its issues are
/// those of the Releases view ([`public`]), which names their fields.
#[derive(Serialize)]
pub(super) struct Short<'a> {
    repo: String,
    latest: Option<String>,
    own_releases: bool,
    hand: bool,
    current: Option<Shown>,
    next: Option<Shown>,
    later: Vec<Shown>,
    backlog: Option<Shown>,
    target: Option<String>,
    epics: Vec<Issue>,
    patch_holds: Vec<Issue>,
    pending: Option<Waits<'a>>,
    buttons: Buttons,
    bump: Option<Bump<'a>>,
}

#[derive(Serialize)]
struct Waits<'a> {
    version: &'a str,
    kind: Kind,
    pull: u64,
    /// There and empty where a person pressed it: the page reads it.
    pressed_by: &'static str,
    pressed_at: i64,
    holds: &'a [u64],
    url: Option<&'a str>,
    auto: bool,
}

#[derive(Serialize)]
struct Bump<'a> {
    number: u64,
    open: bool,
    mergeable: Option<bool>,
    mergeable_state: Option<&'a str>,
}

fn short(v: &View) -> Short<'_> {
    let View {
        repo,
        latest,
        own_releases,
        hand,
        current,
        next,
        later,
        backlog,
        target,
        epics,
        patch_holds,
        // These three are written down here.
        pending: _,
        buttons: _,
        bump: _,
        dropped: _,
        left_out: _,
    } = public(v);
    Short {
        repo,
        latest,
        own_releases,
        hand,
        current,
        next,
        later,
        backlog,
        target,
        epics,
        patch_holds,
        pending: v.pending.as_ref().map(waits),
        buttons: Buttons {
            patch: v.buttons.patch.clone(),
            minor: v.buttons.minor.clone(),
        },
        bump: v.bump.as_ref().map(bump),
    }
}

fn waits(p: &Pending) -> Waits<'_> {
    Waits {
        version: &p.version,
        kind: p.kind,
        pull: p.pull,
        pressed_by: if p.auto { INDUSTRY } else { "" },
        pressed_at: p.pressed_at,
        holds: &p.holds,
        url: p.url.as_deref(),
        auto: p.auto,
    }
}

fn bump(b: &BumpRead) -> Bump<'_> {
    Bump {
        number: b.number,
        open: b.open,
        mergeable: b.mergeable,
        mergeable_state: b.mergeable_state.as_deref(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever has no account reads the count of cycles with its doubt, or without one.
    #[test]
    fn a_count_that_is_not_sure_is_told_so_to_nobody_too() {
        for busy_unsure in [false, true] {
            let given = Record {
                factory: "acme-web".to_owned(),
                at: 1000,
                fresh_for: 600,
                queue: Some(Queue {
                    read_at: 970,
                    slots: Slots {
                        lanes: 4,
                        allowed: Some(3),
                        busy: 2,
                        busy_unsure,
                    },
                    counts: Counts::default(),
                    oldest_approval: None,
                }),
                shift: None,
                holds: None,
            };
            assert_eq!(record(given.clone()), given);
        }
    }
}
