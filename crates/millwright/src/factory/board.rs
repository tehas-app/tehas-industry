//! What the tehas adapter reads of the factory's repository: its stopped
//! issues, its ready ones, an issue's label changes and park comment, and
//! an epic's chain. Each is read on tehas's ports as the operator,
//! one pass of handles at a time (`crate::site::pass`), and made
//! into the verb's lines by `read`. No GitHub path, document or word is
//! here: the adapter alone knows GitHub.
//!
//! A read that cannot be whole fails, never a short list: past its bound a
//! list is `Unread(Cut)` and the verb says so.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use port_site::pass::Handles;
use tehas_ports::{
    At, Board, BoardAsk, Bound, ChangeFilter, ChangeStates, CodeHost, Depth, Filter, Got,
    HappenedKind, Item, Outcome, PortName, Report, Site, TicketKey, TicketState, Tickets, Unread,
    Window,
};

use super::read::{self, Found, Listed, Part};
use crate::facts::{APPROVE, NEEDS_PERSON};
use crate::site::{self, OPERATOR, Said};

/// The most stopped issues the sweep reads. 1.x took the first 50 and left
/// the rest out; past this the sweep fails.
pub const STOPS_MAX: NonZeroU32 = NonZeroU32::new(200).unwrap();

/// The most ready issues the sweep counts. 1.x counted the first 200 and
/// left the rest out; past this the sweep fails.
pub const READY_MAX: NonZeroU32 = NonZeroU32::new(1000).unwrap();

/// The newest marks put on an issue that a stop's time is looked for in,
/// as 1.x's twenty newest label events.
const MARKS_READ: NonZeroU32 = NonZeroU32::new(20).unwrap();

/// The most open changes that may close one issue. Past it the issue does
/// not read, and the read that asked fails.
const CLOSING_MAX: NonZeroU32 = NonZeroU32::new(20).unwrap();

/// The newest comments the chain reads an epic's or a part's marker in.
const EPIC_NOTES: NonZeroU32 = NonZeroU32::new(100).unwrap();
const PART_NOTES: NonZeroU32 = NonZeroU32::new(50).unwrap();

/// What a handle could not be made for, as a pass's answer.
fn no_handle<T>(o: Outcome) -> (Got<T>, Vec<Report>) {
    (Err(o), Vec::new())
}

/// A read that failed, in industry's words, naming its bound when it was
/// past it.
fn failed(what: &str, o: &Outcome, max: Option<NonZeroU32>) -> String {
    match (o, max) {
        (Outcome::Unread(Unread::Cut), Some(max)) => {
            format!("{what}: more than {max}, past the bound this read takes")
        }
        _ => site::failed(what, o),
    }
}

/// The open changes that close an item, up to [`CLOSING_MAX`].
fn closing() -> Option<(ChangeStates, Window)> {
    Some((ChangeStates::Open, Window::Whole(Bound::from(CLOSING_MAX))))
}

/// The `stopped` lines of the sweep: each open issue that carries the stop
/// mark, read whole up to [`STOPS_MAX`], with when the mark last went on,
/// less those an open change closes, which are in review. One issue that
/// does not read fails them all: a stop left out would read as none.
pub async fn stops(site: &Arc<dyn Site>, said: &Said) -> Result<Vec<String>, String> {
    let work = site::pass(site, said, |h: &Handles| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return no_handle(o),
        };
        let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
        ask.filter = Filter {
            carrying: vec![NEEDS_PERSON],
            ..Filter::default()
        };
        ask.history_by_kind = vec![(HappenedKind::Marked, Window::Last(MARKS_READ))];
        ask.changes = closing();
        let got = board.open_work(&ask, Bound::from(STOPS_MAX));
        (got, site::taken(PortName::Board, &mut *board))
    })
    .await
    .map_err(|o| failed("the stopped issues", &o, Some(STOPS_MAX)))?;
    let mut items = Vec::new();
    for (key, got) in work.items.into_items() {
        let item = got.map_err(|o| failed(&format!("#{}", read::key_text(&key)), &o, None))?;
        items.push(item);
    }
    Ok(read::stops(&items))
}

/// How many ready issues the dispatcher could start (`read::queued`): the
/// open issues that carry the approval, read whole up to [`READY_MAX`],
/// less those `held` names.
pub async fn queued(site: &Arc<dyn Site>, said: &Said, held: &[String]) -> Result<usize, String> {
    let ready = site::pass(site, said, |h: &Handles| {
        let mut t = match h.tickets(&OPERATOR) {
            Ok(t) => t,
            Err(o) => return no_handle(o),
        };
        let filter = Filter {
            open: Some(true),
            carrying: vec![APPROVE],
            ..Filter::default()
        };
        let got = t.list(&filter, Bound::from(READY_MAX));
        (got, site::taken(PortName::Tickets, &mut *t))
    })
    .await
    .map_err(|o| failed("the ready issues", &o, Some(READY_MAX)))?;
    Ok(read::queued(ready.items(), held))
}

