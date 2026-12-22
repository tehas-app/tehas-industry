//! The crossings the `board` resource reaches: what a joined read asks,
//! `board-ask` and `change-ask`, and what it answers, `open-work`,
//! `work-item`, `change-item` and the per item lists, `to` and `from`,
//! beside the tickets', blueprints' and code host's types they hold. What
//! the ports check when a value is made, `from` checks again.

/// The board's types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{
        blueprint, change_digest, change_filter, change_states, changed_file, depth, filter,
        happened_kind, mark, outcome, ticket, ticket_digest, ticket_key, took_change_event,
        took_comment, window,
    };
    use tehas_ports as p;

    pub fn board_ask(v: &p::BoardAsk) -> w::BoardAsk {
        w::BoardAsk {
            depth: depth(&v.depth),
            history: v.history.as_ref().map(window),
            history_by_kind: v
                .history_by_kind
                .iter()
                .map(|(k, win)| (happened_kind(k), window(win)))
                .collect(),
            changes: v
                .changes
                .as_ref()
                .map(|(states, win)| (change_states(states), window(win))),
            filter: filter(&v.filter),
            control: v.control.as_ref().map(ticket_key),
            marks_not_read: v.marks_not_read.iter().map(mark).collect(),
        }
    }

    pub fn change_ask(v: &p::ChangeAsk) -> w::ChangeAsk {
        w::ChangeAsk {
            filter: change_filter(&v.filter),
            files: v.files.map(|b| b.get()),
            closing: v.closing,
            siblings: v.siblings.map(|b| b.get()),
            activity: v.activity.as_ref().map(window),
        }
    }

    pub fn change_item(v: &p::ChangeItem) -> w::ChangeItem {
        w::ChangeItem {
            change: change_digest(&v.change),
            files: v
                .files
                .as_ref()
                .map(|f| f.items().iter().map(changed_file).collect()),
            closing: v
                .closing
                .iter()
                .map(|(b, t)| (blueprint(b), t.as_ref().map(ticket_digest)))
                .collect(),
            siblings: v.siblings.iter().map(change_digest).collect(),
            activity: v.activity.as_ref().map(took_change_event),
        }
    }

    pub fn open_work(v: &p::OpenWork) -> w::OpenWork {
        w::OpenWork {
            items: work_items(&v.items),
            control: v.control.as_ref().map(|c| match c {
                Ok(t) => Ok(ticket(t)),
                Err(o) => Err(outcome(o)),
            }),
        }
    }

    pub fn took_change_digest(v: &p::Took<p::ChangeDigest>) -> w::TookChangeDigest {
        w::TookChangeDigest {
            items: v.items.iter().map(change_digest).collect(),
            more: v.more,
        }
    }

    pub fn work_item(v: &p::WorkItem) -> w::WorkItem {
        w::WorkItem {
            ticket: ticket(&v.ticket),
            notes: took_comment(&v.notes),
            blueprints: v.blueprints.iter().map(blueprint).collect(),
            changes: took_change_digest(&v.changes),
        }
    }

    /// Each item of a per item read, with its own answer.
    pub fn work_items(
        v: &p::Whole<(p::TicketKey, p::Got<p::WorkItem>)>,
    ) -> Vec<(w::TicketKey, Result<w::WorkItem, w::Outcome>)> {
        v.items()
            .iter()
            .map(|(k, item)| {
                let item = match item {
                    Ok(i) => Ok(work_item(i)),
                    Err(o) => Err(outcome(o)),
                };
                (ticket_key(k), item)
            })
            .collect()
    }
}

