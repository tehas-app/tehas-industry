//! Why a factory's queue stands still (#1410), from what one sync read. It
//! turns the sync's answer and the queue's view into the hard edges of the
//! open tickets, and gives them to [`queue::report`].
//!
//! It reads the same tickets as the fields pass and by the same rules
//! ([`crate::plan`]), so what the report says is taken back is what that
//! pass takes back. It asks the code host nothing, and [`keep`] alone writes.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use queue::{By, Hard, Held, Limit, Pair, State, View};
use tehas_ports::{AccountKind, Act, Mark, State as MarkState, WorkItem};

use crate::fields::{self, newest_link};
use crate::open_work;

/// What one sync read, and what the passes before it left.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    /// The sync's answer, as the fields pass reads it.
    pub work: &'a [WorkItem],
    /// The factory's repository, `owner/name`.
    pub repo: &'a str,
    pub view: &'a View,
    /// Whether the next fields pass takes links back: industry manages the
    /// factory's tickets, and the last pass did not fail.
    pub takes_back: bool,
    /// The links that the pass after this read has taken back already, by issue
    /// and blocker: `work` has them, and they hold nothing any more.
    pub taken: &'a BTreeSet<(u64, u64)>,
    /// What [`counted`] gave.
    pub counted: &'a BTreeMap<u64, Vec<u64>>,
    /// The links that the code host refused to take back, by issue and
    /// blocker.
    pub stays: &'a BTreeSet<(u64, u64)>,
    /// Whether the factory is paused, by its status; none where that does not say.
    pub paused: Option<bool>,
    /// What the factory says holds its starts ([`hold`]).
    pub hold: Option<&'a queue::Hold>,
    /// The issues that the overlap hold keeps out of the start order.
    pub overlaps: &'a BTreeMap<u64, queue::Overlap>,
}

/// The most characters of the factory's line on its hold. tehas cuts it there too.
const HOLD_TEXT: usize = 400;

/// The hold of the factory's status as the report says it. None where its reason is
/// no plain word.
pub fn hold(said: factory_api::Hold) -> Option<queue::Hold> {
    let factory_api::Hold { why, text } = said;
    let plain = |c: char| c.is_ascii_lowercase() || c == '-';
    let is_word = !why.is_empty() && why.len() <= 40 && why.chars().all(plain);
    is_word.then(|| queue::Hold {
        text: bounded::quoted(&bounded::cut(&text, HOLD_TEXT)),
        why,
    })
}

/// What the marker that holds each of the `open` tickets names, for those
/// marked as blocked whose counted marker reads. `markers` are the accounts
/// whose marker tehas counts.
pub fn counted(
    open: &BTreeMap<u64, WorkItem>,
    markers: &BTreeSet<String>,
) -> BTreeMap<u64, Vec<u64>> {
    open.iter()
        .filter(|(_, i)| i.ticket.digest.marks.contains(&Mark::Act(Act::Block)))
        .filter_map(|(&n, i)| {
            match queue::held_by(&open_work::notes(i), &i.ticket.markers, markers) {
                Held::On(on) => Some((n, on)),
                Held::Unreadable | Held::Unnamed(_) => None,
            }
        })
        .collect()
}

/// The tickets of `work` that carry the question label.
pub fn questions(work: &[WorkItem]) -> BTreeSet<u64> {
    work.iter()
        .filter(|i| {
            let marks = &i.ticket.digest.marks;
            marks.contains(&Mark::State(MarkState::Question))
        })
        .filter_map(open_work::number)
        .collect()
}

