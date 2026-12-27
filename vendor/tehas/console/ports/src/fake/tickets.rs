//! The fake's tickets port, over the world.

use std::num::{NonZeroU32, NonZeroU64};

use super::faulty::{Op, TicketsOp};
use super::site::{
    comments_of, digest, edit_markers, first, known_mark, list_order, matches, revision, text_of,
    whole, whole_kept, window, writable, Ctx, Handle,
};
use super::state::{nz, split_key, ItemRec, Layout, State};
use crate::{
    AccountId, Applied, At, Blocker, BlockerState, Bound, ChangeDigest, ChangeState, CloseReason,
    Closed, ClosedTicket, Closer, Comment, CommentId, Cursor, Depth, Did, Edit, Filed, Filter, Got,
    Happened, HappenedKind, Item, ItemName, Kind, LabelNames, Mark, MarkHeld, MarkSpec, Marker,
    MarkerEdit, MarkerKey, MarkerKind, NewTicket, Outcome, Part, PartSince, Pool, Posted, Priority,
    ProjectName, Ref, Refusal, Step, StepPart, Target, TargetEdit, TargetId, Ticket, TicketChange,
    TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets, Took, Unprepared,
    WebLink, Whole, Window, WithCloser, Within, Write, UNSEEN_ITEM,
};

fn at_ticket(s: &State, key: &TicketKey) -> Got<usize> {
    s.ticket_at(key).ok_or(Outcome::NotFound)
}

/// Does the world refuse the comments of this ticket (`World::fail_comments`)?
/// The same refusal the blueprints port gives its comments.
fn comments_broken(s: &State, key: &TicketKey) -> bool {
    s.broken_comments
        .iter()
        .any(|n| TicketKey::Number(nz(*n)) == *key || split_key(*n) == *key)
}

fn open_of(s: &State, key: &TicketKey) -> bool {
    s.ticket_at(key).is_some_and(|at| s.items[at].open)
}

/// A part: the key, whether it stands open, and the title and link of
/// the part's own ticket. A part the state does not hold, as one of
/// another project, answers none of them.
fn part(s: &State, k: &TicketKey) -> Part {
    let title = s.ticket_at(k).map(|at| s.items[at].title.clone());
    Part {
        key: Ref::Here(k.clone()),
        open: open_of(s, k),
        link: title.as_ref().map(|_| s.ticket_link(k)),
        title,
    }
}

fn ticket(s: &State, at: usize, depth: Depth, history: Option<Window>) -> Got<Ticket> {
    let item = &s.items[at];
    let digest = digest(s, item, false)?.ok_or(Outcome::NotFound)?;
    let history = match history.or(depth.history()) {
        Some(w) => window(&item.history, w)?,
        None => Took {
            items: Vec::new(),
            more: true,
        },
    };
    let text = match depth {
        Depth::Cut { .. } => super::site::cut(&item.text),
        _ => item.text.clone(),
    };
    let parts = parts_of(s, item);
    let blockers = blockers_of(s, item);
    Ok(Ticket {
        digest,
        text,
        raw: item.raw_text(false),
        closed: item.closed,
        closer: item.closer.clone(),
        parts: whole_kept(parts)?.into_items(),
        blockers: whole_kept(blockers)?.into_items(),
        assignees: item.assignees.clone(),
        markers: item.markers.clone(),
        mentioned_by: item.mentioned_by.iter().map(|n| Ref::Here(*n)).collect(),
        history,
    })
}

/// What the site names a ticket the handle may not see.
fn unseen<T>() -> Ref<T> {
    Ref::Elsewhere {
        project: ProjectName::new("unknown/unknown"),
        item: ItemName::new(UNSEEN_ITEM),
    }
}

/// The parts of an item, and after them one open entry for each the handle
/// may not see.
fn parts_of(s: &State, item: &super::state::ItemRec) -> Vec<Part> {
    let hidden = std::iter::repeat_with(|| Part::new(unseen(), true)).take(item.unseen.0);
    let seen = item.parts.iter().map(|k| part(s, k));
    seen.chain(hidden).collect()
}

/// What an item waits on, and after it one open entry for each the handle
/// may not see.
fn blockers_of(s: &State, item: &super::state::ItemRec) -> Vec<Blocker> {
    let hidden = std::iter::repeat_with(|| Blocker::new(unseen(), BlockerState::Open));
    let seen = item.blockers.iter().map(|on| blocker(s, on));
    seen.chain(hidden.take(item.unseen.1)).collect()
}

fn blocker(s: &State, on: &Item) -> Blocker {
    let state = match on {
        Item::Ticket(k) if open_of(s, k) => BlockerState::Open,
        Item::Ticket(_) => BlockerState::Closed,
        Item::Change(no) => match s.change_at(*no).map(|at| &s.changes[at].state) {
            Some(ChangeState::Open) => BlockerState::Open,
            Some(ChangeState::Merged { .. }) => BlockerState::Merged,
            _ => BlockerState::Closed,
        },
    };
    Blocker {
        on: Ref::Here(on.clone()),
        state,
    }
}

/// Every ticket's digest, in list order. A named mark the board answers
/// with no id is taken here, not refused: the site's digest reads take
/// the label, and only the board's own read refuses it (the board read's
/// refusal is pinned beside these reads' acceptance below, #4050).
fn listed(s: &State, keep: impl Fn(&super::state::ItemRec) -> bool) -> Got<Vec<TicketDigest>> {
    let mut all: Vec<TicketDigest> = Vec::new();
    for i in s.items.iter().filter(|i| keep(i)) {
        if let Some(d) = digest(s, i, false)? {
            all.push(d);
        }
    }
    list_order(&mut all);
    Ok(all)
}