/// The board's types read back, each checked against what the ports' own
/// constructors demand.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{
        blueprint, change_digest, change_filter, change_states, changed_file, depth, filter,
        happened_kind, list, mark, outcome, ticket, ticket_digest, ticket_key, took_change_event,
        took_comment, whole, window, MALFORMED,
    };
    use tehas_ports as p;

    fn bound(b: u32) -> p::Got<p::Bound> {
        p::Bound::new(b).ok_or(MALFORMED)
    }

    pub fn board_ask(v: w::BoardAsk) -> p::Got<p::BoardAsk> {
        let mut out = p::BoardAsk::new(depth(v.depth)?);
        out.history = v.history.map(window).transpose()?;
        out.history_by_kind = list(v.history_by_kind, |(k, win)| {
            Ok((happened_kind(k)?, window(win)?))
        })?;
        out.changes = v
            .changes
            .map(|(states, win)| Ok((change_states(states)?, window(win)?)))
            .transpose()?;
        out.filter = filter(v.filter)?;
        out.control = v.control.map(ticket_key).transpose()?;
        out.marks_not_read = list(v.marks_not_read, mark)?;
        Ok(out)
    }

    pub fn change_ask(v: w::ChangeAsk) -> p::Got<p::ChangeAsk> {
        Ok(p::ChangeAsk {
            filter: change_filter(v.filter)?,
            files: v.files.map(bound).transpose()?,
            closing: v.closing,
            siblings: v.siblings.map(bound).transpose()?,
            activity: v.activity.map(window).transpose()?,
        })
    }

    pub fn change_item(v: w::ChangeItem) -> p::Got<p::ChangeItem> {
        let mut out = p::ChangeItem::new(change_digest(v.change)?);
        out.files = v.files.map(|f| whole(f, changed_file)).transpose()?;
        out.closing = list(v.closing, |(b, t)| {
            Ok((blueprint(b)?, t.map(ticket_digest).transpose()?))
        })?;
        out.siblings = list(v.siblings, change_digest)?;
        out.activity = v.activity.map(took_change_event).transpose()?;
        Ok(out)
    }

    pub fn open_work(v: w::OpenWork) -> p::Got<p::OpenWork> {
        let mut out = p::OpenWork::default();
        out.items = work_items(v.items)?;
        out.control = v.control.map(|c| match c {
            Ok(t) => ticket(t),
            Err(o) => Err(outcome(o)),
        });
        Ok(out)
    }

    pub fn took_change_digest(v: w::TookChangeDigest) -> p::Got<p::Took<p::ChangeDigest>> {
        let mut out = p::Took::<p::ChangeDigest>::default();
        out.items = list(v.items, change_digest)?;
        out.more = v.more;
        Ok(out)
    }

    pub fn work_item(v: w::WorkItem) -> p::Got<p::WorkItem> {
        let mut out = p::WorkItem::new(ticket(v.ticket)?);
        out.notes = took_comment(v.notes)?;
        out.blueprints = list(v.blueprints, blueprint)?;
        out.changes = took_change_digest(v.changes)?;
        Ok(out)
    }

    /// Each item of a per item read, with its own answer. A key that does
    /// not read fails the list; an item that does not read fails alone, as
    /// `Unread(Malformed)`, as an item past its bound fails alone.
    pub fn work_items(
        v: Vec<(w::TicketKey, Result<w::WorkItem, w::Outcome>)>,
    ) -> p::Got<p::Whole<(p::TicketKey, p::Got<p::WorkItem>)>> {
        whole(v, |(k, item)| {
            Ok((ticket_key(k)?, item.map_err(outcome).and_then(work_item)))
        })
    }
}

/// Both sides of each board crossing, pinned by literal value: what the
/// host sends is the world's value written out here, and what it reads
/// back is the ports' value written out here, not only a round trip
/// through this module.
#[cfg(test)]
mod tests {
    use super::{from, to};
    use crate::bindings::tehas::adapter::outcome as w;
    use std::num::{NonZeroU32, NonZeroU64};
    use tehas_ports as p;

    fn key(n: u64) -> p::TicketKey {
        p::TicketKey::Number(NonZeroU64::new(n).unwrap())
    }

    fn bound(n: u32) -> p::Bound {
        p::Bound::new(n).unwrap()
    }

    fn ask() -> p::BoardAsk {
        let mut ask = p::BoardAsk::new(p::Depth::Last {
            notes: NonZeroU32::new(3).unwrap(),
        });
        ask.history = Some(p::Window::Whole(bound(7)));
        ask.history_by_kind = vec![
            (p::HappenedKind::Marked, p::Window::Whole(bound(50))),
            (
                p::HappenedKind::Retitled,
                p::Window::Last(NonZeroU32::new(2).unwrap()),
            ),
        ];
        ask.changes = Some((
            p::ChangeStates::Open,
            p::Window::Last(NonZeroU32::new(5).unwrap()),
        ));
        ask.control = Some(key(9));
        ask.marks_not_read = vec![p::Mark::Epic];
        ask
    }