/// What park-evidence reads of an issue.
#[derive(Debug, PartialEq, Eq)]
pub struct Park {
    /// The label changes a person made since the last run ended
    /// (`read::label_changes`).
    pub label_changes: Vec<String>,
    /// The newest park comment (`read::park_comment`).
    pub comment: String,
}

/// Issue `n`'s label changes since `end` and its park comment, from one
/// read of the issue: every comment, and every mark put on or taken off,
/// whole up to the ports' `ALL_MAX` each.
pub async fn park(
    site: &Arc<dyn Site>,
    said: &Said,
    n: u64,
    end: Option<At>,
) -> Result<Park, String> {
    let key = TicketKey::Number(NonZeroU64::new(n).ok_or_else(|| format!("#{n}: no issue"))?);
    let item = site::pass(site, said, move |h: &Handles| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return no_handle(o),
        };
        let mut ask = site::whole();
        let all = Window::Whole(tehas_ports::ALL_MAX);
        ask.history_by_kind = vec![(HappenedKind::Marked, all), (HappenedKind::Unmarked, all)];
        let got = board.work_item(&key, &ask);
        (got, site::taken(PortName::Board, &mut *board))
    })
    .await
    .map_err(|o| failed(&format!("#{n}"), &o, None))?;
    Ok(Park {
        label_changes: read::label_changes(&item.ticket.history.items, end, |m| site.mark_name(m)),
        comment: read::park_comment(&item.ticket_comments().items),
    })
}

/// The chain's lines so far, and the read that stopped it, if one did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub lines: Vec<String>,
    /// Which read failed (`epic`, `parts` or `blockers`) and why. The lines
    /// before it stand; none after it is printed.
    pub failed: Option<(&'static str, String)>,
}

/// Where the chain reads another repository: its own operator site.
pub type Sites<'a> = dyn Fn(&str) -> Result<Arc<dyn Site>, String> + 'a;

/// Epic `n`'s chain (`read::epic`, `read::part_line`, `read::head_line`):
/// the epic, then each part where it is, then the head. `site` is the
/// factory's repository `repo`; a part of another repository is read
/// through that repository's site from `sites`. A part that does not read
/// is named on its line; any other failure stops the chain.
pub async fn chain(
    site: &Arc<dyn Site>,
    said: &Said,
    sites: &Sites<'_>,
    repo: &str,
    n: u64,
) -> Chain {
    let mut chain = Chain::default();
    let Some(epic_key) = NonZeroU64::new(n).map(TicketKey::Number) else {
        chain.failed = Some(("epic", format!("#{n}: no issue")));
        return chain;
    };
    let own = repo.to_owned();
    let epic = site::pass(site, said, move |h: &Handles| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return no_handle(o),
        };
        let mut ask = BoardAsk::new(Depth::Last { notes: EPIC_NOTES });
        ask.history = Some(Window::Last(NonZeroU32::MIN));
        let got = board
            .work_item(&epic_key, &ask)
            .and_then(|item| read::epic(&item, &own, |text| h.read_names(text)));
        (got, site::taken(PortName::Board, &mut *board))
    })
    .await;
    let epic = match epic {
        Ok(epic) => epic,
        Err(o) => {
            chain.failed = Some(("epic", site::failed(&format!("#{n}"), &o)));
            return chain;
        }
    };
    chain.lines.push(format!("#{n} epic: {}", epic.title));
    chain.lines.push(epic.source_line());
    if epic.parts.is_empty() {
        return chain;
    }
    let mut own: Vec<u64> = Vec::new();
    let mut others: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for p in &epic.parts {
        match p {
            Listed::Number(Part { repo: None, number }) => own.push(*number),
            Listed::Number(Part {
                repo: Some(r),
                number,
            }) => others.entry(r.clone()).or_default().push(*number),
            Listed::Named { .. } => {}
        }
    }
    let mut here = match read_own(site, said, own).await {
        Ok(found) => found,
        Err(why) => {
            chain.failed = Some(("parts", why));
            return chain;
        }
    };
    let mut there: HashMap<(String, u64), Found> = HashMap::new();
    for (other, numbers) in others {
        let found = match sites(&other) {
            Ok(s) => read_elsewhere(&s, said, numbers).await,
            Err(why) => Err(format!("{other}: {why}")),
        };
        match found {
            Ok(found) => there.extend(found.into_iter().map(|(n, f)| ((other.clone(), n), f))),
            Err(why) => {
                chain.failed = Some(("parts", why));
                return chain;
            }
        }
    }
    let blockers = read::blockers(here.values());
    let closed = if blockers.is_empty() {
        BTreeSet::new()
    } else {
        match closed_of(site, said, blockers).await {
            Ok(c) => c,
            Err(why) => {
                chain.failed = Some(("blockers", why));
                return chain;
            }
        }
    };
    let mut lines = Vec::new();
    for p in &epic.parts {
        let found = match p {
            Listed::Number(Part { repo: None, number }) => here.remove(number),
            Listed::Number(Part {
                repo: Some(r),
                number,
            }) => there.remove(&(r.clone(), *number)),
            Listed::Named { open, .. } => Some(Found::Named { open: *open }),
        };
        let found = found.unwrap_or(Found::Nothing);
        lines.push(read::part_line(&p.name(), &found, repo, &closed));
    }
    let head = read::head_line(&lines);
    chain.lines.extend(lines);
    chain.lines.push(head);
    chain
}

