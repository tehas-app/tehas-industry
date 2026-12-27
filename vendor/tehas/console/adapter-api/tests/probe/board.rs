//! The probe host's `board` resource: each method of the world's, asked
//! of the site's board handle. Where the host lies with `Lie::Board`, its
//! `open` answers that outcome in place of the site's board: with
//! `refused(unsupported)` it is the probe that leaves the board to the
//! host, whose `Join` answers over the other handles.

use std::num::NonZeroU64;

use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{
    At, Blueprint, Board, BoardAsk, ChangeAsk, ChangeItem, Got, Happened, HappenedKind, Item,
    TargetId, TicketDigest, TicketKey, WorkItem,
};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::tickets::bound;
use super::{arg, got, twice, twice_whole, Ctx, HeldBoard, Host, Lie};

/// A list inside an item of the board's answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// A work item's notes.
    Notes,
    /// The comments of each of a work item's blueprints.
    Comments,
    /// A work item's ticket's history.
    History,
    /// A work item's changes.
    Changes,
    /// A change item's files.
    Files,
    /// A change item's siblings.
    Siblings,
    /// A change item's activity.
    Activity,
    /// A change item's closing blueprints.
    Closing,
}

/// How the served board answers one item past what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// The list answers each item the site gives twice.
    Twice(List),
    /// The list answers that more wait past it.
    More(List),
    /// The ticket's history holds one more event, of a kind the ask names
    /// no window for: its first event again, retitled, or marked where
    /// the ask names a window of retitles.
    Stray,
    /// The list answers where the ask named none: the closing blueprints
    /// of a change item, where the ask did not ask for them.
    Unasked(List),
}

const TWICE: Lie = Lie::Twice;

/// A `Took` list past what was asked, as `over` says of `list`.
fn took<T: Clone>(over: Over, list: List, t: &mut tehas_ports::Took<T>) {
    match over {
        Over::Twice(l) if l == list => t.items = twice(&TWICE, std::mem::take(&mut t.items)),
        Over::More(l) if l == list => t.more = true,
        _ => {}
    }
}

/// The board lies the host holds: each item it lies on, how, and whether
/// that item must fail to read.
fn board_lies(lie: &Lie) -> Vec<(&Item, Option<Over>, bool)> {
    match lie {
        Lie::Item(item, over) => vec![(item, Some(*over), false)],
        Lie::Broken(item, over) => vec![(item, *over, true)],
        Lie::Two(a, b) => {
            let mut lies = board_lies(a);
            lies.extend(board_lies(b));
            lies
        }
        _ => Vec::new(),
    }
}

/// The digest link that breaks `WebLink`'s rule: an item carrying it does
/// not read, and answers `unread` of `malformed` where no window cuts it.
const BROKEN: &str = "not a link";

/// Whether the lie answers this ticket of a per item read unreadably.
fn broken_ticket(lie: &Lie, key: &TicketKey) -> bool {
    board_lies(lie)
        .into_iter()
        .any(|(item, _, broken)| broken && matches!(item, Item::Ticket(k) if k == key))
}

/// The wire keys of the tickets the lie answers unreadably.
fn broken_keys(lie: &Lie) -> Vec<w::TicketKey> {
    board_lies(lie)
        .into_iter()
        .filter(|(_, _, broken)| *broken)
        .filter_map(|(item, _, _)| match item {
            Item::Ticket(k) => Some(to::ticket_key(k)),
            _ => None,
        })
        .collect()
}

/// The numbers of the changes the lie answers unreadably.
fn broken_changes(lie: &Lie) -> Vec<String> {
    board_lies(lie)
        .into_iter()
        .filter(|(_, _, broken)| *broken)
        .filter_map(|(item, _, _)| match item {
            Item::Change(no) => Some(no.get().to_string()),
            _ => None,
        })
        .collect()
}

/// The items of a per item read whose keys the lie breaks.
fn break_tickets(lie: &Lie, items: &mut [(w::TicketKey, Result<w::WorkItem, w::Outcome>)]) {
    let keys = broken_keys(lie);
    for (k, item) in items {
        if let Ok(i) = item {
            if keys.iter().any(|key| key == k) {
                i.ticket.digest.link = BROKEN.to_string();
            }
        }
    }
}

