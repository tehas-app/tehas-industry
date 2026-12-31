//! GitHub's own fields on a managed factory's tickets, read and written as
//! the factory's account through tehas's ports (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own fields"; I4 slice
//! 18): the ticket's kind and its "blocked by" links. What each ticket
//! should carry is `queue::fields`, which is pure; this module reads the
//! sync's answer (`Board::open_work`, with each ticket's newest kind and
//! link events) into its inputs and writes its changes with `set_kind`,
//! `wait_on` and `stop_waiting`.
//!
//! Only a real dependency becomes a link (spec, "Relationships"): what a
//! blocked marker names. An epic's order only ranks. A link the App wrote
//! that no marker names any more is retracted; a person's link, or one whose
//! author the read did not see, stands.
//!
//! No Priority field: the start order (`tehas order set`) is the one signal
//! of order the factory gets (#822, #1001). A Priority a person sets is theirs and is not read here.
//!
//! No assignee: GitHub takes no App's bot account as one, and the owner
//! chose to assign nobody (#430). Labels stay tehas's; nothing here writes
//! one.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use port_site::{callers::WORKSHOP_SYNC, pass::blocking};
use queue::{Changes, Fields, FieldsLink, FieldsPart as Part, Options, Place, Refused};
use queue::{State, View};
use tehas_ports::{
    Account, AccountKind, Happened, Item, Kind, OpenWork, Outcome, Ref, TicketKey, WorkItem,
};

use crate::open_work::{self, QUEUE_ACTOR, QueueSite};

/// What the project offers: the kinds a ticket may be given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Org {
    pub options: Options,
    /// Each kind by its name.
    pub types: BTreeMap<String, Kind>,
}

/// A kind's name as the site gives it; None for one this copy does not
/// know.
pub fn kind_name(k: &Kind) -> Option<String> {
    Some(match k {
        Kind::Feature => "Feature".to_owned(),
        Kind::Bug => "Bug".to_owned(),
        Kind::Task => "Task".to_owned(),
        Kind::Epic => "Epic".to_owned(),
        Kind::Other(name) => name.as_str().to_owned(),
        _ => return None,
    })
}

/// The project's kinds, as `Tickets::kinds` lists them.
pub fn org(kinds: &[Kind]) -> Org {
    let types: BTreeMap<String, Kind> = kinds
        .iter()
        .filter_map(|k| Some((kind_name(k)?, k.clone())))
        .collect();
    Org {
        options: Options {
            types: types.keys().cloned().collect(),
        },
        types,
    }
}

/// Whether an event's actor is a person: an account that is neither the
/// factory's own nor another program's. An actor the read does not name
/// counts as a person, so what they set is kept (AGENTS.md rule 2).
fn by_person(by: Option<&Account>) -> bool {
    by.is_none_or(|a| !matches!(a.kind, AccountKind::Ours | AccountKind::Bot))
}

/// Who made the newest event of `item` that added a link to `blocker`. None
/// when the read saw no such event, or the event names nobody.
pub(crate) fn newest_link(item: &WorkItem, blocker: u64) -> Option<&Account> {
    item.ticket
        .history
        .items
        .iter()
        .rfind(|e| match &e.what {
            Happened::BlockerAdded(Ref::Here(on)) => item_number(on) == Some(blocker),
            _ => false,
        })
        .and_then(|e| e.by.as_ref())
}

/// Whether the App added the link to `blocker` ([`newest_link`]): the
/// factory's own account (`AccountKind::Ours`), which the site tells by the
/// account's type and id; the login decides nothing. None seen, or no id
/// known to the site, is not the App's: the link is a person's (AGENTS.md
/// rule 2).
fn added_by_app(item: &WorkItem, blocker: u64) -> bool {
    newest_link(item, blocker).is_some_and(|by| by.kind == AccountKind::Ours)
}

fn item_number(on: &Item) -> Option<u64> {
    match on {
        Item::Ticket(key) => open_work::number_of(key),
        Item::Change(no) => Some(no.get()),
    }
}

/// A ticket's fields as GitHub has them now, from the sync's read of
/// `repo`. A link the factory's own account added is the App's.
pub fn now(item: &WorkItem, repo: &str) -> Fields {
    let issue_type = item.ticket.digest.kind.as_ref().and_then(kind_name);
    let newest_kind = item
        .ticket
        .history
        .items
        .iter()
        .rfind(|e| matches!(e.what, Happened::Kind(_)));
    Fields {
        type_by_person: match newest_kind {
            Some(e) => by_person(e.by.as_ref()),
            None => issue_type.is_some(),
        },
        issue_type,
        blocked_by: links(item, repo),
    }
}