/// The numbers `numbers` of the factory's repository, each an issue read
/// whole, a pull request, or nothing. A number nothing has is its own
/// answer; any other failure fails the read.
async fn read_own(
    site: &Arc<dyn Site>,
    said: &Said,
    numbers: Vec<u64>,
) -> Result<HashMap<u64, Found>, String> {
    if numbers.is_empty() {
        return Ok(HashMap::new());
    }
    site::pass(site, said, move |h: &Handles| {
        let (mut t, mut board, mut code) = match (
            h.tickets(&OPERATOR),
            h.board(&OPERATOR),
            h.code_host(&OPERATOR),
        ) {
            (Ok(t), Ok(b), Ok(c)) => (t, b, c),
            (Err(o), _, _) | (_, Err(o), _) | (_, _, Err(o)) => return no_handle(o),
        };
        let got = own_parts(&mut *t, &mut *board, &mut *code, &numbers);
        let mut reports = site::taken(PortName::Tickets, &mut *t);
        reports.extend(site::taken(PortName::Board, &mut *board));
        reports.extend(site::taken(PortName::CodeHost, &mut *code));
        (Ok(got), reports)
    })
    .await
    .map_err(|o| site::failed("the parts", &o))?
}

fn own_parts(
    t: &mut (dyn Tickets + Send),
    board: &mut (dyn Board + Send),
    code: &mut (dyn CodeHost + Send),
    numbers: &[u64],
) -> Result<HashMap<u64, Found>, String> {
    let mut found = HashMap::new();
    let mut changes = Vec::new();
    let mut ask = BoardAsk::new(Depth::Last { notes: PART_NOTES });
    ask.history = Some(Window::Last(NonZeroU32::MIN));
    ask.changes = closing();
    for (no, what) in t.what_are(&nonzero(numbers)) {
        let n = no.get();
        match what {
            Ok(Item::Ticket(key)) => match board.work_item(&key, &ask) {
                Ok(item) => {
                    found.insert(n, Found::Here(Box::new(item)));
                }
                Err(Outcome::NotFound) => {
                    found.insert(n, Found::Nothing);
                }
                Err(o) => return Err(site::failed(&format!("#{n}"), &o)),
            },
            Ok(Item::Change(c)) => changes.push(c),
            Err(Outcome::NotFound) => {
                found.insert(n, Found::Nothing);
            }
            Err(o) => return Err(site::failed(&format!("#{n}"), &o)),
        }
    }
    found.extend(changes_of(code, changes)?);
    Ok(found)
}

/// The pull requests `numbers`, each as the line cites it.
fn changes_of(
    code: &mut (dyn CodeHost + Send),
    numbers: Vec<tehas_ports::ChangeNo>,
) -> Result<Vec<(u64, Found)>, String> {
    let Some(bound) = u32::try_from(numbers.len()).ok().and_then(Bound::new) else {
        return Ok(Vec::new());
    };
    let filter = ChangeFilter {
        states: ChangeStates::All,
        numbers,
        ..ChangeFilter::default()
    };
    let read = code
        .changes(&filter, bound)
        .map_err(|o| site::failed("the pull requests", &o))?;
    Ok(read
        .into_items()
        .into_iter()
        .map(|c| {
            (
                c.no.get(),
                Found::Change {
                    state: c.state,
                    title: c.title,
                },
            )
        })
        .collect())
}

