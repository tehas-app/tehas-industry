use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Order, Pin, State, Unnamed, View};

/// A change to the order, from a drag in the page or a request in the chat.
/// Both go through `apply`, so they cannot disagree. `at` counts from 0;
/// past the end means last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Move {
    Pin { pin: Pin, at: usize },
    Unpin { pin: Pin },
    Epic { epic: u64, at: usize },
    Loose { issue: u64, at: usize },
}

impl View {
    /// The epic this issue is a part of, if any.
    pub(crate) fn epic_of(&self, issue: u64) -> Option<u64> {
        self.epics
            .values()
            .find(|e| e.parts.iter().any(|p| p.issue == issue))
            .map(|e| e.epic)
    }

    fn has_pin(&self, pin: &Pin) -> bool {
        match *pin {
            Pin::Issue(n) => self.state(n).is_some(),
            Pin::Epic(e) => self.epics.contains_key(&e),
        }
    }

    fn unread_pin(&self, pin: &Pin) -> bool {
        let (Pin::Issue(n) | Pin::Epic(n)) = pin;
        self.unread.contains_key(n)
    }

    /// Why `issue` cannot be taken as an epic, or `None` when it is one.
    fn not_an_epic(&self, issue: u64) -> Option<String> {
        if self.epics.contains_key(&issue) {
            None
        } else if self.state(issue).is_some() {
            Some(format!("#{issue} is not an epic."))
        } else {
            Some(not_open(issue))
        }
    }
}

fn not_open(issue: u64) -> String {
    format!("#{issue} is not open, or the factory does not have it.")
}

/// `list` with `id` taken out and put back at `at`, or last when `at` is
/// past the end. `at` counts what a person sees: not what is `unread`.
fn place<T: PartialEq + Clone>(
    list: &[T],
    id: T,
    at: usize,
    unread: impl Fn(&T) -> bool,
) -> Vec<T> {
    let mut out: Vec<T> = list.iter().filter(|x| **x != id).cloned().collect();
    let mut seen = (0..out.len()).filter(|&i| !unread(&out[i]));
    let at = match at {
        0 => 0,
        at => seen.nth(at).unwrap_or(out.len()),
    };
    out.insert(at, id);
    out
}

/// The order after `m`, or why `m` cannot be made, in a sentence for the
/// chat. Pure: the caller stores the result. Work being planned or built
/// moves like any other: a person may put it, or its epic, anywhere in
/// the order, and the work goes on wherever it sits.
pub fn apply(order: &Order, view: &View, m: &Move) -> Result<Order, String> {
    let mut out = order.clone();
    match m {
        Move::Pin { pin, at } => {
            if let Pin::Epic(e) = *pin
                && let Some(why) = view.not_an_epic(e)
            {
                return Err(why);
            }
            if let Pin::Issue(n) = *pin
                && view.epics.contains_key(&n)
            {
                return Err(format!("#{n} is an epic: pin it as an epic."));
            }
            if !view.has_pin(pin) {
                let (Pin::Issue(n) | Pin::Epic(n)) = *pin;
                return Err(not_open(n));
            }
            out.priority = place(&order.priority, pin.clone(), *at, |p| view.unread_pin(p));
        }
        // Not pinned is not an error: a drag and a chat change may race, and
        // the last one wins.
        Move::Unpin { pin } => out.priority.retain(|p| p != pin),
        Move::Epic { epic, at } => {
            if let Some(why) = view.not_an_epic(*epic) {
                return Err(why);
            }
            out.epics = place(&order.epics, *epic, *at, |n| view.unread.contains_key(n));
        }
        Move::Loose { issue, at } => {
            if view.epics.contains_key(issue) {
                return Err(format!("#{issue} is an epic: move it among the epics."));
            }
            if let Some(e) = view.epic_of(*issue) {
                return Err(format!(
                    "#{issue} is a part of epic #{e}, which keeps its chain order."
                ));
            }
            if !view.loose.contains_key(issue) {
                return Err(not_open(*issue));
            }
            out.loose = place(&order.loose, *issue, *at, |n| view.unread.contains_key(n));
        }
    }
    Ok(out)
}