/// Does the filter take the item? The three shapes are read of the site:
/// a blocker of the item's own waiting list, a part among the named
/// ticket's parts, and a mention among the tickets the item's text
/// names.
fn takes(s: &State, filter: &Filter, i: &super::state::ItemRec) -> bool {
    filter.open.is_none_or(|o| i.open == o)
        && filter.carrying.iter().all(|m| i.marks.contains(m))
        && (filter.carrying_any.is_empty()
            || filter.carrying_any.iter().any(|m| i.marks.contains(m)))
        && filter
            .kind
            .as_ref()
            .is_none_or(|k| i.kind.as_ref() == Some(k))
        && filter
            .target
            .as_ref()
            .is_none_or(|t| i.target.as_ref() == Some(t))
        && filter
            .blocker
            .as_ref()
            .is_none_or(|b| i.blockers.contains(&Item::Ticket(b.clone())))
        && filter.part.as_ref().is_none_or(|p| {
            i.ticket.as_ref().is_some_and(|t| {
                s.ticket_at(p)
                    .is_some_and(|at| s.items[at].parts.contains(t))
            })
        })
        && filter
            .mention
            .as_ref()
            .is_none_or(|m| i.mentions.contains(m))
}

/// Newest `updated` first; ties in reverse list order, so the order is the
/// same on every read.
fn newest_first<T>(all: &mut [T], digest: impl Fn(&T) -> &TicketDigest) {
    all.reverse();
    all.sort_by_key(|x| std::cmp::Reverse(digest(x).updated));
}

/// The closed tickets whose close time `when` takes and whose item
/// `filter` takes, in list order. A ticket's merged changes are those that
/// close it where ticket and blueprint are one item; none in a split world.
fn closed_tickets(s: &State, filter: &Filter, when: impl Fn(At) -> bool) -> Got<Vec<ClosedTicket>> {
    Ok(listed(s, |i| {
        !i.open && i.closed.is_some_and(&when) && takes(s, filter, i)
    })?
    .into_iter()
    .filter_map(|d| {
        let at = s.ticket_at(&d.key)?;
        let item = &s.items[at];
        Some(ClosedTicket {
            closed: item.closed?,
            closer: item.closer.clone(),
            part_count: item.parts.len() as u32,
            merged: merged_closing(s, item),
            digest: d,
        })
    })
    .collect())
}

/// The merged changes that close a ticket, where ticket and blueprint are
/// one item: elsewhere the tickets are not on the code host.
fn merged_closing(s: &State, item: &ItemRec) -> Vec<ChangeDigest> {
    match (s.layout, item.blueprint) {
        (Layout::SameItem, Some(no)) => s
            .changes
            .iter()
            .filter(|c| c.closes.contains(&no) && matches!(c.state, ChangeState::Merged { .. }))
            .map(|c| super::code_host::change_digest(s, c, false))
            .collect(),
        _ => Vec::new(),
    }
}

/// The notes of a ticket: its own where ticket and blueprint are apart,
/// none where they are one item, or the item's comments where the world
/// says its same-item tickets answer (`World::same_item_notes`).
fn notes_of(s: &State, at: usize) -> Vec<Comment> {
    match s.layout {
        Layout::SameItem if !s.same_item_notes => Vec::new(),
        _ => comments_of(s, &s.items[at].comments, false),
    }
}

/// Does `from` wait on `to`, through any chain of blockers?
fn waits_on(s: &State, from: &TicketKey, to: &TicketKey) -> bool {
    let mut todo = vec![from.clone()];
    let mut seen: Vec<TicketKey> = Vec::new();
    while let Some(k) = todo.pop() {
        if k == *to {
            return true;
        }
        if seen.contains(&k) {
            continue;
        }
        if let Some(at) = s.ticket_at(&k) {
            for b in &s.items[at].blockers {
                if let Item::Ticket(next) = b {
                    todo.push(next.clone());
                }
            }
        }
        seen.push(k);
    }
    false
}

/// Is `of` a part of `parent`, at any depth?
fn part_of(s: &State, parent: &TicketKey, of: &TicketKey) -> bool {
    let mut todo = vec![parent.clone()];
    let mut seen: Vec<TicketKey> = Vec::new();
    while let Some(k) = todo.pop() {
        if k == *of {
            return true;
        }
        if seen.contains(&k) {
            continue;
        }
        if let Some(at) = s.ticket_at(&k) {
            todo.extend(s.items[at].parts.iter().cloned());
        }
        seen.push(k);
    }
    false
}

fn event(s: &mut State, at: usize, ctx: &Ctx, what: Happened) {
    let by = Some(ctx.me(s));
    let mark_id = match &what {
        Happened::Marked(m) | Happened::Unmarked(m) => s.mark_id(m),
        _ => None,
    };
    let event_id = s.event_id(at, &what);
    s.items[at].history.push(TicketEvent {
        what,
        by,
        at: Some(ctx.now),
        mark_id,
        event_id,
    });
    s.touch(at, ctx.now);
}

fn target_counts(s: &State, t: &Target) -> Target {
    let mut t = t.clone();
    let of = s
        .items
        .iter()
        .filter(|i| i.ticket.is_some() && i.target.as_ref() == Some(&t.id));
    t.open_count = 0;
    t.closed_count = 0;
    for i in of {
        if i.open {
            t.open_count += 1;
        } else {
            t.closed_count += 1;
        }
    }
    t
}