/// The links of `item` to tickets of `repo`, as
/// `queue::link_numbers` reads them, each with whether its blocker
/// is open and whether the App added it.
fn links(item: &WorkItem, repo: &str) -> Vec<FieldsLink> {
    let read = open_work::links_of(item, repo);
    let open: BTreeSet<u64> = read
        .iter()
        .filter(|l| l.open == Some(true))
        .filter_map(|l| l.number)
        .collect();
    queue::link_numbers(&read, repo)
        .into_iter()
        .map(|number| FieldsLink {
            number,
            open: open.contains(&number),
            by_app: added_by_app(item, number),
        })
        .collect()
}

/// What the blocked markers of `item` name: a list, or None when one of
/// its markers does not read (`queue::named`), or when the read
/// gave a full window of its notes, since an older one it did not see may
/// name a blocker.
pub fn named(item: &WorkItem) -> Option<Vec<u64>> {
    let notes = item.ticket_comments();
    if notes.more || notes.items.len() >= open_work::COMMENTS_READ {
        return None;
    }
    let texts = notes.items.iter().map(|c| c.markers.as_slice());
    queue::named(texts.chain(std::iter::once(item.ticket.markers.as_slice())))
}

/// Where `n` stands for its fields: what the queue's `view` says of it, and
/// what its markers name ([`named`]). It waits only on what the queue reads
/// as holding it: the tickets its blocked marker names and those it is
/// linked to. The parts of an epic before it are not among them: an epic's
/// order only ranks.
pub fn place(n: u64, view: &View, named: Option<Vec<u64>>) -> Place {
    if view.epics.contains_key(&n) {
        return Place {
            is_epic: true,
            waits_on: Vec::new(),
            named,
        };
    }
    let waits_on = match view.state(n) {
        Some(State::Waits(on)) => on.clone(),
        _ => Vec::new(),
    };
    Place {
        is_epic: false,
        waits_on,
        named,
    }
}

/// One ticket's changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub issue: u64,
    pub changes: Changes,
}

pub(crate) fn numbered(items: &[WorkItem]) -> BTreeMap<u64, &WorkItem> {
    items
        .iter()
        .filter_map(|i| Some((open_work::number_of(&i.ticket.digest.key)?, i)))
        .collect()
}

/// What to write to the open `items` (the sync's read of `repo`) so each
/// carries the fields the queue gives it. A link to a ticket the read did
/// not see is not written. A write whose only change is a link refused for
/// a cycle is kept, so the caller can say it. Pure: the reads are the
/// caller's.
pub fn plan(items: &[WorkItem], repo: &str, view: &View, org: &Org) -> Vec<Write> {
    let seen = numbered(items);
    // Each ticket the queue knows, with where it stands and what it has. A
    // ticket the queue has no place for is not the factory's to type or link.
    let known: Vec<(u64, &WorkItem, Place, Fields)> = seen
        .iter()
        .filter_map(|(&n, i)| {
            if view.state(n).is_none() && !view.epics.contains_key(&n) {
                return None;
            }
            Some((n, *i, place(n, view, named(i)), now(i, repo)))
        })
        .collect();
    // The links as they will stand once the App's own are retracted, so an
    // add is checked against the graph it joins.
    let mut g = queue::Graph::default();
    for (&n, i) in &seen {
        for b in queue::link_numbers(&open_work::links_of(i, repo), repo) {
            g.add(n, b);
        }
    }
    for (n, _, place, now) in &known {
        for b in queue::retract(place, now) {
            g.remove(*n, b);
        }
    }
    known
        .into_iter()
        .filter_map(|(n, i, place, now)| {
            let mut changes = queue::fields(
                n,
                &i.ticket.digest.title,
                &place,
                &now,
                &org.options,
                &mut g,
            );
            changes.add_blocked_by.retain(|b| seen.contains_key(b));
            changes.remove_blocked_by.retain(|b| seen.contains_key(b));
            (!changes.is_empty() || !changes.cycles.is_empty())
                .then_some(Write { issue: n, changes })
        })
        .collect()
}

/// What [`Refused`] holds of a write to `issue` (the sync's read of `repo`),
/// and of the link's `blocker` when it is one: their titles, when each last
/// changed and the links each has. A refused write is tried again once any
/// of it changes.
pub fn seen(issue: &WorkItem, blocker: Option<&WorkItem>, repo: &str) -> String {
    let one = |i: &WorkItem| {
        format!(
            "{} {} {:?} {:?}",
            open_work::number_of(&i.ticket.digest.key).unwrap_or(0),
            i.ticket.digest.updated.secs(),
            i.ticket.digest.title,
            queue::link_numbers(&open_work::links_of(i, repo), repo),
        )
    };
    std::iter::once(issue)
        .chain(blocker)
        .map(one)
        .collect::<Vec<_>>()
        .join("\n")
}