/// `kept` without ids `has` refuses or repeats, then every id of `all` not
/// yet in it, in the order `all` gives (ascending, from a `BTreeMap`).
fn merge(kept: &[u64], all: impl Iterator<Item = u64>, has: impl Fn(u64) -> bool) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    let mut out: Vec<u64> = kept
        .iter()
        .copied()
        .filter(|&n| has(n) && seen.insert(n))
        .collect();
    out.extend(all.filter(|n| seen.insert(*n)));
    out
}

/// The order in step with what GitHub has now: ids the view no longer has
/// leave, new epics and loose issues join the bottom of their column in
/// ascending number. This is the order to show and to rank: [`keep`] gives
/// the one to store.
pub fn reconcile(order: &Order, view: &View) -> Order {
    in_step(order, view, &BTreeMap::new())
}

/// [`reconcile`] for the store: an open issue whose read failed
/// ([`View::unread`]) keeps its place, as nothing says it left. A part of an
/// epic that did read has none among the loose issues.
pub fn keep(order: &Order, view: &View) -> Order {
    in_step(order, view, &view.unread)
}

fn in_step(order: &Order, view: &View, unread: &BTreeMap<u64, Option<u64>>) -> Order {
    let mut priority: Vec<Pin> = Vec::new();
    for p in &order.priority {
        let (Pin::Issue(n) | Pin::Epic(n)) = p;
        if (view.has_pin(p) || unread.contains_key(n)) && !priority.contains(p) {
            priority.push(p.clone());
        }
    }
    Order {
        priority,
        epics: merge(&order.epics, view.epics.keys().copied(), |n| {
            view.epics.contains_key(&n) || unread.contains_key(&n)
        }),
        loose: merge(&order.loose, view.loose.keys().copied(), |n| {
            view.loose.contains_key(&n) || unread.get(&n) == Some(&None)
        }),
    }
}

/// `after`, made from what [`reconcile`] shows of `kept`, with each issue
/// that did not read back at its index in `kept`, an order of [`keep`], and
/// there alone. `top` is what a person moved to the top: where it is first
/// in `after` it stays first, before all of them.
pub fn put_back(kept: &Order, mut after: Order, view: &View, top: Option<u64>) -> Order {
    fn back<T: Clone + PartialEq>(
        kept: &[T],
        after: &mut Vec<T>,
        unread: impl Fn(&T) -> bool,
        top: Option<T>,
    ) {
        let top = top.filter(|t| after.first() == Some(t));
        let rest = |x: &T| Some(x) != top.as_ref();
        after.retain(|x| rest(x) && !unread(x));
        for (i, x) in kept.iter().filter(|x| rest(x)).enumerate() {
            if unread(x) {
                after.insert(i.min(after.len()), x.clone());
            }
        }
        after.splice(0..0, top);
    }
    let unread = |n: &u64| view.unread.contains_key(n);
    back(
        &kept.priority,
        &mut after.priority,
        |p| view.unread_pin(p),
        None,
    );
    back(&kept.epics, &mut after.epics, unread, top);
    back(&kept.loose, &mut after.loose, unread, top);
    after
}

/// Priority with what it no longer holds back taken off: an issue once it
/// runs, is being planned or is gone, an epic once none of its parts is still to start
/// (CanStart, Waits, Unnamed, Unreadable or NeedsApproval). What did not
/// read stays, and so does an epic with such a part: it may be to start.
pub fn settle(order: &Order, view: &View) -> Order {
    let keep = |p: &Pin| match *p {
        Pin::Issue(n) => view.state(n).map_or(view.unread.contains_key(&n), |s| {
            !matches!(s, State::Running | State::Planning)
        }),
        Pin::Epic(e) => view
            .epics
            .get(&e)
            .map_or(view.unread.contains_key(&e), |epic| {
                let unread = view.unread.values().any(|of| *of == Some(e));
                unread
                    || epic.parts.iter().any(|part| {
                        matches!(
                            part.state,
                            State::CanStart
                                | State::Waits(_)
                                | State::Unnamed(_)
                                | State::Unreadable
                                | State::NeedsApproval
                        )
                    })
            }),
    };
    Order {
        priority: order.priority.iter().filter(|p| keep(p)).cloned().collect(),
        epics: order.epics.clone(),
        loose: order.loose.clone(),
    }
}

fn name(pin: &Pin) -> String {
    match *pin {
        Pin::Issue(n) => format!("#{n}"),
        Pin::Epic(e) => format!("epic #{e}"),
    }
}