pub(crate) fn seq_of(c: Option<&Cursor>) -> u64 {
    c.and_then(|c| c.as_str().strip_prefix('s'))
        .and_then(|n| n.split(['.', '+']).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// The changes a cursor carries that the list went on past, each with how
/// often it was asked for.
pub(crate) fn late_in(c: Option<&Cursor>) -> Vec<(u64, u32)> {
    let text = c.map_or("", |c| c.as_str());
    let named = text.split('.').next().unwrap_or("").split('+').skip(1);
    named
        .filter_map(|one| one.split_once('x'))
        .filter_map(|(no, asked)| Some((no.parse().ok()?, asked.parse().ok()?)))
        .collect()
}

/// Where a delta reads on from. A world of long cursors takes back only
/// those it gave, byte for byte.
pub(crate) fn since(s: &State, c: Option<&Cursor>) -> Got<u64> {
    let after = seq_of(c);
    match c {
        Some(c) if s.cursor_len > 0 && *c != cursor(s, after, &late_in(Some(c))) => {
            Err(Outcome::Refused(Refusal::Invalid))
        }
        _ => Ok(after),
    }
}

/// The cursor after change `last` that carries `late`, filled up to the
/// world's length with digits that name their own place, so a lost or moved
/// byte shows.
pub(crate) fn cursor(s: &State, last: u64, late: &[(u64, u32)]) -> Cursor {
    let mut text = format!("s{last}");
    for (no, asked) in late {
        text.push_str(&format!("+{no}x{asked}"));
    }
    if text.len() < s.cursor_len {
        text.push('.');
        while text.len() < s.cursor_len {
            text.push(char::from(b'0' + (text.len() % 7) as u8));
        }
    }
    Cursor::new(text)
}

/// A delta's page: the items and the notes, each with the sequence of its
/// change, oldest change first, the first `bound` of them, the cursor after
/// the last one taken, and whether more wait past it. The page ends
/// before the change `held`, with the cursor `after` where nothing came
/// before it.
pub(crate) fn page<A, B>(
    s: &State,
    (after, held): (u64, Option<u64>),
    mut items: Vec<(u64, A)>,
    mut notes: Vec<(u64, B)>,
    bound: Bound,
) -> (Vec<A>, Vec<B>, Cursor, bool) {
    items.sort_by_key(|(seq, _)| *seq);
    notes.sort_by_key(|(seq, _)| *seq);
    let mut seqs: Vec<u64> = items.iter().map(|(q, _)| *q).collect();
    seqs.extend(notes.iter().map(|(q, _)| *q));
    seqs.sort_unstable();
    let n = bound.get() as usize;
    let given = seqs
        .iter()
        .take_while(|q| held.is_none_or(|h| **q < h))
        .count();
    let (last, more) = if given > n {
        (seqs[n - 1], true)
    } else if given < seqs.len() {
        (seqs[..given].last().copied().unwrap_or(after), true)
    } else {
        (s.seq, false)
    };
    let items = items
        .into_iter()
        .filter(|(q, _)| *q <= last)
        .map(|(_, x)| x)
        .collect();
    let notes = notes
        .into_iter()
        .filter(|(q, _)| *q <= last)
        .map(|(_, x)| x)
        .collect();
    (items, notes, cursor(s, last, &[]), more)
}

fn has_marker(markers: &[Marker], kind: &MarkerKind, key: &MarkerKey) -> bool {
    markers
        .iter()
        .any(|m| m.kind() == *kind && m.key().as_ref() == Some(key))
}

impl Tickets for Handle {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.run(Pool::Calls, |s, _| {
            ticket(s, at_ticket(s, key)?, depth, history)
        })
    }

    /// `Refused(Unsupported)` in a split world: its tickets and changes
    /// share no number space.
    fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
        self.run(Pool::Calls, |s, _| what_is(s, number))
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        self.each(numbers, |s, _, n| what_is(s, *n))
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.run(Pool::Calls, |s, _| {
            whole(listed(s, |i| takes(s, filter, i))?, bound)
        })
    }

    fn recent(&mut self, filter: &Filter, n: NonZeroU32) -> Got<Took<TicketDigest>> {
        self.run(Pool::Calls, |s, _| {
            let mut all = listed(s, |i| takes(s, filter, i))?;
            newest_first(&mut all, |d| d);
            Ok(first(all, n.get()))
        })
    }

    fn count(&mut self, filter: &Filter) -> Got<u64> {
        self.run(Pool::Calls, |s, _| {
            if !s.count_any_on && !filter.carrying_any.is_empty() {
                return Err(if s.count_any_unavailable {
                    Outcome::Unavailable {
                        why: crate::Passing::Unreachable,
                        sent: crate::Sent::No,
                    }
                } else {
                    Outcome::Refused(Refusal::Unsupported)
                });
            }
            Ok(listed(s, |i| takes(s, filter, i))?.len() as u64)
        })
    }

    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        self.each(keys, |s, _, k| {
            let at = at_ticket(s, k)?;
            digest(s, &s.items[at], false)?.ok_or(Outcome::NotFound)
        })
    }

    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        self.each(keys, |s, _, k| {
            let at = at_ticket(s, k)?;
            let item = &s.items[at];
            let digest = digest(s, item, false)?.ok_or(Outcome::NotFound)?;
            let mut with = WithCloser::new(digest);
            if !item.open {
                with.closer = item.closer.clone();
                with.merged = merged_closing(s, item);
            }
            Ok(with)
        })
    }

    fn history(
        &mut self,
        key: &TicketKey,
        window_of: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        self.run(Pool::Calls, |s, _| {
            let at = at_ticket(s, key)?;
            let events: Vec<TicketEvent> = s.items[at]
                .history
                .iter()
                .filter(|e| only.is_none_or(|kinds| kinds.contains(&e.what.kind())))
                .cloned()
                .collect();
            window(&events, window_of)
        })
    }

    fn notes(&mut self, key: &TicketKey, w: Window) -> Got<Took<Comment>> {
        self.run(Pool::Calls, |s, _| {
            let at = at_ticket(s, key)?;
            if comments_broken(s, key) {
                return Err(Outcome::Unavailable {
                    why: crate::Passing::Server,
                    sent: crate::Sent::Maybe,
                });
            }
            window(&notes_of(s, at), w)
        })
    }

    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        self.run(Pool::Calls, |s, _| {
            let at = s.comment_at(id).ok_or(Outcome::NotFound)?;
            whole(s.comments[at].edits.clone(), bound)
        })
    }

    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
        self.run(Pool::Calls, |s, _| {
            let at = at_ticket(s, key)?;
            whole_kept(blockers_of(s, &s.items[at]))
        })
    }

    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.run(Pool::Calls, |s, _| {
            let at = at_ticket(s, key)?;
            whole_kept(parts_of(s, &s.items[at]))
        })
    }

    fn parts_since(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<PartSince>)> {
        if !self.world.lock().part_events_on {
            let no = Outcome::Refused(Refusal::Unsupported);
            return keys.iter().map(|k| (k.clone(), Err(no.clone()))).collect();
        }
        self.each(keys, |s, _, k| s.part_since(k))
    }

    fn closed_since(
        &mut self,
        filter: &Filter,
        since_at: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        self.run(Pool::Calls, |s, _| {
            if matches!(filter.open, Some(true)) {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            if filter.kind.is_some() || filter.target.is_some() {
                return Err(Outcome::Refused(Refusal::Unsupported));
            }
            whole(closed_tickets(s, filter, |c| c >= since_at)?, bound)
        })
    }

    /// The fake's order of relevance is list order. Words match ASCII case
    /// folded; no word is a qualifier.
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        n: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        self.run(Pool::Search, |s, _| {
            let hits = listed(s, |i| {
                open.is_none_or(|o| i.open == o)
                    && match within {
                        Within::Titles => matches(words, &i.title),
                        Within::Everything => matches(words, &format!("{}\n{}", i.title, i.text)),
                    }
            })?;
            Ok(first(hits, n.get()))
        })
    }

    fn filed_by(&mut self, by: &AccountId, since_at: At, bound: Bound) -> Got<Whole<Filed>> {
        self.run(Pool::Calls, |s, _| {
            let mine = listed(s, |i| {
                i.created >= since_at && i.author.as_ref().and_then(|a| a.id.as_ref()) == Some(by)
            })?;
            let all = mine
                .into_iter()
                .filter_map(|d| {
                    let at = s.ticket_at(&d.key)?;
                    Some(Filed {
                        first_line: s.items[at].text.lines().next().unwrap_or("").to_string(),
                        title: d.title,
                        link: d.link,
                        key: d.key,
                    })
                })
                .collect();
            whole(all, bound)
        })
    }

    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        self.run(Pool::Calls, |s, _| {
            let found = listed(s, |i| {
                open.is_none_or(|o| i.open == o)
                    && i.marks.contains(mark)
                    && (has_marker(&i.markers, kind, key)
                        || comments_of(s, &i.comments, false)
                            .iter()
                            .any(|c| has_marker(&c.markers, kind, key)))
            })?;
            whole_kept(found.into_iter().map(|d| d.key).collect())
        })
    }

    /// The marks any item carries, the factory's once prepared, and each
    /// project mark ensured, by word.
    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        self.run(Pool::Calls, |s, _| whole(s.marks_named(), bound))
    }

    fn label_names(&mut self, bound: Bound) -> Got<LabelNames> {
        self.run(Pool::Calls, |s, _| s.label_names(bound))
    }

    fn kinds(&mut self) -> Got<Whole<Kind>> {
        self.run(Pool::Calls, |s, _| {
            whole_kept(
                s.kinds
                    .iter()
                    .filter(|k| **k != Kind::Unknown)
                    .cloned()
                    .collect(),
            )
        })
    }

    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        self.run(Pool::Calls, |s, _| {
            whole(
                s.targets.iter().map(|t| target_counts(s, t)).collect(),
                bound,
            )
        })
    }

    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.run(Pool::Calls, |s, _| {
            let after = since(s, from)?;
            let mut tickets = Vec::new();
            let mut notes = Vec::new();
            for (at, item) in s.items.iter().enumerate() {
                let Some(d) = digest(s, item, false)? else {
                    continue;
                };
                if item.seq > after {
                    let mut change = TicketChange::new(d.clone());
                    change.text = item.text.clone();
                    change.closed = item.closed;
                    change.parts = parts_of(s, item);
                    tickets.push((item.seq, change));
                }
                for c in notes_of(s, at) {
                    let seq = s.comment_at(&c.id).map_or(0, |i| s.comments[i].seq);
                    if seq > after {
                        notes.push((seq, (d.key.clone(), c)));
                    }
                }
            }
            let (tickets, notes, next, more) =
                page(s, (after, s.touched_from), tickets, notes, bound);
            let mut delta = TicketDelta::new(next);
            delta.tickets = tickets;
            delta.notes = notes;
            delta.more = more;
            Ok(delta)
        })
    }

    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        super::site::web(&format!(
            "{}/t/new?title={}&text={}",
            self.project().as_str(),
            super::site::escaped(title),
            super::site::escaped(text)
        ))
    }
}