    fn w_ask() -> w::BoardAsk {
        w::BoardAsk {
            depth: w::Depth::Last(w::DepthLast { notes: 3 }),
            history: Some(w::Window::Whole(7)),
            history_by_kind: vec![
                (w::HappenedKind::Marked, w::Window::Whole(50)),
                (w::HappenedKind::Retitled, w::Window::Last(2)),
            ],
            changes: Some((w::ChangeStates::Open, w::Window::Last(5))),
            filter: to_filter(&p::Filter::default()),
            control: Some(w::TicketKey::Number("9".into())),
            marks_not_read: vec![w::Mark::Epic],
        }
    }

    fn to_filter(f: &p::Filter) -> w::Filter {
        crate::cross::to::filter(f)
    }

    #[test]
    fn a_board_ask_crosses_as_its_literal_value_both_ways() {
        assert_eq!(to::board_ask(&ask()), w_ask());
        assert_eq!(from::board_ask(w_ask()), Ok(ask()));
        let bare = p::BoardAsk::new(p::Depth::Cut { notes: 0 });
        let w_bare = w::BoardAsk {
            depth: w::Depth::Cut(w::DepthCut { notes: 0 }),
            history: None,
            history_by_kind: vec![],
            changes: None,
            filter: to_filter(&p::Filter::default()),
            control: None,
            marks_not_read: vec![],
        };
        assert_eq!(to::board_ask(&bare), w_bare);
        assert_eq!(from::board_ask(w_bare), Ok(bare));
    }

    #[test]
    fn a_change_ask_crosses_as_its_literal_value_both_ways() {
        let ask = p::ChangeAsk {
            filter: p::ChangeFilter::default(),
            files: Some(bound(20)),
            closing: true,
            siblings: Some(bound(4)),
            activity: Some(p::Window::Last(NonZeroU32::new(50).unwrap())),
        };
        let lit = w::ChangeAsk {
            filter: crate::cross::to::change_filter(&p::ChangeFilter::default()),
            files: Some(20),
            closing: true,
            siblings: Some(4),
            activity: Some(w::Window::Last(50)),
        };
        assert_eq!(to::change_ask(&ask), lit);
        assert_eq!(from::change_ask(lit), Ok(ask));
        let none = p::ChangeAsk {
            filter: p::ChangeFilter::default(),
            files: None,
            closing: false,
            siblings: None,
            activity: None,
        };
        let lit = w::ChangeAsk {
            filter: crate::cross::to::change_filter(&p::ChangeFilter::default()),
            files: None,
            closing: false,
            siblings: None,
            activity: None,
        };
        assert_eq!(to::change_ask(&none), lit);
        assert_eq!(from::change_ask(lit), Ok(none));
    }

    /// The open work's items keep each one's own answer, in order, and the
    /// control ticket its own.
    #[test]
    fn open_work_crosses_each_items_own_answer_as_its_literal_value() {
        let mut work = p::OpenWork::default();
        work.items = p::Whole::new(vec![
            (key(3), Err(p::Outcome::Unread(p::Unread::Cut))),
            (key(1), Err(p::Outcome::NotFound)),
        ]);
        work.control = Some(Err(p::Outcome::Forbidden));
        let lit = w::OpenWork {
            items: vec![
                (
                    w::TicketKey::Number("3".into()),
                    Err(w::Outcome::Unread(w::Unread::Cut)),
                ),
                (w::TicketKey::Number("1".into()), Err(w::Outcome::NotFound)),
            ],
            control: Some(Err(w::Outcome::Forbidden)),
        };
        assert_eq!(to::open_work(&work), lit);
        assert_eq!(from::open_work(lit), Ok(work));
        let empty = w::OpenWork {
            items: vec![],
            control: None,
        };
        assert_eq!(to::open_work(&p::OpenWork::default()), empty);
        assert_eq!(from::open_work(empty), Ok(p::OpenWork::default()));
    }