/// The numbers `numbers` of another repository: each an issue's digest, a
/// pull request, or nothing. When nothing answers a number, the repository
/// itself is asked for its marks: a repository this token cannot see
/// answers that as not found too, and then names every such number.
async fn read_elsewhere(
    site: &Arc<dyn Site>,
    said: &Said,
    numbers: Vec<u64>,
) -> Result<HashMap<u64, Found>, String> {
    site::pass(site, said, move |h: &Handles| {
        let (mut t, mut code) = match (h.tickets(&OPERATOR), h.code_host(&OPERATOR)) {
            (Ok(t), Ok(c)) => (t, c),
            (Err(o), _) | (_, Err(o)) => return no_handle(o),
        };
        let got = elsewhere_parts(&mut *t, &mut *code, &numbers);
        let mut reports = site::taken(PortName::Tickets, &mut *t);
        reports.extend(site::taken(PortName::CodeHost, &mut *code));
        (Ok(got), reports)
    })
    .await
    .map_err(|o| site::failed("the parts", &o))?
}

fn elsewhere_parts(
    t: &mut (dyn Tickets + Send),
    code: &mut (dyn CodeHost + Send),
    numbers: &[u64],
) -> Result<HashMap<u64, Found>, String> {
    let mut found = HashMap::new();
    let mut changes = Vec::new();
    let mut missing = Vec::new();
    for no in nonzero(numbers) {
        let n = no.get();
        match t.what_is(no) {
            Ok(Item::Ticket(key)) => {
                let digest = t.several(std::slice::from_ref(&key)).pop().map(|(_, d)| d);
                match digest {
                    Some(Ok(d)) => {
                        found.insert(n, Found::Elsewhere(Box::new(d)));
                    }
                    Some(Err(Outcome::NotFound)) | None => missing.push(n),
                    Some(Err(o)) => return Err(site::failed(&format!("#{n}"), &o)),
                }
            }
            Ok(Item::Change(c)) => changes.push(c),
            Err(Outcome::NotFound | Outcome::Forbidden) => missing.push(n),
            Err(o) => return Err(site::failed(&format!("#{n}"), &o)),
        }
    }
    found.extend(changes_of(code, changes)?);
    if !missing.is_empty() {
        let seen = match t.marks(Bound::from(NonZeroU32::MIN)) {
            Ok(_) | Err(Outcome::Unread(Unread::Cut)) => true,
            Err(Outcome::NotFound | Outcome::Forbidden) => false,
            Err(o) => return Err(site::failed("the repository", &o)),
        };
        let none = || {
            if seen {
                Found::Nothing
            } else {
                Found::NoRepository
            }
        };
        found.extend(missing.into_iter().map(|n| (n, none())));
    }
    Ok(found)
}

/// Which of `blockers`, numbers of the factory's repository, are closed or
/// merged. One nothing has is not closed: it holds, as it always has.
async fn closed_of(
    site: &Arc<dyn Site>,
    said: &Said,
    blockers: Vec<u64>,
) -> Result<BTreeSet<u64>, String> {
    site::pass(site, said, move |h: &Handles| {
        let (mut t, mut code) = match (h.tickets(&OPERATOR), h.code_host(&OPERATOR)) {
            (Ok(t), Ok(c)) => (t, c),
            (Err(o), _) | (_, Err(o)) => return no_handle(o),
        };
        let got = closed_blockers(&mut *t, &mut *code, &blockers);
        let mut reports = site::taken(PortName::Tickets, &mut *t);
        reports.extend(site::taken(PortName::CodeHost, &mut *code));
        (Ok(got), reports)
    })
    .await
    .map_err(|o| site::failed("the blockers", &o))?
}

fn closed_blockers(
    t: &mut (dyn Tickets + Send),
    code: &mut (dyn CodeHost + Send),
    blockers: &[u64],
) -> Result<BTreeSet<u64>, String> {
    let mut keys = Vec::new();
    let mut changes = Vec::new();
    for (no, what) in t.what_are(&nonzero(blockers)) {
        match what {
            Ok(Item::Ticket(key)) => keys.push(key),
            Ok(Item::Change(c)) => changes.push(c),
            Err(Outcome::NotFound) => {}
            Err(o) => return Err(site::failed(&format!("#{no}"), &o)),
        }
    }
    let mut closed = BTreeSet::new();
    if !keys.is_empty() {
        for (key, got) in t.several(&keys) {
            match got {
                Ok(d) if d.state != TicketState::Open => {
                    if let TicketKey::Number(n) = key {
                        closed.insert(n.get());
                    }
                }
                Ok(_) | Err(Outcome::NotFound) => {}
                Err(o) => {
                    return Err(site::failed(&format!("#{}", read::key_text(&key)), &o));
                }
            }
        }
    }
    for (n, f) in changes_of(code, changes)? {
        if let Found::Change { state, .. } = f
            && state != tehas_ports::ChangeState::Open
        {
            closed.insert(n);
        }
    }
    Ok(closed)
}

fn nonzero(numbers: &[u64]) -> Vec<NonZeroU64> {
    numbers.iter().filter_map(|n| NonZeroU64::new(*n)).collect()
}