fn what_is(s: &State, number: NonZeroU64) -> Got<Item> {
    if s.layout == Layout::Split {
        return Err(Outcome::Refused(Refusal::Unsupported));
    }
    let key = TicketKey::Number(number);
    if s.ticket_at(&key).is_some() {
        return Ok(Item::Ticket(key));
    }
    let no = crate::ChangeNo::from(number);
    if s.change_at(no).is_some() {
        return Ok(Item::Change(no));
    }
    Err(Outcome::NotFound)
}

/// Mark a ticket: `Refused(Invalid)` on an unknown mark; a mark already
/// on is done with no event. A closed ticket takes its marks as an open
/// one does: the site this fake models answers the label of a closed
/// issue, as tehas's shipped mark needs and a host answers.
fn mark(s: &mut State, ctx: &Ctx, key: &TicketKey, m: &Mark) -> Did {
    known_mark(m)?;
    let at = at_ticket(s, key)?;
    if s.items[at].put_mark(m) {
        event(s, at, ctx, Happened::Marked(m.clone()));
    }
    ctx.wrote(
        s,
        Write::Mark {
            ticket: key.clone(),
            mark: m.clone(),
        },
    );
    Ok(())
}

/// Take a mark off: one not on is done.
fn unmark(s: &mut State, ctx: &Ctx, key: &TicketKey, m: &Mark) -> Did {
    known_mark(m)?;
    let at = at_ticket(s, key)?;
    if s.items[at].take_mark(m) {
        event(s, at, ctx, Happened::Unmarked(m.clone()));
    }
    ctx.wrote(
        s,
        Write::Unmark {
            ticket: key.clone(),
            mark: m.clone(),
        },
    );
    Ok(())
}