/// A work item as the lie of `lie` answers the item of `key`, asked `ask`.
fn work_item(lie: &Lie, key: &TicketKey, ask: &BoardAsk, mut i: WorkItem) -> WorkItem {
    for (item, over, _) in board_lies(lie) {
        if !matches!(item, Item::Ticket(k) if k == key) {
            continue;
        }
        let Some(over) = over else { continue };
        took(over, List::Notes, &mut i.notes);
        for b in &mut i.blueprints {
            took(over, List::Comments, &mut b.comments);
        }
        took(over, List::History, &mut i.ticket.history);
        took(over, List::Changes, &mut i.changes);
        if over == Over::Stray {
            let named = |k| ask.history_by_kind.iter().any(|(n, _)| *n == k);
            let what = match named(HappenedKind::Retitled) {
                false => Happened::Retitled {
                    from: "a".into(),
                    to: "b".into(),
                },
                true => Happened::Marked(tehas_ports::Mark::Epic),
            };
            if let Some(first) = i.ticket.history.items.first() {
                let mut stray = first.clone();
                stray.what = what;
                i.ticket.history.items.push(stray);
            }
        }
    }
    i
}

/// Each item of a per item read as the lie answers it.
pub(super) fn work_items(
    lie: &Lie,
    ask: &BoardAsk,
    items: Vec<(TicketKey, Got<WorkItem>)>,
) -> Vec<(TicketKey, Got<WorkItem>)> {
    items
        .into_iter()
        .map(|(k, i)| {
            let i = i.map(|i| work_item(lie, &k, ask, i));
            (k, i)
        })
        .collect()
}

/// A change item as the lie answers it, asked `ask`. `filled` is the
/// item's closing blueprints read with the list asked, for the lie that
/// answers a closing list where the ask named none.
fn change_item(
    lie: &Lie,
    ask: &ChangeAsk,
    filled: Option<&Vec<(Blueprint, Option<TicketDigest>)>>,
    mut c: ChangeItem,
) -> ChangeItem {
    for (item, over, _) in board_lies(lie) {
        if !matches!(item, Item::Change(no) if *no == c.change.no) {
            continue;
        }
        let Some(over) = over else { continue };
        if let Some(a) = c.activity.as_mut() {
            took(over, List::Activity, a);
        }
        if over == Over::Twice(List::Files) {
            c.files = c
                .files
                .map(|f| tehas_ports::Whole::new(twice(&TWICE, f.into_items())));
        }
        if over == Over::Twice(List::Siblings) {
            c.siblings = twice(&TWICE, c.siblings);
        }
        if over == Over::Unasked(List::Closing) && !ask.closing {
            if let Some(closing) = filled {
                c.closing = closing.clone();
            }
        }
    }
    c
}

type Handles = Box<dyn Board + Send>;
type H = Resource<HeldBoard>;

fn board<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    s.data_mut().handle::<Handles>(h.rep())
}