    /// A work item's own lists cross as written: the notes, blueprints and
    /// changes the ask did not read, empty with `more`.
    #[test]
    fn a_work_item_crosses_as_its_literal_value_both_ways() {
        let w_ = p::fake::World::same_item().ticket(1, |t| t.title("one"));
        let site = p::fake::FakeSite::new(&w_);
        let mut t =
            p::Site::tickets(&site, &p::Actor::Ours(p::Scope::Full), p::Caller::new("t")).unwrap();
        let ticket = t.ticket(&key(1), p::Depth::All, None).unwrap();
        // The fake answers its tickets with the author's standing in the
        // digest beside the author, and the crossings below carry it
        // whole: `to` writes it into the digest record the world holds,
        // `from` reads it back, and the round trip keeps the standing in
        // the digest.
        assert_eq!(
            ticket.digest.author_relation,
            Some(p::Relation::Outside),
            "the fake fills its own author's standing"
        );
        let mut item = p::WorkItem::new(ticket.clone());
        item.notes.items = vec![];
        item.notes.more = true;
        item.changes.items = vec![];
        item.changes.more = true;
        let lit = w::WorkItem {
            ticket: crate::cross::to::ticket(&ticket),
            notes: w::TookComment {
                items: vec![],
                more: true,
            },
            blueprints: vec![],
            changes: w::TookChangeDigest {
                items: vec![],
                more: true,
            },
        };
        assert_eq!(to::work_item(&item), lit);
        // The fake's ticket is the factory's: ours where the read knows
        // the bot id.
        let _bot = crate::cross::from::bot(std::num::NonZeroU64::new(p::fake::FACTORY_ID));
        assert_eq!(from::work_item(lit.clone()), Ok(item.clone()));
        let items = p::Whole::new(vec![
            (key(1), Ok(item)),
            (key(2), Err(p::Outcome::NotFound)),
        ]);
        let lits = vec![
            (w::TicketKey::Number("1".into()), Ok(lit)),
            (w::TicketKey::Number("2".into()), Err(w::Outcome::NotFound)),
        ];
        assert_eq!(to::work_items(&items), lits);
        assert_eq!(from::work_items(lits), Ok(items));
    }

    /// What the board reads back keeps the ports' rules: a bound of 0, a
    /// window of 0 and a key of 0 are malformed, failing the read; an item
    /// that does not read fails alone.
    #[test]
    fn a_board_value_that_does_not_read_is_malformed() {
        let malformed = p::Outcome::Unread(p::Unread::Malformed);
        let mut bad = w_ask();
        bad.history = Some(w::Window::Whole(0));
        assert_eq!(from::board_ask(bad).map(drop), Err(malformed.clone()));
        let mut bad = w_ask();
        bad.control = Some(w::TicketKey::Number("0".into()));
        assert_eq!(from::board_ask(bad).map(drop), Err(malformed.clone()));
        let bad = w::ChangeAsk {
            filter: crate::cross::to::change_filter(&p::ChangeFilter::default()),
            files: Some(0),
            closing: false,
            siblings: None,
            activity: None,
        };
        assert_eq!(from::change_ask(bad).map(drop), Err(malformed.clone()));
        let bad_key = vec![(w::TicketKey::Number("0".into()), Err(w::Outcome::NotFound))];
        assert_eq!(from::work_items(bad_key).map(drop), Err(malformed.clone()));
        let w_ = p::fake::World::same_item().ticket(1, |t| t.title("one"));
        let site = p::fake::FakeSite::new(&w_);
        let mut t =
            p::Site::tickets(&site, &p::Actor::Ours(p::Scope::Full), p::Caller::new("t")).unwrap();
        let ticket = t.ticket(&key(1), p::Depth::All, None).unwrap();
        let mut broken = to::work_item(&p::WorkItem::new(ticket));
        broken.ticket.digest.link = "not a link".into();
        let read = from::work_items(vec![
            (w::TicketKey::Number("1".into()), Ok(broken)),
            (w::TicketKey::Number("2".into()), Err(w::Outcome::NotFound)),
        ])
        .unwrap()
        .into_items();
        assert_eq!(read[0], (key(1), Err(malformed)));
        assert_eq!(read[1], (key(2), Err(p::Outcome::NotFound)));
    }
}