/// Close a ticket by hand: already closed is done.
pub(crate) fn close_item(s: &mut State, ctx: &Ctx, at: usize, reason: &CloseReason) {
    if s.items[at].open {
        let closer = Some(Closer::Account(ctx.me(s)));
        let item = &mut s.items[at];
        item.open = false;
        item.reason = Some(reason.clone());
        item.closed = Some(ctx.now);
        item.closer = closer.clone();
        event(
            s,
            at,
            ctx,
            Happened::Closed {
                reason: reason.clone(),
                closer,
            },
        );
    }
}

/// A note on a ticket: on the item, which is the blueprint's where they
/// are one.
fn note(
    s: &mut State,
    ctx: &Ctx,
    key: &TicketKey,
    body: &str,
    markers: &[Marker],
) -> Got<Posted<CommentId>> {
    writable(markers)?;
    let at = at_ticket(s, key)?;
    let author = Some(ctx.me(s));
    let held = markers.to_vec();
    let raw = held.is_empty().then(|| body.to_string());
    let id = s.new_comment(author, body, held, raw, ctx.now);
    s.items[at].comments.push(id.clone());
    s.touch(at, ctx.now);
    ctx.wrote(
        s,
        Write::TicketNote {
            ticket: key.clone(),
            body: crate::Body::Text(body.to_string()),
            markers: markers.to_vec(),
        },
    );
    let link = s.comment_link(&id);
    Ok(Posted { id, link })
}