/// Links the `board` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "board",
        ResourceType::host::<HeldBoard>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]board.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let lie = s.data().lie().clone();
            let opened = s.data_mut().open::<HeldBoard, Handles>(
                by,
                caller,
                |site, by, caller| match lie {
                    Lie::Board(o) => Err(o),
                    _ => site.board(by, caller),
                },
            )?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]board.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = board(&mut s, &h)?.take_reports().unwrap();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]board.open-work",
        |mut s: Ctx<'_>, (h, ask, n): (H, w::BoardAsk, u32)| {
            let ask = arg(from::board_ask(ask))?;
            let lie = s.data().lie().clone();
            let gate = s.data().gate();
            let site = board(&mut s, &h)?;
            let bound = bound(n)?;
            let answer = gate.and_then(|()| site.open_work(&ask, bound));
            let answer = answer.map(|mut o| {
                o.items = twice_whole(&lie, Ok(o.items)).unwrap_or_default();
                let items = work_items(&lie, &ask, o.items.into_items());
                o.items = tehas_ports::Whole::new(items);
                o
            });
            Ok(got(answer, |o| {
                let mut o = to::open_work(&o);
                break_tickets(&lie, &mut o.items);
                o
            }))
        },
    )?;
    i.func_wrap(
        "[method]board.work-item",
        |mut s: Ctx<'_>, (h, key, ask): (H, w::TicketKey, w::BoardAsk)| {
            let key = arg(from::ticket_key(key))?;
            let ask = arg(from::board_ask(ask))?;
            let lie = s.data().lie().clone();
            let number = |n| tehas_ports::TicketKey::Number(std::num::NonZeroU64::new(n).unwrap());
            let key = match lie {
                Lie::RowOfAnother if key == number(4) => number(3),
                _ => key,
            };
            let answer = board(&mut s, &h)?.work_item(&key, &ask);
            let answer = answer.map(|i| work_item(&lie, &key, &ask, i));
            Ok(got(answer, |i| {
                let mut i = to::work_item(&i);
                if broken_ticket(&lie, &key) {
                    i.ticket.digest.link = BROKEN.to_string();
                }
                i
            }))
        },
    )?;
    i.func_wrap(
        "[method]board.closed-work",
        |mut s: Ctx<'_>, (h, ask, since, n): (H, w::BoardAsk, i64, u32)| {
            let ask = arg(from::board_ask(ask))?;
            let lie = s.data().lie().clone();
            let answer = board(&mut s, &h)?.closed_work(&ask, At::new(since), bound(n)?);
            let answer = twice_whole(&lie, answer)
                .map(|l| tehas_ports::Whole::new(work_items(&lie, &ask, l.into_items())));
            Ok(got(answer, |l| {
                let mut l = to::work_items(&l);
                break_tickets(&lie, &mut l);
                l
            }))
        },
    )?;
    i.func_wrap(
        "[method]board.target-work",
        |mut s: Ctx<'_>, (h, ask, target, n): (H, w::BoardAsk, String, u32)| {
            let ask = arg(from::board_ask(ask))?;
            let lie = s.data().lie().clone();
            let answer = board(&mut s, &h)?.target_work(&ask, &TargetId::new(target), bound(n)?);
            let answer = twice_whole(&lie, answer)
                .map(|l| tehas_ports::Whole::new(work_items(&lie, &ask, l.into_items())));
            Ok(got(answer, |l| {
                let mut l = to::work_items(&l);
                break_tickets(&lie, &mut l);
                l
            }))
        },
    )?;
    i.func_wrap(
        "[method]board.open-changes",
        |mut s: Ctx<'_>, (h, ask, n): (H, w::ChangeAsk, u32)| {
            let ask = arg(from::change_ask(ask))?;
            let lie = s.data().lie().clone();
            let answer = board(&mut s, &h)?.open_changes(&ask, bound(n)?);
            // The lie that answers a closing list the ask did not name
            // takes the list from the same world read with it asked.
            let filled = match &lie {
                Lie::Item(Item::Change(no), Over::Unasked(List::Closing)) if !ask.closing => {
                    let asked = ChangeAsk {
                        closing: true,
                        ..ask.clone()
                    };
                    board(&mut s, &h)?
                        .open_changes(&asked, bound(n)?)
                        .ok()
                        .and_then(|l| {
                            l.into_items()
                                .into_iter()
                                .find(|c| c.change.no == *no)
                                .map(|c| c.closing)
                        })
                }
                _ => None,
            };
            let answer = twice_whole(&lie, answer).map(|l| {
                let items = l.into_items().into_iter();
                tehas_ports::Whole::new(
                    items
                        .map(|c| change_item(&lie, &ask, filled.as_ref(), c))
                        .collect(),
                )
            });
            Ok(got(answer, |l| {
                let mut l = to::whole(&l, to::change_item);
                let nos = broken_changes(&lie);
                for c in l.iter_mut() {
                    if nos.contains(&c.change.no) {
                        c.change.link = BROKEN.to_string();
                    }
                }
                l
            }))
        },
    )?;
    i.func_wrap(
        "[method]board.as-blockers",
        |mut s: Ctx<'_>, (h, numbers): (H, Vec<String>)| {
            let numbers: Vec<NonZeroU64> = arg(from::list(numbers, |n| from::nonzero(&n)))?;
            let answer = board(&mut s, &h)?.as_blockers(&numbers);
            let answer: Vec<(String, Result<w::Blocker, w::Outcome>)> = answer
                .into_iter()
                .map(|(n, b): (NonZeroU64, Got<_>)| {
                    (
                        n.get().to_string(),
                        b.map(|b| to::blocker(&b)).map_err(|o| to::outcome(&o)),
                    )
                })
                .collect();
            Ok((answer,))
        },
    )?;
    Ok(())
}