/// [`seen`] of the write `part` to `issue`; None when the read did not see
/// one of its tickets.
fn seen_of(
    by_number: &BTreeMap<u64, &WorkItem>,
    issue: u64,
    part: Part,
    repo: &str,
) -> Option<String> {
    let blocker = match part {
        Part::Type => None,
        Part::Add(b) | Part::Remove(b) => Some(*by_number.get(&b)?),
    };
    Some(seen(by_number.get(&issue)?, blocker, repo))
}

/// `plan` without the writes `refused` holds at `now`, and without a ticket
/// left with nothing to do, so a refused write costs none of the budget
/// again. `items` are what the plan was made from. Pure.
pub fn held_back(
    plan: Vec<Write>,
    items: &[WorkItem],
    repo: &str,
    refused: &Refused,
    now: i64,
) -> Vec<Write> {
    let by_number = numbered(items);
    plan.into_iter()
        .filter_map(|mut w| {
            let free = |part: Part| {
                seen_of(&by_number, w.issue, part, repo)
                    .is_none_or(|s| !refused.holds(w.issue, part, &s, now))
            };
            let c = &mut w.changes;
            c.issue_type = c.issue_type.take().filter(|_| free(Part::Type));
            c.add_blocked_by.retain(|b| free(Part::Add(*b)));
            c.remove_blocked_by.retain(|b| free(Part::Remove(*b)));
            (!w.changes.is_empty()).then_some(w)
        })
        .collect()
}

/// What one pass of the fields did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The tickets something was written to.
    pub written: Vec<u64>,
    /// The links that were taken back, by ticket and blocker. What was read
    /// before the pass has them still.
    pub taken: BTreeSet<(u64, u64)>,
    /// A line for each write GitHub refused that was not held as refused
    /// already, and for each link not written because it would close a
    /// cycle that was not said already, to be logged once.
    pub refused: Vec<String>,
}

/// What ended a pass before its last write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub why: String,
    /// [`Report::taken`] of the pass until then, as far as it is known.
    pub taken: BTreeSet<(u64, u64)>,
    /// [`Report::refused`] of the pass until then: what is held now is said
    /// now, since the next pass says it no more.
    pub refused: Vec<String>,
}

/// The line that says a link of `cycle[0]` to `cycle[1]` was not written:
/// the cycle it would close, so a person sees which edge to cut.
pub fn cycle_line(cycle: &[u64]) -> String {
    let path: Vec<String> = cycle.iter().map(|n| format!("#{n}")).collect();
    match cycle {
        [issue, blocker, ..] => format!(
            "#{issue} is not linked as blocked by #{blocker}: that would close the cycle {}; a person cuts one of its links",
            path.join(" waits on ")
        ),
        _ => format!("a link would close the cycle {}", path.join(" waits on ")),
    }
}

/// The writes [`write`] makes for `w`.
pub fn cost(w: &Write, org: &Org) -> usize {
    let typed = w
        .changes
        .issue_type
        .as_ref()
        .is_some_and(|t| org.types.contains_key(t));
    usize::from(typed) + w.changes.add_blocked_by.len() + w.changes.remove_blocked_by.len()
}

/// Reads the project's kinds, and writes what `plan` says of `work`,
/// the sync's answer, as the factory's account. `view` is what the queue's
/// sync just saw of it. A write GitHub refuses for good, a type or a link
/// put on or taken back, is kept in `refused`, one factory's, and not tried
/// again while none of its tickets changes; the pass goes on past it. Any
/// other failure stops the pass; what was written stays, and the next pass
/// sees it. A link that would close a cycle is
/// not written, and is said once while the cycle stands. `now` is seconds
/// since the epoch.
pub async fn keep(
    q: &QueueSite,
    work: &OpenWork,
    repo: &str,
    view: &View,
    refused: &mut Refused,
    now: i64,
) -> Result<Report, Stopped> {
    let kinds = blocking(&q.site, WORKSHOP_SYNC, |h| {
        Ok(h.tickets(&QUEUE_ACTOR)?.kinds()?.into_items())
    })
    .await
    .map_err(|o| Stopped {
        why: open_work::outcome_says("the ticket kinds' read", &o),
        taken: BTreeSet::new(),
        refused: Vec::new(),
    })?;
    let org = org(&kinds);
    let (items, _) = open_work::split_work(work);
    let mut report = Report::default();
    let planned = plan(&items, repo, view, &org);
    let cycles: Vec<Vec<u64>> = planned
        .iter()
        .flat_map(|w| w.changes.cycles.iter().cloned())
        .collect();
    report
        .refused
        .extend(refused.cycles(&cycles).iter().map(|c| cycle_line(c)));
    refused.forget(
        |issue, part| {
            planned
                .iter()
                .any(|w| w.issue == issue && w.changes.has(part))
        },
        now,
    );
    // A few at a time: the App's rate limit is shared by every factory, and
    // a project newly managed would type and link all its tickets at once.
    // The next pass reads the fields again and writes more.
    let writes = queue::first(
        held_back(planned, &items, repo, refused, now),
        |w| cost(w, &org),
        queue::WRITES_PER_PASS,
    );
    let types = org.types.clone();
    let done = blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let mut out = Vec::new();
        let mut w = h.ticket_writes(&QUEUE_ACTOR)?;
        for write in writes {
            let wrote = apply(&mut *w, &types, &write);
            let stop = wrote.failed.is_some();
            out.push((write, wrote));
            if stop {
                break;
            }
        }
        Ok(out)
    })
    .await;
    let done = match done {
        Ok(done) => done,
        Err(o) => {
            return Err(Stopped {
                why: open_work::outcome_says("the ticket fields' writes", &o),
                taken: report.taken,
                refused: report.refused,
            });
        }
    };
    let by_number = numbered(&items);
    for (w, wrote) in done {
        let n = w.issue;
        for (part, hold) in wrote.refused {
            let s = seen_of(&by_number, n, part, repo).unwrap_or_default();
            if refused.refused(n, part, s, now, hold) {
                report.refused.push(refused_line(n, part));
            }
        }
        if wrote.any {
            report.written.push(n);
        }
        report.taken.extend(wrote.taken.iter().map(|on| (n, *on)));
        if let Some(o) = wrote.failed {
            return Err(Stopped {
                why: open_work::outcome_says(&format!("the fields of #{n}"), &o),
                taken: report.taken,
                refused: report.refused,
            });
        }
    }
    Ok(report)
}