/// What a person reads for an issue held on a counted marker that does not
/// read: what to check in it.
const UNREADABLE: &str = "its blocker marker does not read; check the numbers after `tehas:blocked by=` and the ` -->` that closes it";

/// What a person reads for an issue tehas holds on no blocker it names:
/// where to look, and what to change.
fn unnamed(why: Unnamed) -> &'static str {
    match why {
        Unnamed::NoMarker => {
            "tehas holds it, and no comment names its blockers; the dispatcher counts a `<!-- tehas:blocked by=N -->` marker from an allowed account only"
        }
        Unnamed::Edited => {
            "its blocker marker was edited by another account, so the dispatcher does not count it"
        }
        Unnamed::InBody => {
            "tehas holds it, but its blocker marker is in the body; tehas reads markers in comments only"
        }
        Unnamed::Linked => {
            "tehas holds it on a blocked-by link the queue cannot name: one to an issue in another repository, or one it could not read"
        }
    }
}

/// Why `pin` does not start when its turn comes, or `None` when it does.
pub fn held_back(pin: &Pin, view: &View) -> Option<String> {
    match *pin {
        Pin::Issue(n) => match view.state(n) {
            // apply refuses a pin the factory does not have, and takes a
            // running one; say so rather than promise a start.
            None => Some("the factory does not have it".into()),
            Some(State::Running) => Some("it is already running".into()),
            Some(State::Planning) => Some("a blueprint turn is running on it".into()),
            Some(State::Phase(l)) => Some(format!("it is in {l}, which the factory moves on")),
            Some(State::CanStart) => None,
            Some(State::NeedsApproval) => Some("it needs approval".into()),
            Some(State::Held) => Some("it is held, so it does not start".into()),
            Some(State::InReview) => Some("it is in review, so it does not start".into()),
            Some(State::Stuck(pull)) => Some(format!("its pull request #{pull} is stuck")),
            Some(State::Unnamed(why)) => Some(unnamed(*why).into()),
            Some(State::Unreadable) => Some(UNREADABLE.into()),
            Some(State::Waits(on)) if on.is_empty() => Some("it waits on other issues".into()),
            Some(State::Waits(on)) => {
                let names: Vec<String> = on.iter().map(|n| format!("#{n}")).collect();
                let list = match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => {
                        format!("{} and {last}", rest.join(", "))
                    }
                    _ => names.join(""),
                };
                Some(format!("it waits on {list}"))
            }
        },
        Pin::Epic(e) => {
            if view.startable_parts(e).next().is_some() {
                None
            } else {
                Some("none of its parts can start yet".into())
            }
        }
    }
}

/// The 1-based place of `id` in `list`, or `at + 1` when it is not there.
/// Read from the order after the move, so a place past the end is the last
/// place. What is `unread` is not counted: nobody sees it there.
fn place_of<T: PartialEq>(list: &[T], id: &T, at: usize, unread: impl Fn(&T) -> bool) -> usize {
    let mut seen = list.iter().filter(|x| !unread(x));
    seen.position(|x| x == id).unwrap_or(at) + 1
}

/// The note the chat shows for `m`, made on `after`, the order `apply`
/// gave for it. Places count from 1 and are read from `after`.
pub fn describe(m: &Move, after: &Order, view: &View) -> String {
    match m {
        Move::Pin { pin, at } => {
            let n = place_of(&after.priority, pin, *at, |p| view.unread_pin(p));
            match held_back(pin, view) {
                None if n == 1 => {
                    let next = match pin {
                        Pin::Issue(_) => "it goes next",
                        Pin::Epic(_) => "its parts go next",
                    };
                    format!("Moved {} to Priority: {next}", name(pin))
                }
                None => format!("Moved {} to place {n} in Priority", name(pin)),
                Some(why) => format!("Moved {} to place {n} in Priority: {why}", name(pin)),
            }
        }
        Move::Unpin { pin } => format!("Took {} out of Priority", name(pin)),
        Move::Epic { epic, at } => format!(
            "Moved epic #{epic} to place {} in Epics",
            place_of(&after.epics, epic, *at, |n| view.unread.contains_key(n))
        ),
        Move::Loose { issue, at } => format!(
            "Moved #{issue} to place {} in Bugs and chores",
            place_of(&after.loose, issue, *at, |n| view.unread.contains_key(n))
        ),
    }
}