impl TicketWrites for Handle {
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        let mut done = Vec::new();
        let mut posted = None;
        if step.note.is_some() || !step.markers.is_empty() {
            let body = step.note.clone().unwrap_or_default();
            match self.note(key, &body, &step.markers) {
                Ok(p) => {
                    posted = Some(p);
                    done.push(StepPart::Note);
                }
                Err(o) => {
                    return (
                        Applied {
                            done,
                            stopped: Some((StepPart::Note, o)),
                        },
                        None,
                    )
                }
            }
        }
        let parts = step
            .unmark
            .iter()
            .map(|m| StepPart::Unmark(m.clone()))
            .chain(step.mark.iter().map(|m| StepPart::Mark(m.clone())))
            .chain(step.close.iter().map(|_| StepPart::Close));
        for part in parts {
            let r = match &part {
                StepPart::Unmark(m) => self.unmark(key, m),
                StepPart::Mark(m) => self.mark(key, m),
                StepPart::Close => {
                    self.close(key, step.close.as_ref().unwrap_or(&CloseReason::Done))
                }
                StepPart::Note => Ok(()),
            };
            if let Err(o) = r {
                return (
                    Applied {
                        done,
                        stopped: Some((part, o)),
                    },
                    posted,
                );
            }
            done.push(part);
        }
        (
            Applied {
                done,
                stopped: None,
            },
            posted,
        )
    }

    fn prepare(&mut self) -> Result<(), Unprepared> {
        let now = self.world.now();
        self.write(Op::Tickets(TicketsOp::Prepare), |s, ctx| {
            s.prepared = true;
            for m in crate::laws::marks::factory_marks() {
                s.make_mark(&m, now);
            }
            ctx.wrote(s, Write::Prepare);
            Ok(())
        })
        .map_err(Unprepared::from)
    }

    fn prepare_one(&mut self, mark: &Mark) -> Did {
        let now = self.world.now();
        self.write(Op::Tickets(TicketsOp::PrepareOne), |s, _| {
            known_mark(mark)?;
            if matches!(mark, Mark::Project(_)) {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            if !s.prepared_marks.contains(mark) {
                s.prepared_marks.push(mark.clone());
            }
            s.make_mark(mark, now);
            Ok(())
        })
    }

    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        let now = self.world.now();
        self.write(Op::Tickets(TicketsOp::EnsureMark), |s, ctx| {
            match s.project_marks.iter_mut().find(|m| m.name == spec.name) {
                Some(m) => *m = spec.clone(),
                None => s.project_marks.push(spec.clone()),
            }
            s.make_mark(&Mark::Project(spec.name.clone()), now);
            ctx.wrote(s, Write::EnsureMark(spec.clone()));
            Ok(())
        })
    }

    fn mark(&mut self, key: &TicketKey, m: &Mark) -> Did {
        self.write(Op::Tickets(TicketsOp::Mark), |s, ctx| mark(s, ctx, key, m))
    }

    fn unmark(&mut self, key: &TicketKey, m: &Mark) -> Did {
        self.write(Op::Tickets(TicketsOp::Unmark), |s, ctx| {
            unmark(s, ctx, key, m)
        })
    }

    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        self.close_at(key, reason).map(|_| ())
    }

    fn close_at(&mut self, key: &TicketKey, reason: &CloseReason) -> Closed {
        self.write(Op::Tickets(TicketsOp::Close), |s, ctx| {
            let at = at_ticket(s, key)?;
            close_item(s, ctx, at, reason);
            ctx.wrote(
                s,
                Write::Close {
                    ticket: key.clone(),
                    reason: reason.clone(),
                },
            );
            Ok(s.items[at].closed)
        })
    }

    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        self.write(Op::Tickets(TicketsOp::Note), |s, ctx| {
            ctx.text_alone(markers.is_empty())?;
            note(s, ctx, key, body, markers)
        })
    }

    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        self.write(Op::Tickets(TicketsOp::File), |s, ctx| {
            ctx.text_alone(
                new.markers.is_empty()
                    && new.marks.is_empty()
                    && new.kind.is_none()
                    && new.priority == Priority::Normal
                    && new.target.is_none()
                    && new.parent.is_none(),
            )?;
            let text = text_of(&new.text)?.to_string();
            writable(&new.markers)?;
            for m in &new.marks {
                known_mark(m)?;
            }
            if new.kind == Some(Kind::Unknown) {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            if let Some(t) = &new.target {
                if !s.targets.iter().any(|x| x.id == *t) {
                    return Err(Outcome::NotFound);
                }
            }
            let parent = match &new.parent {
                Some(p) => Some(at_ticket(s, p)?),
                None => None,
            };
            let (key, blueprint) = s.next_ticket_key();
            let author = Some(ctx.me(s));
            let at = s.new_item(Some(key.clone()), blueprint, author, ctx.now);
            let item = &mut s.items[at];
            item.title = new.title.clone();
            item.text = text;
            item.text_changed();
            item.markers = new.markers.clone();
            item.kind = new.kind.clone();
            item.priority = new.priority;
            item.target = new.target.clone();
            for m in &new.marks {
                if s.items[at].put_mark(m) {
                    event(s, at, ctx, Happened::Marked(m.clone()));
                }
            }
            if let Some(p) = parent {
                s.items[p].parts.push(key.clone());
                if let Some(of) = s.items[p].ticket.clone() {
                    let by = Some(ctx.me(s));
                    s.record_part(&of, &key, true, by, ctx.now);
                }
            }
            ctx.wrote(s, Write::FileTicket(new.clone()));
            let link = s.ticket_link(&key);
            Ok(Posted { id: key, link })
        })
    }

    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since_rev: &crate::Revision,
    ) -> Got<WebLink> {
        self.write(Op::Tickets(TicketsOp::Edit), |s, ctx| {
            ctx.text_alone(markers.set.is_empty() && markers.drop.is_empty())?;
            markers.check()?;
            let at = at_ticket(s, key)?;
            ctx.own(s, s.items[at].author.as_ref())?;
            if revision(s.items[at].revision) != *since_rev {
                return Err(Outcome::Conflict(crate::Lost::Changed));
            }
            let me = ctx.me(s);
            if let Some(t) = title {
                if s.items[at].title != t {
                    let from = std::mem::replace(&mut s.items[at].title, t.to_string());
                    s.items[at].history.push(TicketEvent {
                        what: Happened::Retitled {
                            from,
                            to: t.to_string(),
                        },
                        by: Some(me.clone()),
                        at: Some(ctx.now),
                        mark_id: None,
                        event_id: None,
                    });
                }
            }
            let item = &mut s.items[at];
            if let Some(t) = text {
                item.text = t.to_string();
            }
            if text.is_some() || *markers != MarkerEdit::default() {
                item.text_changed();
            }
            edit_markers(&mut item.markers, markers);
            item.editor = Some(me.clone());
            item.edited = Some(ctx.now);
            item.body_edits.push(Edit {
                by: Some(me),
                at: ctx.now,
                after: item.text.clone(),
                markers: item.markers.clone(),
            });
            s.touch(at, ctx.now);
            ctx.wrote(
                s,
                Write::EditTicket {
                    ticket: key.clone(),
                    title: title.map(str::to_string),
                    text: text.map(|t| crate::Body::Text(t.to_string())),
                    markers: markers.clone(),
                    since: since_rev.clone(),
                },
            );
            Ok(s.ticket_link(key))
        })
    }

    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        self.write(Op::Tickets(TicketsOp::SetKind), |s, ctx| {
            if kind == Some(&Kind::Unknown) {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            let at = at_ticket(s, key)?;
            if s.items[at].kind.as_ref() != kind {
                s.items[at].kind = kind.cloned();
                event(s, at, ctx, Happened::Kind(kind.cloned()));
            }
            ctx.wrote(
                s,
                Write::SetKind {
                    ticket: key.clone(),
                    kind: kind.cloned(),
                },
            );
            Ok(())
        })
    }

    /// A ticket that would wait on itself, at any remove, is
    /// `Refused(Cycle)`. A split world's tickets cannot wait on a change.
    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.write(Op::Tickets(TicketsOp::WaitOn), |s, ctx| {
            let at = at_ticket(s, key)?;
            match on {
                Item::Ticket(k) => {
                    at_ticket(s, k)?;
                    if waits_on(s, k, key) {
                        return Err(Outcome::Refused(Refusal::Cycle));
                    }
                }
                Item::Change(no) => {
                    if s.layout == Layout::Split {
                        return Err(Outcome::Refused(Refusal::Unsupported));
                    }
                    s.change_at(*no).ok_or(Outcome::NotFound)?;
                }
            }
            if !s.items[at].blockers.contains(on) {
                s.items[at].blockers.push(on.clone());
                event(s, at, ctx, Happened::BlockerAdded(Ref::Here(on.clone())));
            }
            ctx.wrote(
                s,
                Write::WaitOn {
                    ticket: key.clone(),
                    on: on.clone(),
                },
            );
            Ok(())
        })
    }

    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.write(Op::Tickets(TicketsOp::StopWaiting), |s, ctx| {
            let at = at_ticket(s, key)?;
            if let Some(i) = s.items[at].blockers.iter().position(|b| b == on) {
                s.items[at].blockers.remove(i);
                event(s, at, ctx, Happened::BlockerRemoved(Ref::Here(on.clone())));
            }
            ctx.wrote(
                s,
                Write::StopWaiting {
                    ticket: key.clone(),
                    on: on.clone(),
                },
            );
            Ok(())
        })
    }

    /// An account the world will not assign is `Refused(Invalid)`.
    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did {
        self.write(Op::Tickets(TicketsOp::Assign), |s, ctx| {
            let at = at_ticket(s, key)?;
            let login = match s.login_of(who, ctx.realm) {
                Some(a) if a.assignable => a.login.clone(),
                _ => return Err(Outcome::Refused(Refusal::Invalid)),
            };
            let account = s.account(&login, ctx.realm);
            if !s.items[at].assignees.contains(&account) {
                s.items[at].assignees.push(account.clone());
                event(s, at, ctx, Happened::Assigned(account));
            }
            ctx.wrote(
                s,
                Write::Assign {
                    ticket: key.clone(),
                    who: who.clone(),
                },
            );
            Ok(())
        })
    }

    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.write(Op::Tickets(TicketsOp::AddPart), |s, ctx| {
            let at = at_ticket(s, parent)?;
            at_ticket(s, child)?;
            if part_of(s, child, parent) {
                return Err(Outcome::Refused(Refusal::Cycle));
            }
            // A part has one parent: another parent's is never moved.
            let elsewhere = s
                .items
                .iter()
                .enumerate()
                .any(|(i, item)| i != at && item.parts.contains(child));
            if elsewhere {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            if !s.items[at].parts.contains(child) {
                s.items[at].parts.push(child.clone());
                let by = Some(ctx.me(s));
                s.record_part(parent, child, true, by, ctx.now);
                s.touch(at, ctx.now);
            }
            ctx.wrote(
                s,
                Write::AddPart {
                    parent: parent.clone(),
                    child: child.clone(),
                },
            );
            Ok(())
        })
    }

    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        self.write(Op::Tickets(TicketsOp::NewTarget), |s, ctx| {
            let id = TargetId::new(s.fresh_id("target"));
            s.targets.push(Target {
                id: id.clone(),
                title: title.to_string(),
                due,
                created: ctx.now,
                open: true,
                open_count: 0,
                closed_count: 0,
            });
            s.bump();
            ctx.wrote(
                s,
                Write::NewTarget {
                    title: title.to_string(),
                    due,
                },
            );
            Ok(id)
        })
    }

    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.write(Op::Tickets(TicketsOp::EditTarget), |s, ctx| {
            let t = s
                .targets
                .iter_mut()
                .find(|t| t.id == *id)
                .ok_or(Outcome::NotFound)?;
            match edit {
                TargetEdit::Retitle(title) => t.title = title.clone(),
                TargetEdit::Due(due) => t.due = *due,
                TargetEdit::Close => t.open = false,
                TargetEdit::Reopen => t.open = true,
            }
            s.bump();
            ctx.wrote(
                s,
                Write::EditTarget {
                    id: id.clone(),
                    edit: edit.clone(),
                },
            );
            Ok(())
        })
    }

    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        self.write(Op::Tickets(TicketsOp::SetTarget), |s, ctx| {
            let at = at_ticket(s, key)?;
            if let Some(t) = target {
                if !s.targets.iter().any(|x| x.id == *t) {
                    return Err(Outcome::NotFound);
                }
            }
            if s.items[at].target.as_ref() != target {
                s.items[at].target = target.cloned();
                event(s, at, ctx, Happened::Targeted(target.cloned()));
            }
            ctx.wrote(
                s,
                Write::SetTarget {
                    ticket: key.clone(),
                    target: target.cloned(),
                },
            );
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::fake::{FakeSite, World};
    use crate::{Act, Actor, At, Bound, Caller, Happened, Mark, Scope, Site, Window};

    /// Seeded by `act`, `marked` and `events`, or written through the
    /// handle, a mark event has an id of its own; `event` seeds one as
    /// given, with none.
    #[test]
    fn every_mark_event_the_fake_makes_has_an_id_of_its_own() {
        for w in [World::same_item(), World::split()] {
            let w = w
                .ticket(1, |t| t.title("a").act(Act::Approve, "alice"))
                .ticket(2, |t| {
                    t.title("b")
                        .marked(Mark::Epic, "bob")
                        .events(2, At::new(1_000))
                })
                .ticket(3, |t| {
                    t.title("c")
                        .event(Happened::Marked(Mark::Epic), Some("carol"), None)
                });
            let site = FakeSite::new(&w);
            let mut h = site
                .ticket_writes(&Actor::Ours(Scope::Full), Caller::new("test.fake"))
                .unwrap();
            let ready = Mark::Act(Act::Approve);
            for n in [1, 2] {
                h.mark(&w.key(n), &ready).unwrap();
                h.unmark(&w.key(n), &ready).unwrap();
                h.mark(&w.key(n), &Mark::Epic).unwrap();
            }
            let whole = Window::Whole(Bound::new(100).unwrap());
            let mut marks = |n| {
                let history = h.history(&w.key(n), whole, None).unwrap();
                history
                    .items
                    .into_iter()
                    .filter(|e| matches!(e.what, Happened::Marked(_) | Happened::Unmarked(_)))
                    .map(|e| e.event_id)
                    .collect::<Vec<_>>()
            };
            let (one, two, three) = (marks(1), marks(2), marks(3));
            // A mark put on that is on already makes no event.
            assert_eq!([one.len(), two.len()], [3, 5], "{one:?} {two:?}");
            let ids: Vec<_> = one
                .into_iter()
                .chain(two)
                .map(|id| id.expect("a mark event's id"))
                .collect();
            let mut distinct = ids.clone();
            distinct.sort();
            distinct.dedup();
            assert_eq!(distinct.len(), ids.len(), "{ids:?}");
            assert_eq!(three, [None]);
        }
    }

    /// `seeded` keeps the event as the test gave it: its account and that
    /// account's id, its time, its own id and its mark's id.
    #[test]
    fn a_seeded_event_reads_back_as_given() {
        use crate::{Account, AccountId, AccountKind, EventId, Login, MarkId, Realm};
        let mut a = Account::new(Realm::CodeHost, Login::new("ann"), AccountKind::Person);
        a.id = Some(AccountId::new("101"));
        let mut e = crate::TicketEvent::new(Happened::Marked(Mark::Act(Act::Approve)));
        e.by = Some(a);
        e.at = Some(At::new(1_000));
        e.event_id = Some(EventId::new("LE_one"));
        e.mark_id = Some(MarkId::new("LA_ready"));
        let bare = crate::TicketEvent::new(Happened::Unmarked(Mark::Act(Act::Approve)));
        for w in [World::same_item(), World::split()] {
            let w = w.ticket(1, |t| t.title("a").seeded(e.clone()).seeded(bare.clone()));
            let site = FakeSite::new(&w);
            let mut h = site
                .tickets(&Actor::Ours(Scope::Full), Caller::new("test.fake"))
                .unwrap();
            let whole = Window::Whole(Bound::new(100).unwrap());
            let got = h.history(&w.key(1), whole, None).unwrap();
            assert_eq!(got.items, [e.clone(), bare.clone()]);
        }
    }

    /// A site's board answer names every label it carries, so a digest
    /// names every mark it carries with a board id: the seeded id where
    /// a test seeded one, and the label's own name as `LA_<name>`
    /// otherwise, as the stubs and hand-made answers give them (#4050).
    #[test]
    fn every_mark_a_digest_carries_names_its_board_id() {
        use crate::{Filter, MarkHeld, MarkId};
        let ready = Mark::Act(Act::Approve);
        let w = World::new()
            .ticket(1, |t| t.title("a").mark(ready.clone()))
            .ticket(2, |t| t.title("b").mark(Mark::Epic));
        w.board_id(&ready, "LE_seeded");
        let site = FakeSite::new(&w);
        let mut h = site
            .tickets(&Actor::Ours(Scope::Full), Caller::new("test.fake"))
            .unwrap();
        let all = h
            .list(&Filter::default(), Bound::new(100).unwrap())
            .unwrap();
        let held = |n: u64| {
            all.items()
                .iter()
                .find(|d| d.key == w.key(n))
                .expect("the ticket is listed")
                .marks_held
                .clone()
        };
        assert_eq!(
            held(1),
            [MarkHeld::new(ready.clone(), MarkId::new("LE_seeded"))]
        );
        assert_eq!(
            held(2),
            [MarkHeld::new(Mark::Epic, MarkId::new("LA_mark:epic"))]
        );
    }

    /// The explicit clear, and its scope: the digest reads take a mark
    /// the board answers with no id, as the site's digest reads parse
    /// such an answer, the name kept and no id held. The four reads
    /// named here pin that scope: the refusal is the board read's own,
    /// nowhere else (#4050).
    #[test]
    fn a_cleared_board_id_refuses_only_the_board_read() {
        use crate::{CloseReason, Filter};
        let ready = Mark::Act(Act::Approve);
        let w = World::new().ticket(1, |t| t.title("a").mark(ready.clone()));
        w.unseed_board_id(&ready);
        let site = FakeSite::new(&w);
        let mut h = site
            .tickets(&Actor::Ours(Scope::Full), Caller::new("test.fake"))
            .unwrap();
        let listed = h
            .list(&Filter::default(), Bound::new(100).unwrap())
            .unwrap();
        let d = listed
            .items()
            .iter()
            .find(|d| d.key == w.key(1))
            .expect("list takes the item");
        assert!(d.marks.contains(&ready), "the name is kept");
        assert!(
            !d.marks_held.iter().any(|held| held.mark == ready),
            "the read holds no id for a mark that has none"
        );
        let recent = h
            .recent(&Filter::default(), std::num::NonZeroU32::new(10).unwrap())
            .unwrap();
        assert!(
            recent.items.iter().any(|d| d.key == w.key(1)),
            "recent takes the item"
        );
        let (key, got) = h.several_with_closers(&[w.key(1)]).remove(0);
        assert_eq!(key, w.key(1));
        got.expect("several_with_closers takes the item");
        site.ticket_writes(&Actor::Ours(Scope::Full), Caller::new("test.write"))
            .unwrap()
            .close(&w.key(1), &CloseReason::Done)
            .unwrap();
        let closed = h
            .closed_since(&Filter::default(), At::new(0), Bound::new(100).unwrap())
            .unwrap();
        assert!(
            closed.items().iter().any(|c| c.digest.key == w.key(1)),
            "closed_since takes the item"
        );
    }

    /// The board's own read is the one that refuses: the ticket that
    /// carries a named mark with no id is refused for its own key, as
    /// the site's board read refuses it, and the rest of the page
    /// stands (#4050).
    #[test]
    fn the_board_read_refuses_a_ticket_with_a_cleared_board_id() {
        use crate::{BoardAsk, Depth, Outcome, Unread};
        let ready = Mark::Act(Act::Approve);
        let plan = Mark::Act(Act::Plan);
        let w = World::new()
            .ticket(1, |t| t.title("a").mark(ready.clone()))
            .ticket(2, |t| t.title("b").mark(plan));
        w.unseed_board_id(&ready);
        let site = FakeSite::new(&w);
        let mut b = site
            .board(&Actor::Ours(Scope::Full), Caller::new("test.fake"))
            .unwrap();
        let work = b
            .open_work(
                &BoardAsk::new(Depth::Cut { notes: 0 }),
                Bound::new(100).unwrap(),
            )
            .unwrap();
        let refused = work
            .items
            .items()
            .iter()
            .find(|(k, _)| *k == w.key(1))
            .expect("the page names the ticket");
        assert_eq!(
            refused.1.as_ref().err(),
            Some(&Outcome::Unread(Unread::Malformed)),
            "the board read refuses the item, not the page"
        );
        let stands = work
            .items
            .items()
            .iter()
            .find(|(k, _)| *k == w.key(2))
            .expect("the page names the other ticket");
        stands.1.as_ref().expect("the rest of the page stands");
    }
}