/// The line that says GitHub refused the write `part` of `#n`.
fn refused_line(n: u64, part: Part) -> String {
    match part {
        Part::Type => {
            format!(
                "The code host refused the type of #{n}; tried again when #{n} changes, or within a day"
            )
        }
        Part::Add(b) => format!(
            "The code host refused the link of #{n} to #{b}; tried again when #{n} or #{b} changes, or within a day"
        ),
        Part::Remove(b) => format!(
            "The code host refused to take back industry's link that says #{n} waits on #{b}; a person can remove it on #{n}, and it is tried again when #{n} or #{b} changes, or within a day"
        ),
    }
}

/// What [`apply`] did of one write.
#[derive(Default)]
struct Wrote {
    any: bool,
    /// The blockers whose link was taken back.
    taken: Vec<u64>,
    /// The writes GitHub refused for good, each with how long it is held.
    refused: Vec<(Part, i64)>,
    /// What stopped the write, which stops the pass.
    failed: Option<Outcome>,
}

/// How long this one write is held when `o` refuses it for good, so trying
/// it again changes nothing and the writes after it may still go: a refusal,
/// a write this account may not make, or a conflict with what is there. None
/// for all else: a spent budget, a lost sign-in, an outage and an answer that
/// does not read.
fn for_good(o: &Outcome) -> Option<i64> {
    match o {
        Outcome::Forbidden => Some(queue::FORBIDDEN_HOLD_SECS),
        Outcome::Refused(_) | Outcome::Conflict(_) | Outcome::NotFound => {
            Some(queue::REFUSED_HOLD_SECS)
        }
        _ => None,
    }
}

fn ticket(n: u64) -> Option<TicketKey> {
    NonZeroU64::new(n).map(TicketKey::Number)
}

/// Writes `w` with `writes`: its kind, the links to add and those to take
/// back. A write refused for good is noted and the rest goes on; anything
/// else stops it.
fn apply(
    writes: &mut dyn tehas_ports::TicketWrites,
    types: &BTreeMap<String, Kind>,
    w: &Write,
) -> Wrote {
    let mut out = Wrote::default();
    let Some(key) = ticket(w.issue) else {
        return out;
    };
    let c = &w.changes;
    let kind = c.issue_type.as_ref().and_then(|t| types.get(t));
    let parts = kind
        .map(|_| Part::Type)
        .into_iter()
        .chain(c.add_blocked_by.iter().map(|b| Part::Add(*b)))
        .chain(c.remove_blocked_by.iter().map(|b| Part::Remove(*b)));
    for part in parts {
        let did = match part {
            Part::Type => writes.set_kind(&key, kind),
            Part::Add(b) | Part::Remove(b) => {
                let Some(on) = ticket(b).map(Item::Ticket) else {
                    continue;
                };
                match part {
                    Part::Remove(_) => writes.stop_waiting(&key, &on),
                    _ => writes.wait_on(&key, &on),
                }
            }
        };
        match did {
            Ok(()) => {
                out.any = true;
                if let Part::Remove(b) = part {
                    out.taken.push(b);
                }
            }
            Err(o) => match for_good(&o) {
                Some(hold) => out.refused.push((part, hold)),
                None => {
                    out.failed = Some(o);
                    return out;
                }
            },
        }
    }
    out
}