/// The hard edges of every open ticket that the view knows, whatever its
/// state: [`queue::plan`] leaves out those of one that has started. An epic
/// has only the links that the next pass takes back, since it waits on
/// nothing.
pub fn edges(s: &Seen<'_>) -> Vec<Hard> {
    let seen = fields::numbered(s.work);
    // The fields pass leaves a link to a ticket that did not read.
    let goes = |from, on| s.takes_back && !s.stays.contains(&(from, on)) && seen.contains_key(&on);
    let mut edges = Vec::new();
    for t in s.read() {
        if t.place.is_epic {
            let left = t
                .retracted
                .iter()
                .filter(|on| !s.taken.contains(&(t.n, **on)));
            let gone = left.filter(|on| goes(t.n, **on));
            edges.extend(gone.map(|&on| Hard {
                from: t.n,
                on,
                by: By::AppLink,
            }));
            continue;
        }
        let counted = s.counted.get(&t.n).map_or(&[][..], Vec::as_slice);
        let hard = queue::hard(t.n, &t.place, &t.now, counted);
        let taken = |e: &Hard| e.by == By::AppLink && s.taken.contains(&(e.from, e.on));
        edges.extend(hard.into_iter().filter(|e| !taken(e)).map(|e| Hard {
            by: match e.by {
                By::AppLink if !goes(e.from, e.on) => By::AppLinkStays,
                By::UnknownLink if by_a_person(t.item, e.on) => By::PersonLink,
                by => by,
            },
            ..e
        }));
    }
    s.view.follow_epics(edges)
}

/// The report on `factory`, whose queue was read at `read_at`.
pub fn report(factory: &str, read_at: i64, s: &Seen<'_>) -> queue::Report {
    let held = queue::held_without_edge(s.view, &questions(s.work));
    let plan = queue::plan(&edges(s), &held, &queue::started(s.view));
    let over = plan.as_ref().err().copied();
    let unread = s.view.unread.keys().copied().collect();
    let plan = plan.map_err(|many| many.to_string());
    let mut report = queue::report(factory, read_at, &unread, plan);
    // A refused link that is gone by now is not said.
    report.stays = s
        .read()
        .iter()
        .flat_map(|t| t.retracted.iter().map(|&on| Pair { from: t.n, on }))
        .filter(|p| s.stays.contains(&(p.from, p.on)))
        .collect();
    // What the factory said and what waits for a path are read with the graph:
    // where it was not read (`not_read`), they are null and empty, as
    // api/queue-check.schema.json says.
    if report.not_read.is_none() {
        report.paused = s.paused;
        report.hold = s.hold.cloned();
        report.behind = queue::behind(s.overlaps);
    }
    report.limit = Limit {
        plan: over,
        places: queue::over(s.view),
    };
    report
}

/// Keeps `report` for another program, as its factory's last one, in
/// [`queue::report_file`] under the workshop's `state`.
pub fn keep(state: &Path, report: &queue::Report) -> io::Result<()> {
    let path = state.join(queue::report_file(&report.factory));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(report).map_err(io::Error::other)?;
    settings::write_atomic(&path, format!("{text}\n").as_bytes(), 0o600)
}

/// One open ticket that the view knows, as the fields pass reads it.
struct Ticket<'a> {
    n: u64,
    item: &'a WorkItem,
    place: queue::Place,
    now: queue::Fields,
    /// The App's links that no marker names any more.
    retracted: Vec<u64>,
}

impl<'a> Seen<'a> {
    fn read(&self) -> Vec<Ticket<'a>> {
        fields::numbered(self.work)
            .into_iter()
            .filter(|(n, _)| self.view.state(*n).is_some() || self.view.epics.contains_key(n))
            .map(|(n, item)| {
                let mut place = fields::place(n, self.view, fields::named(item));
                if !place.is_epic {
                    place.waits_on = self.waits_on(n);
                }
                let now = fields::now(item, self.repo);
                let retracted = queue::retract(&place, &now);
                Ticket {
                    n,
                    item,
                    place,
                    now,
                    retracted,
                }
            })
            .collect()
    }

    /// What `n` waits on by any of its copies: a part of two epics can stand
    /// in both, and [`View::state`] sees one.
    fn waits_on(&self, n: u64) -> Vec<u64> {
        let parts = self.view.epics.values().flat_map(|e| &e.parts);
        let copies = parts.chain(self.view.loose.values());
        let on: BTreeSet<u64> = copies
            .filter(|i| i.issue == n)
            .filter_map(|i| match &i.state {
                State::Waits(on) => Some(on),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        on.into_iter().collect()
    }
}

/// Whether the newest event that added the link to `blocker` names an
/// account that is known as a person's.
fn by_a_person(item: &WorkItem, blocker: u64) -> bool {
    newest_link(item, blocker).is_some_and(|by| by.kind == AccountKind::Person)
}
