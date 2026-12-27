//! The laws every adapter and fake passes, as functions over the traits.
//! Each takes the handles to test and the fixture it reads (items the
//! fixture project holds, a hook that does what no port does, such as a
//! push), and answers `Ok` or what it found broken. A law makes no effect
//! of its own and reads no clock: the time it is given is the caller's.
//!
//! A law that reads a marker's text form (a quoted marker, a bad field,
//! leading zeros, a bare marker) checks what the port answers for a
//! fixture item whose text the adapter's recorded sample holds; the fake
//! holds markers beside its text, so over the fake those laws check that
//! what was put in is read back.
//!
//! An adapter runs the laws over recorded replays of the fixture project,
//! so every answer is fixed. Run live, a hook that changes the site (a
//! push, a write elsewhere) waits until the site shows the change before
//! it returns: a search and a change's head lag behind a push.

use serde::{Deserialize, Serialize};

/// What a law answers: `Ok`, or what it found broken.
pub type Law = Result<(), Broken>;

/// A law found broken: which, and what it saw.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Broken {
    /// The law's name, its path under `laws`.
    pub law: String,
    /// What it saw, in our words.
    pub what: String,
}

fn broken(law: &str, what: impl Into<String>) -> Law {
    Err(Broken {
        law: law.to_string(),
        what: what.into(),
    })
}

fn hold(cond: bool, law: &str, what: impl FnOnce() -> String) -> Law {
    if cond {
        Ok(())
    } else {
        broken(law, what())
    }
}

/// The notices a sink was told, oldest first, as a law reads them: the
/// fake's `NoticeLog`, or a consumer's own sink.
pub trait Told {
    /// Every notice told so far, oldest first.
    fn told(&self) -> Vec<crate::Notice>;
}

/// What a token store was asked to keep, oldest first, as a law reads it:
/// the fake's `MemoryTokens`, or a consumer's own store.
pub trait TokenLog {
    /// Each `Covers` and scope a token was kept under, oldest first.
    fn kept(&self) -> Vec<(crate::Covers, crate::Scope)>;
}

/// The value of an answer, or the law broken by its outcome.
fn got<T>(law: &str, what: &str, answer: crate::Got<T>) -> Result<T, Broken> {
    answer.map_err(|o| Broken {
        law: law.to_string(),
        what: format!("{what}: {}", o.line()),
    })
}

/// Laws of the tickets port.
pub mod tickets {
    use super::{got, hold, Broken, Law};
    use std::num::NonZeroU32;

    use crate::{
        AccountId, At, Bound, CloseReason, Depth, Filter, Mark, MarkHeld, Outcome, Ref, Refusal,
        Sent, TicketDigest, TicketKey, TicketState, TicketWrites, Tickets, Took, WithCloser,
        Within,
    };

    /// A part of this project reads with its own title and its own
    /// link: both agree with the digest of the part's own ticket.
    /// `key` holds `part` as a part; the fixture holds both.
    pub fn a_part_has_its_own_title(t: &mut dyn Tickets, key: &TicketKey, part: &TicketKey) -> Law {
        const LAW: &str = "tickets::a_part_has_its_own_title";
        let parts = got(LAW, "the parts", t.parts(key))?.into_items();
        let held = match parts.iter().find(|p| p.key == Ref::Here(part.clone())) {
            Some(p) => p,
            None => {
                return super::broken(
                    LAW,
                    format!("the parts of {key:?} are {parts:?}, without {part:?}"),
                )
            }
        };
        let answers = t.several(std::slice::from_ref(part));
        let digest = match answers.into_iter().next() {
            Some((_, Ok(d))) => d,
            Some((_, Err(o))) => {
                return super::broken(LAW, format!("the part's own read answered {}", o.line()))
            }
            None => return super::broken(LAW, "the part was not answered"),
        };
        hold(
            held.title.as_deref() == Some(digest.title.as_str()),
            LAW,
            || {
                format!(
                    "the part reads titled {:?}, its ticket {:?}",
                    held.title, digest.title
                )
            },
        )?;
        hold(held.link.as_ref() == Some(&digest.link), LAW, || {
            format!(
                "the part reads linked {:?}, its ticket {:?}",
                held.link, digest.link
            )
        })
    }

    /// A newest-first page against the whole list it is cut from: each
    /// held once and listed, `updated` never rising, none left out newer
    /// than the last held, as many as fit, and `more` exactly when some
    /// were left out.
    fn newest_of(
        law: &str,
        page: &Took<TicketDigest>,
        whole: &[TicketDigest],
        first: NonZeroU32,
    ) -> super::Law {
        let n = first.get() as usize;
        let held: Vec<&TicketKey> = page.items.iter().map(|d| &d.key).collect();
        hold(
            page.items.len() == whole.len().min(n) && page.more == (whole.len() > n),
            law,
            || {
                format!(
                    "{} held, more {}, of {} with room for {n}",
                    page.items.len(),
                    page.more,
                    whole.len()
                )
            },
        )?;
        hold(
            page.items.windows(2).all(|w| w[0].updated >= w[1].updated),
            law,
            || format!("not newest updated first: {held:?}"),
        )?;
        for d in &page.items {
            hold(
                whole.iter().filter(|w| w.key == d.key).count() == 1,
                law,
                || format!("{:?} is not once in the list", d.key),
            )?;
            hold(
                held.iter().filter(|k| ***k == d.key).count() == 1,
                law,
                || format!("{:?} is held twice", d.key),
            )?;
        }
        if let Some(last) = page.items.last() {
            let newer = whole
                .iter()
                .find(|w| !held.contains(&&w.key) && w.updated > last.updated);
            hold(newer.is_none(), law, || {
                format!("{newer:?} is left out, newer than the last held")
            })?;
        }
        Ok(())
    }

    /// `recent` holds the newest `first` tickets the filter takes, newest
    /// `updated` first, with `more` exact, as the whole list orders them.
    /// The fixture holds more tickets than `first` that `filter` takes,
    /// with more than one `updated`, within `bound`.
    pub fn recent_is_newest_updated_first(
        h: &mut dyn Tickets,
        filter: &Filter,
        first: NonZeroU32,
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::recent_is_newest_updated_first";
        let whole = got(LAW, "the list", h.list(filter, bound))?.into_items();
        let page = got(LAW, "recent", h.recent(filter, first))?;
        newest_of(LAW, &page, &whole, first)?;
        let room = NonZeroU32::new(bound.get()).unwrap_or(first);
        let all = got(LAW, "recent, all of it", h.recent(filter, room))?;
        newest_of(LAW, &all, &whole, room)
    }

    /// `count` is the length of the list the filter takes, for each
    /// filter. The fixture's lists fit in `bound`, and its site's count can
    /// express each filter.
    pub fn count_is_the_lists_length(h: &mut dyn Tickets, filters: &[Filter], bound: Bound) -> Law {
        const LAW: &str = "tickets::count_is_the_lists_length";
        for f in filters {
            let listed = got(LAW, "the list", h.list(f, bound))?.into_items().len() as u64;
            let counted = got(LAW, "count", h.count(f))?;
            hold(counted == listed, LAW, || {
                format!("{f:?} counts {counted}, its list holds {listed}")
            })?;
        }
        Ok(())
    }

    /// A filter the site's count cannot express is refused: never a
    /// guess, and never `Unread(Inconsistent)`, which is for an answer
    /// that does not add up. The fixture's site cannot count `filter`.
    /// A refusal is `Refused(Unsupported)`; `Unavailable` with nothing
    /// sent passes for one until tehas-app/tehas-factory#4539 lands the
    /// host's persisted operation gate, the issue that makes this law
    /// require the plugin's own refusal again. `Unavailable` after the
    /// request may have gone out is no refusal.
    pub fn a_count_it_cannot_express_is_refused(h: &mut dyn Tickets, filter: &Filter) -> Law {
        const LAW: &str = "tickets::a_count_it_cannot_express_is_refused";
        let answer = h.count(filter);
        let refused = matches!(
            answer,
            Err(Outcome::Refused(Refusal::Unsupported))
                | Err(Outcome::Unavailable { sent: Sent::No, .. })
        );
        hold(refused, LAW, || {
            format!(
                "{filter:?} counts {answer:?}, and the law waits on \
                 tehas-app/tehas-factory#4539 for the plugin's own refusal"
            )
        })
    }

    /// A ticket's target names the target as `targets` holds it: its id,
    /// its title, whether it is open and its due date, where the read
    /// says. The fixture's `key` has a target.
    pub fn a_ticket_names_its_target_as_targets_does(
        h: &mut dyn Tickets,
        key: &TicketKey,
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::a_ticket_names_its_target_as_targets_does";
        let digest = got(
            LAW,
            "the ticket",
            h.ticket(key, Depth::Cut { notes: 0 }, None),
        )?
        .digest;
        let Some(named) = digest.target else {
            return super::broken(LAW, format!("{key:?} has no target"));
        };
        let targets = got(LAW, "targets", h.targets(bound))?.into_items();
        let Some(t) = targets.iter().find(|t| t.id == named.id) else {
            return super::broken(LAW, format!("{:?} is not among the targets", named.id));
        };
        hold(
            named.title == t.title
                && named.open.is_none_or(|o| o == t.open)
                && (named.due.is_none() || named.due == t.due),
            LAW,
            || format!("{key:?} names {named:?}, targets hold {t:?}"),
        )
    }

    /// `Filter.carrying_any` takes the tickets that carry any one of the
    /// marks: the tickets each mark's own `carrying` list takes, together,
    /// in list order, each once. The fixture
    /// holds tickets of more than one of `marks` within `bound`.
    pub fn carrying_any_takes_any_of_the_marks(
        h: &mut dyn Tickets,
        marks: &[Mark],
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::carrying_any_takes_any_of_the_marks";
        let every = got(LAW, "every ticket", h.list(&Filter::default(), bound))?.into_items();
        let mut keys = Vec::new();
        for m in marks {
            let one = Filter {
                carrying: vec![m.clone()],
                ..Filter::default()
            };
            keys.extend(
                got(LAW, "one mark's list", h.list(&one, bound))?
                    .into_items()
                    .into_iter()
                    .map(|d| d.key),
            );
        }
        let want: Vec<_> = every
            .iter()
            .map(|d| d.key.clone())
            .filter(|k| keys.contains(k))
            .collect();
        let any = Filter {
            carrying_any: marks.to_vec(),
            ..Filter::default()
        };
        let have: Vec<_> = got(LAW, "carrying_any", h.list(&any, bound))?
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        hold(have == want, LAW, || {
            format!("carrying_any took {have:?}, the marks' lists {want:?}")
        })
    }

    /// `Filter.blocker` takes the tickets that wait on the named one: the
    /// items that ticket blocks. These are exactly the tickets whose own
    /// `blockers` read holds the named ticket, the whole list in list
    /// order. The fixture holds `key` blocking at least one of the other
    /// tickets within `bound`, and one ticket that waits on nothing.
    pub fn blocker_takes_the_tickets_it_blocks(
        h: &mut dyn Tickets,
        key: &TicketKey,
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::blocker_takes_the_tickets_it_blocks";
        let every = got(LAW, "every ticket", h.list(&Filter::default(), bound))?.into_items();
        let on = crate::Ref::Here(crate::Item::Ticket(key.clone()));
        let mut want = Vec::new();
        for d in &every {
            let blockers = got(LAW, "the blockers", h.blockers(&d.key))?.into_items();
            if blockers.iter().any(|b| b.on == on) {
                want.push(d.key.clone());
            }
        }
        let one = Filter {
            blocker: Some(key.clone()),
            ..Filter::default()
        };
        let have: Vec<_> = got(LAW, "the blocker list", h.list(&one, bound))?
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        hold(have == want, LAW, || {
            format!("the blocker took {have:?}, the blockers' lists {want:?}")
        })
    }

    /// `Filter.part` takes the tickets that are parts of the named one:
    /// exactly the digests whose `parent` names it, the whole list in
    /// list order. The fixture holds `key` with at least one part within
    /// `bound`, and one ticket that is a part of nothing.
    pub fn part_takes_the_parts_of_it(h: &mut dyn Tickets, key: &TicketKey, bound: Bound) -> Law {
        const LAW: &str = "tickets::part_takes_the_parts_of_it";
        let every = got(LAW, "every ticket", h.list(&Filter::default(), bound))?.into_items();
        let parent = crate::Ref::Here(key.clone());
        let want: Vec<_> = every
            .iter()
            .filter(|d| d.parent == Some(parent.clone()))
            .map(|d| d.key.clone())
            .collect();
        let one = Filter {
            part: Some(key.clone()),
            ..Filter::default()
        };
        let have: Vec<_> = got(LAW, "the part list", h.list(&one, bound))?
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        hold(have == want, LAW, || {
            format!("the part took {have:?}, the parents say {want:?}")
        })
    }

    /// `Filter.mention` takes the tickets whose text names the ticket:
    /// exactly the tickets the site reads as mentioning it, the whole
    /// list in list order. The fixture holds `key` mentioned by exactly
    /// `mentions` among its tickets within `bound`, and one ticket whose
    /// text names nothing.
    pub fn mention_takes_the_tickets_that_mention_it(
        h: &mut dyn Tickets,
        key: &TicketKey,
        mentions: &[TicketKey],
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::mention_takes_the_tickets_that_mention_it";
        let every = got(LAW, "every ticket", h.list(&Filter::default(), bound))?.into_items();
        let want: Vec<_> = every
            .iter()
            .map(|d| d.key.clone())
            .filter(|k| mentions.contains(k))
            .collect();
        let one = Filter {
            mention: Some(key.clone()),
            ..Filter::default()
        };
        let have: Vec<_> = got(LAW, "the mention list", h.list(&one, bound))?
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        hold(have == want, LAW, || {
            format!("the mention took {have:?}, the fixture names {want:?}")
        })
    }

    /// `marks` names each mark once, each with an id of its own, and a mark
    /// put on through the port is read back in the history with that id,
    /// or with none where the site gives none. The fixture's ticket is open
    /// and does not carry `mark`; the site holds `mark` once it is put on.
    pub fn a_mark_event_names_the_marks_id(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        mark: &Mark,
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::a_mark_event_names_the_marks_id";
        got(LAW, "mark", h.mark(key, mark))?;
        let marks = got(LAW, "marks", h.marks(bound))?.into_items();
        for (i, held) in marks.iter().enumerate() {
            let again = marks[i + 1..]
                .iter()
                .find(|n| n.mark == held.mark || n.id == held.id);
            hold(again.is_none(), LAW, || {
                format!("marks names {held:?} and again {again:?}")
            })?;
        }
        let id = marks.iter().find(|m| m.mark == *mark).map(|m| &m.id);
        hold(id.is_some(), LAW, || format!("marks holds no {mark:?}"))?;
        let only = [crate::HappenedKind::Marked];
        let history = got(
            LAW,
            "the history",
            h.history(key, crate::Window::Whole(bound), Some(&only)),
        )?;
        let event = history
            .items
            .iter()
            .rev()
            .find(|e| e.what == crate::Happened::Marked(mark.clone()));
        let event = match event {
            Some(e) => e,
            None => return super::broken(LAW, format!("no event put {mark:?} on")),
        };
        hold(
            event.mark_id.is_none() || event.mark_id.as_ref() == id,
            LAW,
            || format!("the event names {:?}, marks names {id:?}", event.mark_id),
        )
    }

    /// A mark renamed on the site keeps its id under its new name, and the
    /// event that put it on before the rename names the new name with that
    /// id, or with none where the site gives none. An adapter that makes
    /// the id from the name breaks it: a mark renamed to one of ours would
    /// pass a pin (rule 5). The fixture's ticket is open and does not carry
    /// `from`; the site holds no mark `to`; `rename` renames `from` to `to`
    /// on the site, as a person with its settings does.
    pub fn a_renamed_mark_keeps_its_id(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        from: &Mark,
        to: &Mark,
        bound: Bound,
        rename: &mut dyn FnMut(),
    ) -> Law {
        const LAW: &str = "tickets::a_renamed_mark_keeps_its_id";
        got(LAW, "mark", h.mark(key, from))?;
        let id_of = |marks: &[MarkHeld], m: &Mark| {
            marks.iter().find(|h| h.mark == *m).map(|h| h.id.clone())
        };
        let before = got(LAW, "marks", h.marks(bound))?.into_items();
        let id = match id_of(&before, from) {
            Some(id) => id,
            None => return super::broken(LAW, format!("marks holds no {from:?}")),
        };
        hold(id_of(&before, to).is_none(), LAW, || {
            format!("the site holds {to:?} before the rename")
        })?;
        rename();
        let after = got(LAW, "marks", h.marks(bound))?.into_items();
        hold(id_of(&after, from).is_none(), LAW, || {
            format!("marks still holds {from:?} after the rename")
        })?;
        let now = id_of(&after, to);
        hold(now.as_ref() == Some(&id), LAW, || {
            format!("{to:?} is {now:?} after the rename, {from:?} was {id:?}")
        })?;
        let only = [crate::HappenedKind::Marked];
        let history = got(
            LAW,
            "the history",
            h.history(key, crate::Window::Whole(bound), Some(&only)),
        )?;
        let event = history
            .items
            .iter()
            .rev()
            .find(|e| e.what == crate::Happened::Marked(to.clone()));
        let event = match event {
            Some(e) => e,
            None => return super::broken(LAW, format!("no event names {to:?}")),
        };
        hold(
            event.mark_id.is_none() || event.mark_id.as_ref() == Some(&id),
            LAW,
            || format!("the event names {:?}, the mark is {id:?}", event.mark_id),
        )
    }

    /// A ticket's `parent` names P exactly when `parts(P)` holds it, and
    /// `Ticket.parts` and `Ticket.blockers` are whole at every depth, the
    /// same as `parts` and `blockers` answer, `Depth::Cut` included. The
    /// fixture's `keys` hold a ticket with parts and one with blockers, and
    /// the parent of every ticket among them.
    pub fn a_parent_holds_its_parts(h: &mut dyn Tickets, keys: &[TicketKey]) -> Law {
        const LAW: &str = "tickets::a_parent_holds_its_parts";
        let mut parts_of = Vec::new();
        for k in keys {
            let parts = got(LAW, "parts", h.parts(k))?.into_items();
            let blockers = got(LAW, "blockers", h.blockers(k))?.into_items();
            for depth in [Depth::Cut { notes: 0 }, Depth::All] {
                let t = got(LAW, "the ticket", h.ticket(k, depth, None))?;
                hold(t.parts == parts && t.blockers == blockers, LAW, || {
                    format!("{k:?} at {depth:?} holds parts or blockers apart from the lists")
                })?;
            }
            parts_of.push((k.clone(), parts));
        }
        for (k, answer) in h.several(keys) {
            let d = got(LAW, "several", answer)?;
            let holders: Vec<&TicketKey> = parts_of
                .iter()
                .filter(|(_, parts)| parts.iter().any(|p| p.key == crate::Ref::Here(k.clone())))
                .map(|(p, _)| p)
                .collect();
            let want = holders.first().map(|p| crate::Ref::Here((*p).clone()));
            hold(holders.len() <= 1 && d.parent == want, LAW, || {
                format!(
                    "{k:?}'s parent is {:?}, the parts say {holders:?}",
                    d.parent
                )
            })?;
        }
        Ok(())
    }

    /// One ticket's digest from `several`: the read answering none or
    /// several for one key breaks the law `law` names.
    fn one(h: &mut dyn Tickets, law: &str, key: &TicketKey) -> Result<TicketDigest, Broken> {
        let mut answers = h.several(std::slice::from_ref(key));
        if answers.len() != 1 {
            return Err(Broken {
                law: law.to_string(),
                what: format!("{key:?}: several answers {}", answers.len()),
            });
        }
        let answer = answers
            .pop()
            .map(|(_, a)| a)
            .unwrap_or(Err(Outcome::NotFound));
        got(law, "several", answer)
    }

    /// The stable id a ticket answers for `key` is the same before and
    /// after a move: `move_it` moves the ticket to a new key and answers
    /// it, as the fake's `World::move_ticket` does what no port does. The
    /// digest read after the move reads the moved item at its new key.
    /// Absent is allowed: None before and None after is the same answer.
    /// The fixture holds `key` as a ticket that can be moved.
    pub fn a_stable_id_survives_a_move(
        h: &mut dyn Tickets,
        key: &TicketKey,
        move_it: &mut dyn FnMut(&TicketKey) -> TicketKey,
    ) -> Law {
        const LAW: &str = "tickets::a_stable_id_survives_a_move";
        let before = one(h, LAW, key)?;
        let to = move_it(key);
        let after = one(h, LAW, &to)?;
        hold(before.stable_id == after.stable_id, LAW, || {
            format!(
                "{key:?} moved to {to:?} and its stable id went from {:?} to {:?}",
                before.stable_id, after.stable_id
            )
        })
    }

    /// No two tickets among `keys` answer one stable id: each is held by
    /// at most one item. None is allowed and proves nothing. The fixture
    /// holds `keys` as tickets.
    pub fn stable_ids_are_each_ones(h: &mut dyn Tickets, keys: &[TicketKey]) -> Law {
        const LAW: &str = "tickets::stable_ids_are_each_ones";
        let mut seen: Vec<(crate::StableId, TicketKey)> = Vec::new();
        for (k, answer) in h.several(keys) {
            let d = got(LAW, "several", answer)?;
            if let Some(id) = d.stable_id {
                let shared: Vec<&TicketKey> = seen
                    .iter()
                    .filter(|(s, _)| *s == id)
                    .map(|(_, k)| k)
                    .collect();
                hold(shared.is_empty(), LAW, || {
                    format!("{k:?} shares its stable id with {shared:?}")
                })?;
                seen.push((id, k));
            }
        }
        Ok(())
    }

    /// Every read that builds a ticket's digest names its `parent` as
    /// `parts` does, or refuses: `ticket` at every depth, `several`,
    /// `several_with_closers`, `list` with the default filter within
    /// `bound`, `recent` of `bound`'s size,
    /// `closed_since(since)`, `delta` from the start within `bound`,
    /// `search` of each ticket's title. A read answered
    /// `Refused(_)` holds nothing to check; any other failure breaks the
    /// law. The fixture's `keys` hold the parent of every ticket among
    /// them; a digest of a ticket outside them is not checked.
    pub fn every_digest_answers_parent_or_refuses(
        h: &mut dyn Tickets,
        keys: &[TicketKey],
        since: At,
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::every_digest_answers_parent_or_refuses";
        let first = NonZeroU32::new(bound.get()).unwrap_or(NonZeroU32::MIN);
        let mut parts_of = Vec::new();
        for k in keys {
            parts_of.push((k.clone(), got(LAW, "parts", h.parts(k))?.into_items()));
        }
        let mut digests: Vec<(&str, TicketDigest)> = Vec::new();
        for k in keys {
            for depth in [Depth::Cut { notes: 0 }, Depth::All] {
                if let Some(t) = answered(LAW, "ticket", h.ticket(k, depth, None))? {
                    digests.push(("ticket", t.digest));
                }
            }
        }
        for (_, a) in h.several(keys) {
            if let Some(d) = answered(LAW, "several", a)? {
                digests.push(("several", d));
            }
        }
        for (_, a) in h.several_with_closers(keys) {
            if let Some(w) = answered(LAW, "several_with_closers", a)? {
                digests.push(("several_with_closers", w.digest));
            }
        }
        if let Some(l) = answered(LAW, "list", h.list(&Filter::default(), bound))? {
            digests.extend(l.into_items().into_iter().map(|d| ("list", d)));
        }
        if let Some(t) = answered(LAW, "recent", h.recent(&Filter::default(), first))? {
            digests.extend(t.items.into_iter().map(|d| ("recent", d)));
        }
        if let Some(w) = answered(
            LAW,
            "closed_since",
            h.closed_since(&Filter::default(), since, bound),
        )? {
            digests.extend(
                w.into_items()
                    .into_iter()
                    .map(|c| ("closed_since", c.digest)),
            );
        }
        if let Some(d) = answered(LAW, "delta", h.delta(None, bound))? {
            digests.extend(d.tickets.into_iter().map(|c| ("delta", c.digest)));
        }
        let mut titles = Vec::new();
        for (_, d) in &digests {
            if keys.contains(&d.key) && !titles.contains(&d.title) {
                titles.push(d.title.clone());
            }
        }
        for title in titles {
            let hits = h.search(&title, Within::Titles, None, first);
            if let Some(t) = answered(LAW, "search", hits)? {
                digests.extend(t.items.into_iter().map(|d| ("search", d)));
            }
        }
        for (read, d) in digests.iter().filter(|(_, d)| keys.contains(&d.key)) {
            let want = parts_of
                .iter()
                .find(|(_, parts)| parts.iter().any(|p| p.key == Ref::Here(d.key.clone())))
                .map(|(p, _)| Ref::Here(p.clone()));
            hold(d.parent == want, LAW, || {
                format!(
                    "{read} gave {:?} the parent {:?}, the parts say {want:?}",
                    d.key, d.parent
                )
            })?;
        }
        Ok(())
    }

    /// The value of an answer, None where it was refused, or the law
    /// broken by any other outcome.
    fn answered<T>(law: &str, what: &str, answer: crate::Got<T>) -> Result<Option<T>, Broken> {
        match answer {
            Err(Outcome::Refused(_)) => Ok(None),
            other => got(law, what, other).map(Some),
        }
    }

    /// `labels` holds every label the site holds on a ticket, by the
    /// site's own name and in the site's order, a name no mark can have
    /// among them, and nothing else: in the digest `several` gives, and in
    /// the one `list` gives with the default filter within `bound` for each
    /// ticket of `held` it lists. The fixture's `held` names tickets with
    /// the labels the site holds on each. `labels` is for display alone,
    /// never a decision input (Decided 130).
    pub fn every_label_is_in_labels_in_order(
        h: &mut dyn Tickets,
        held: &[(TicketKey, Vec<String>)],
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::every_label_is_in_labels_in_order";
        let keys: Vec<TicketKey> = held.iter().map(|(k, _)| k.clone()).collect();
        let listed = got(LAW, "the list", h.list(&Filter::default(), bound))?.into_items();
        let several = h.several(&keys);
        for (k, want) in held {
            let (_, answer) = several.iter().find(|(s, _)| s == k).ok_or_else(|| Broken {
                law: LAW.to_string(),
                what: format!("several left {k:?} out"),
            })?;
            let d = got(LAW, "several", answer.clone())?;
            hold(d.labels == *want, LAW, || {
                format!(
                    "several gave {k:?} labels {:?}, the site holds {want:?}",
                    d.labels
                )
            })?;
            for d in listed.iter().filter(|d| d.key == *k) {
                hold(d.labels == *want, LAW, || {
                    format!(
                        "list gave {k:?} labels {:?}, the site holds {want:?}",
                        d.labels
                    )
                })?;
            }
        }
        Ok(())
    }

    /// `kinds` never holds `Kind::Unknown`: a type this copy cannot name
    /// is left out (Decided 120). The fixture's site has a type of a name
    /// no kind can be.
    pub fn kinds_hold_no_unknown(h: &mut dyn Tickets) -> Law {
        const LAW: &str = "tickets::kinds_hold_no_unknown";
        let kinds = got(LAW, "the kinds", h.kinds())?.into_items();
        hold(!kinds.contains(&crate::Kind::Unknown), LAW, || {
            format!("kinds gave {kinds:?}")
        })
    }

    /// `several_with_closers` answers each ticket's digest as `several`
    /// does, with the closer its `Ticket.closer` gives, None while it is
    /// open. The fixture holds `keys`, closed and open. The fields a
    /// read answers only when it knows them (`stable_id`, `url`,
    /// `parent_stable_id`, and the author's standing, which a read answers
    /// only where its document asks the site for the word) are absent when
    /// unknown, so one read may answer None where another knows the value:
    /// here each of them passes when either read leaves it absent, and
    /// breaks the law when both answer it and the answers differ. Every
    /// other field compares exactly.
    pub fn several_carries_each_closer(h: &mut dyn Tickets, keys: &[TicketKey]) -> Law {
        const LAW: &str = "tickets::several_carries_each_closer";
        let plain = h.several(keys);
        let with = h.several_with_closers(keys);
        hold(with.len() == plain.len(), LAW, || {
            format!("{} answers for {} of several", with.len(), plain.len())
        })?;
        for ((k, digest), (k2, answer)) in plain.into_iter().zip(with) {
            hold(k == k2, LAW, || {
                format!("{k2:?} answered in the place of {k:?}")
            })?;
            let digest = got(LAW, "several", digest)?;
            let WithCloser {
                digest: d, closer, ..
            } = got(LAW, "several_with_closers", answer)?;
            fn agree<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
                a.is_none() || b.is_none() || a == b
            }
            let known = agree(&d.stable_id, &digest.stable_id)
                && agree(&d.url, &digest.url)
                && agree(&d.parent_stable_id, &digest.parent_stable_id)
                && agree(&d.author_relation, &digest.author_relation);
            let rest = |mut x: TicketDigest| {
                x.stable_id = None;
                x.url = None;
                x.parent_stable_id = None;
                x.author_relation = None;
                x
            };
            hold(known && rest(d) == rest(digest), LAW, || {
                format!("{k:?}'s digest is not several's")
            })?;
            let t = got(
                LAW,
                "the ticket",
                h.ticket(&k, Depth::Cut { notes: 0 }, None),
            )?;
            let want = if t.closed.is_some() { t.closer } else { None };
            hold(closer == want, LAW, || {
                format!("{k:?}'s closer is {closer:?}, the ticket says {want:?}")
            })?;
        }
        Ok(())
    }

    /// `several_with_closers` lists a closed ticket's merged changes as
    /// `closed_since` lists them, and none of an open one. The fixture
    /// holds `keys`, closed and open, every closed ticket within `bound`.
    pub fn several_lists_merged_as_closed_since(
        h: &mut dyn Tickets,
        keys: &[TicketKey],
        bound: Bound,
    ) -> Law {
        const LAW: &str = "tickets::several_lists_merged_as_closed_since";
        let since = got(
            LAW,
            "closed_since",
            h.closed_since(&Filter::default(), At::new(0), bound),
        )?
        .into_items();
        for (k, answer) in h.several_with_closers(keys) {
            let with = got(LAW, "several_with_closers", answer)?;
            let listed = since.iter().find(|c| c.digest.key == k);
            hold(
                listed.is_some() || with.digest.state == TicketState::Open,
                LAW,
                || format!("{k:?} is closed and closed_since does not list it"),
            )?;
            let want = listed.map(|c| c.merged.clone()).unwrap_or_default();
            hold(with.merged == want, LAW, || {
                format!(
                    "{k:?}'s merged changes are {:?}, closed_since lists {want:?}",
                    with.merged
                )
            })?;
        }
        Ok(())
    }

    /// Taking off a mark a ticket does not carry is done, and leaves it
    /// without the mark. The fixture's ticket must not carry `mark`.
    pub fn removing_an_absent_mark_is_done(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        mark: &Mark,
    ) -> Law {
        const LAW: &str = "tickets::removing_an_absent_mark_is_done";
        let before = got(
            LAW,
            "the ticket",
            h.ticket(key, Depth::Cut { notes: 0 }, None),
        )?;
        hold(!before.digest.marks.contains(mark), LAW, || {
            "the fixture's ticket carries the mark".into()
        })?;
        got(LAW, "unmark", h.unmark(key, mark))?;
        let after = got(
            LAW,
            "the ticket again",
            h.ticket(key, Depth::Cut { notes: 0 }, None),
        )?;
        hold(!after.digest.marks.contains(mark), LAW, || {
            "the mark is on after it was taken off".into()
        })
    }

    /// Closing a closed ticket is done, and leaves it closed: a close is
    /// idempotent by its inputs. The fixture's ticket is closed.
    pub fn closing_a_closed_ticket_is_done(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        reason: &CloseReason,
    ) -> Law {
        const LAW: &str = "tickets::closing_a_closed_ticket_is_done";
        let closed = |h: &mut dyn TicketWrites, what| {
            got(LAW, what, h.ticket(key, Depth::Cut { notes: 0 }, None))
                .map(|t| matches!(t.digest.state, TicketState::Closed(_)))
        };
        hold(closed(h, "the ticket")?, LAW, || {
            "the fixture's ticket is open".into()
        })?;
        got(LAW, "close", h.close(key, reason))?;
        hold(closed(h, "the ticket again")?, LAW, || {
            "the ticket is open after a close".into()
        })
    }

    /// A ticket that is a part of another is never made a part of a second
    /// parent: `Refused(Invalid)`, and it stays its first parent's. Asked
    /// of its own parent again, it is done. The fixture's `child` is a part
    /// of `first` and not of `second`.
    pub fn a_part_of_another_parent_is_refused(
        h: &mut dyn TicketWrites,
        first: &TicketKey,
        second: &TicketKey,
        child: &TicketKey,
    ) -> Law {
        const LAW: &str = "tickets::a_part_of_another_parent_is_refused";
        let holds = |h: &mut dyn TicketWrites, parent: &TicketKey, what| {
            got(LAW, what, h.parts(parent)).map(|parts| {
                parts
                    .items()
                    .iter()
                    .any(|p| p.key == Ref::Here(child.clone()))
            })
        };
        hold(holds(h, first, "the first's parts")?, LAW, || {
            "the fixture's child is no part of its first parent".into()
        })?;
        let other = h.add_part(second, child);
        hold(
            other == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("a part of another parent answered {other:?}"),
        )?;
        got(LAW, "add_part again", h.add_part(first, child))?;
        hold(holds(h, first, "the first's parts again")?, LAW, || {
            "the child left its first parent".into()
        })?;
        hold(!holds(h, second, "the second's parts")?, LAW, || {
            "the child became a part of a second parent".into()
        })
    }

    /// An account that cannot be assigned is `Refused(Invalid)`, and the
    /// ticket does not hold it. The fixture's `who` is not assignable.
    pub fn an_account_that_cannot_be_assigned_is_refused(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        who: &AccountId,
    ) -> Law {
        const LAW: &str = "tickets::an_account_that_cannot_be_assigned_is_refused";
        let answer = h.assign(key, who);
        hold(
            answer == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("assign answered {answer:?}"),
        )?;
        let t = got(
            LAW,
            "the ticket",
            h.ticket(key, Depth::Cut { notes: 0 }, None),
        )?;
        hold(
            !t.assignees.iter().any(|a| a.id.as_ref() == Some(who)),
            LAW,
            || "the ticket holds the account it refused".into(),
        )
    }
}

/// Laws of the writes, through `Writes`.
pub mod writes {
    use std::fmt::Debug;

    use super::{got, hold, Law};
    use crate::{Blobs, Write, WriteKind, Writes};

    /// The writes the journal sends again when it cannot tell whether they
    /// landed: each idempotent by its inputs.
    pub const IDEMPOTENT: [WriteKind; 4] = [
        WriteKind::Prepare,
        WriteKind::EnsureMark,
        WriteKind::Propose,
        WriteKind::Tag,
    ];

    /// A write is idempotent by its inputs: sent twice, it answers the
    /// same receipt and leaves the site as one send did, so the journal
    /// can settle a row by sending it again. `w` is of a kind in
    /// `IDEMPOTENT`, and the fixture lets it succeed; `look` reads what
    /// the site holds.
    pub fn a_write_is_idempotent_by_its_inputs<S: PartialEq + Debug>(
        h: &mut dyn Writes,
        w: &Write,
        files: &dyn Blobs,
        mut look: impl FnMut() -> S,
    ) -> Law {
        const LAW: &str = "writes::a_write_is_idempotent_by_its_inputs";
        let kind = w.kind();
        hold(IDEMPOTENT.contains(&kind), LAW, || {
            format!("{kind:?} is not a write sent again")
        })?;
        let once = got(LAW, "the first send", h.send(w, files))?;
        let after_once = look();
        let twice = got(LAW, "the second send", h.send(w, files))?;
        hold(twice == once, LAW, || {
            format!("{kind:?} sent again answered {twice:?}, not {once:?}")
        })?;
        let after_twice = look();
        hold(after_twice == after_once, LAW, || {
            format!("{kind:?} sent again changed the site: {after_once:?} became {after_twice:?}")
        })
    }
}

/// Laws of the code host port.
pub mod code_host {
    use super::{broken, got, hold, Law};
    use crate::{
        Applied, Blobs, Branch, ChangeNo, ChangeState, CodeHostWrites, CommitId, Lost, MergeHow,
        NewChange, Outcome, Proposal, ProposalPart, Proposed, Refusal, RepoPath, Sum, Takeover,
        ALL_MAX,
    };

    fn state(h: &mut dyn CodeHostWrites, law: &str, no: ChangeNo) -> Result<ChangeState, Broken> {
        Ok(got(law, "the change", h.change(no, ALL_MAX))?.digest.state)
    }

    /// A newest-first page: as many as fit, `more` exact, each held once
    /// and in the whole list.
    fn a_page_of<T: PartialEq + std::fmt::Debug>(
        law: &str,
        page: &crate::Took<T>,
        whole: &[T],
        first: std::num::NonZeroU32,
    ) -> Law {
        let n = first.get() as usize;
        hold(
            page.items.len() == whole.len().min(n) && page.more == (whole.len() > n),
            law,
            || {
                format!(
                    "{} held, more {}, of {}",
                    page.items.len(),
                    page.more,
                    whole.len()
                )
            },
        )?;
        for (i, x) in page.items.iter().enumerate() {
            hold(
                whole.contains(x) && !page.items[..i].contains(x),
                law,
                || format!("{x:?} is not once in the whole list"),
            )?;
        }
        Ok(())
    }

    /// `recent_tags` holds the newest `first`, with `more` exact, each as
    /// `tags` gives it, by the date of the commit each names. The fixture
    /// holds more tags than `first`, within `bound`, on commits of dates
    /// apart; `tagged` names the first of them in that order, `first` of them.
    pub fn recent_tags_are_newest_first(
        h: &mut dyn crate::CodeHost,
        first: std::num::NonZeroU32,
        bound: crate::Bound,
        tagged: &[crate::TagName],
    ) -> Law {
        const LAW: &str = "code_host::recent_tags_are_newest_first";
        let tags = got(LAW, "tags", h.tags(bound))?.into_items();
        let recent = got(LAW, "recent_tags", h.recent_tags(first))?;
        a_page_of(LAW, &recent, &tags, first)?;
        let named: Vec<_> = recent.items.iter().map(|t| &t.name).collect();
        hold(named == tagged.iter().collect::<Vec<_>>(), LAW, || {
            format!("the tags {named:?} are not by the dates of their commits, {tagged:?}")
        })
    }

    /// `recent_releases` holds the newest `first`, with `more` exact, each as
    /// `releases` gives it. The fixture holds more releases than `first`,
    /// within `bound`; `newest` is the one made last.
    pub fn recent_releases_are_newest_first(
        h: &mut dyn crate::CodeHost,
        first: std::num::NonZeroU32,
        bound: crate::Bound,
        newest: &crate::TagName,
    ) -> Law {
        const LAW: &str = "code_host::recent_releases_are_newest_first";
        let releases = got(LAW, "releases", h.releases(bound))?.into_items();
        let recent = got(LAW, "recent_releases", h.recent_releases(first))?;
        a_page_of(LAW, &recent, &releases, first)?;
        hold(
            recent.items.first().map(|r| &r.tag) == Some(newest),
            LAW,
            || {
                format!(
                    "the newest release is not first: {:?}",
                    recent.items.first()
                )
            },
        )
    }

    /// The latest release is the one the site marks latest, though a newer
    /// one is published, and it is neither a draft nor a prerelease. The
    /// fixture marks the release of `marked` latest and publishes a newer
    /// one after it.
    pub fn the_marked_release_is_the_latest(
        h: &mut dyn crate::CodeHost,
        marked: &crate::TagName,
    ) -> Law {
        const LAW: &str = "code_host::the_marked_release_is_the_latest";
        let latest = got(LAW, "latest_release", h.latest_release())?;
        let Some(r) = latest else {
            return broken(
                LAW,
                format!("no latest release, {} is marked", marked.as_str()),
            );
        };
        hold(&r.tag == marked, LAW, || {
            format!(
                "{} is the latest, {} is marked",
                r.tag.as_str(),
                marked.as_str()
            )
        })?;
        hold(!r.draft && !r.prerelease, LAW, || {
            format!("{r:?} is a draft or a prerelease")
        })
    }

    /// A release of notes reads them back, and one made without reads
    /// `""`. The fixture holds releases of tags `with` and `without`, the
    /// first with notes and the second without.
    pub fn a_release_gives_its_notes(
        h: &mut dyn crate::CodeHost,
        with: &crate::TagName,
        without: &crate::TagName,
    ) -> Law {
        const LAW: &str = "code_host::a_release_gives_its_notes";
        for (tag, notes) in [(with, "What changed."), (without, "")] {
            let read = got(LAW, "the release", h.release(tag))?;
            hold(read.notes == notes, LAW, || {
                format!("{tag:?} reads notes {:?}, not {notes:?}", read.notes)
            })?;
        }
        Ok(())
    }

    /// A merge asked a way this copy does not know is `Refused(Invalid)`
    /// and leaves the change open; asked `MergeHow::Site`, it merges the
    /// project's way. The fixture's change `no` is open at `head` and may
    /// merge.
    pub fn the_sites_way_merges_and_an_unknown_one_is_refused(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        head: &CommitId,
    ) -> Law {
        const LAW: &str = "code_host::the_sites_way_merges_and_an_unknown_one_is_refused";
        let refused = h.merge(no, head, MergeHow::Unknown);
        hold(
            refused == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("an unknown way answered {refused:?}"),
        )?;
        hold(state(h, LAW, no)? == ChangeState::Open, LAW, || {
            "an unknown way merged".into()
        })?;
        got(LAW, "the site's way", h.merge(no, head, MergeHow::Site))?;
        let merged = state(h, LAW, no)?;
        hold(matches!(merged, ChangeState::Merged { .. }), LAW, || {
            format!("the site's way left it {merged:?}")
        })
    }

    /// The checks on a commit hold one run of each App and name, the
    /// newest, and `overall` is `Overall::of` them; asked by name, the runs
    /// of that name. Runs of different Apps are not collapsed, and a
    /// `Check` names no App, so a name may stand more than once. The
    /// fixture's commit `at` holds runs of `name` by one App and no status
    /// of that name, more than one run: the newest has the status `newest`,
    /// and an older one another.
    pub fn checks_hold_the_newest_run_of_each_app_and_name(
        h: &mut dyn crate::CodeHost,
        at: &CommitId,
        name: &str,
        newest: &crate::CheckStatus,
    ) -> Law {
        const LAW: &str = "code_host::checks_hold_the_newest_run_of_each_app_and_name";
        let all = got(LAW, "the checks", h.checks(at, None))?;
        hold(all.overall == crate::Overall::of(&all.runs), LAW, || {
            format!("overall is {:?} for {:?}", all.overall, all.runs)
        })?;
        let one = got(LAW, "the checks of a name", h.checks(at, Some(name)))?;
        let want: Vec<_> = all
            .runs
            .iter()
            .filter(|r| r.name == name)
            .cloned()
            .collect();
        hold(one.runs == want && want.len() == 1, LAW, || {
            format!("{name} answered {:?}, the whole read {want:?}", one.runs)
        })?;
        hold(want[0].status == *newest, LAW, || {
            format!("{name} is {:?}, its newest run {newest:?}", want[0].status)
        })
    }

    /// Two Apps' runs of one name are both held, in the whole read and
    /// asked by name, and `overall` covers both. The fixture's commit `at`
    /// holds runs of `name` by two Apps and no status of that name: the
    /// newest of one App failed, and a newer run of the other passed.
    pub fn two_apps_runs_of_one_name_are_both_held(
        h: &mut dyn crate::CodeHost,
        at: &CommitId,
        name: &str,
    ) -> Law {
        const LAW: &str = "code_host::two_apps_runs_of_one_name_are_both_held";
        let all = got(LAW, "the checks", h.checks(at, None))?;
        let want: Vec<_> = all
            .runs
            .iter()
            .filter(|r| r.name == name)
            .cloned()
            .collect();
        hold(want.len() >= 2, LAW, || {
            format!("{name} is held {} times in {:?}", want.len(), all.runs)
        })?;
        let one = got(LAW, "the checks of a name", h.checks(at, Some(name)))?;
        hold(one.runs == want, LAW, || {
            format!("{name} answered {:?}, the whole read {want:?}", one.runs)
        })?;
        hold(all.overall == crate::Overall::Fail, LAW, || {
            format!("overall is {:?} for {:?}", all.overall, all.runs)
        })?;
        hold(one.overall == crate::Overall::Fail, LAW, || {
            format!("overall of {name} is {:?} for {:?}", one.overall, one.runs)
        })
    }

    /// One App's runs of one name in two suites (for example, two workflows
    /// with a job of one name) are both held, as two Apps' are, so a
    /// failure in one is not hidden by a newer pass in the other (Decided
    /// 129). The fixture's commit `at` holds such runs of `name`: the newest
    /// of one suite failed, and a newer run of the other passed.
    pub fn two_suites_runs_of_one_name_are_both_held(
        h: &mut dyn crate::CodeHost,
        at: &CommitId,
        name: &str,
    ) -> Law {
        two_apps_runs_of_one_name_are_both_held(h, at, name).map_err(|mut b| {
            b.law = "code_host::two_suites_runs_of_one_name_are_both_held".into();
            b
        })
    }

    /// The checks on a commit hold its status contexts beside its check
    /// runs, and a failed status beside a passing run is `Fail`. The
    /// fixture's commit `at` holds one passing run of `run` and a status
    /// of the context `status` whose newest state failed or errored.
    pub fn a_failed_status_beside_a_passing_run_fails(
        h: &mut dyn crate::CodeHost,
        at: &CommitId,
        run: &str,
        status: &str,
    ) -> Law {
        const LAW: &str = "code_host::a_failed_status_beside_a_passing_run_fails";
        let all = got(LAW, "the checks", h.checks(at, None))?;
        let is = |n: &str, c: crate::Conclusion| {
            all.runs
                .iter()
                .any(|r| r.name == n && r.status == crate::CheckStatus::Done(c))
        };
        hold(is(run, crate::Conclusion::Passed), LAW, || {
            format!("the run {run} is not a pass in {:?}", all.runs)
        })?;
        hold(is(status, crate::Conclusion::Failed), LAW, || {
            format!("the status {status} is not held failed in {:?}", all.runs)
        })?;
        hold(all.overall == crate::Overall::Fail, LAW, || {
            format!("overall is {:?} for {:?}", all.overall, all.runs)
        })
    }

    /// `branch_checks` answers what `branch` then `checks` answer: the
    /// head of `branch` and its checks of `name`, and None for `missing`,
    /// a branch the fixture does not hold. `branch` has a head.
    pub fn branch_checks_are_the_branch_then_its_checks(
        h: &mut dyn crate::CodeHost,
        branch: &crate::Branch,
        missing: &crate::Branch,
        name: &str,
    ) -> Law {
        const LAW: &str = "code_host::branch_checks_are_the_branch_then_its_checks";
        let Some(head) = got(LAW, "the branch", h.branch(branch))? else {
            return broken(LAW, "the fixture's branch has no head");
        };
        let checks = got(LAW, "the checks", h.checks(&head, Some(name)))?;
        let both = got(
            LAW,
            "the branch's checks",
            h.branch_checks(branch, Some(name)),
        )?;
        hold(both == Some((head, checks)), LAW, || {
            format!("the one read answered {both:?}")
        })?;
        let none = got(
            LAW,
            "a missing branch's checks",
            h.branch_checks(missing, Some(name)),
        )?;
        hold(none.is_none(), LAW, || {
            format!("a missing branch answered {none:?}")
        })
    }

    /// `reviews` gives the change's reviews and `review_comments` its
    /// notes on files, whole and in the order the site holds them, each
    /// with the number, author, time, text, path and line the site gives
    /// it. The fixture's change `no` holds exactly `reviews` and `notes`.
    pub fn a_change_gives_its_reviews_and_notes(
        h: &mut dyn crate::CodeHost,
        no: crate::ChangeNo,
        reviews: &[(u64, &str, crate::At, &str)],
        notes: &[(u64, &str, crate::At, &str, &str, u32)],
    ) -> Law {
        const LAW: &str = "code_host::a_change_gives_its_reviews_and_notes";
        let have = got(LAW, "the reviews", h.reviews(no, ALL_MAX))?.into_items();
        hold(have.len() == reviews.len(), LAW, || {
            format!("{} reviews, not {}", have.len(), reviews.len())
        })?;
        for (have, (id, login, at, body)) in have.iter().zip(reviews) {
            hold(
                have.id == *id
                    && have.at == *at
                    && have.body == *body
                    && have.by.as_ref().is_some_and(|a| a.login.as_str() == *login),
                LAW,
                || format!("{have:?} is not review {id} by {login}"),
            )?;
        }
        let have = got(LAW, "the notes", h.review_comments(no, ALL_MAX))?.into_items();
        hold(have.len() == notes.len(), LAW, || {
            format!("{} notes, not {}", have.len(), notes.len())
        })?;
        for (have, (id, login, at, body, path, line)) in have.iter().zip(notes) {
            hold(
                have.id == *id
                    && have.at == *at
                    && have.body == *body
                    && have.line == Some(*line)
                    && have.path.as_ref().is_some_and(|p| p.as_str() == *path)
                    && have.by.as_ref().is_some_and(|a| a.login.as_str() == *login),
                LAW,
                || format!("{have:?} is not the note {id} on {path}"),
            )?;
        }
        Ok(())
    }

    /// A change with no reviews and no notes answers both whole and empty,
    /// not a failure: there is nothing to give, which is an answer.
    pub fn a_change_without_reviews_gives_none(
        h: &mut dyn crate::CodeHost,
        no: crate::ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::a_change_without_reviews_gives_none";
        hold(
            got(LAW, "the reviews", h.reviews(no, ALL_MAX))?
                .into_items()
                .is_empty(),
            LAW,
            || "a change with no reviews gave some".to_string(),
        )?;
        hold(
            got(LAW, "the notes", h.review_comments(no, ALL_MAX))?
                .into_items()
                .is_empty(),
            LAW,
            || "a change with no notes gave some".to_string(),
        )
    }

    /// `conversation` gives the change's conversation comments, whole, the
    /// same list `change` gives for them. The fixture's change `no` has
    /// comments.
    pub fn conversation_is_the_changes_conversation(
        h: &mut dyn crate::CodeHost,
        no: crate::ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::conversation_is_the_changes_conversation";
        let whole = got(LAW, "the conversation", h.conversation(no, ALL_MAX))?.into_items();
        let change = got(LAW, "the change", h.change(no, ALL_MAX))?;
        hold(whole == change.comments, LAW, || {
            "the conversation and the change's comments disagree".to_string()
        })
    }

    /// `may_write` answers a name the site knows, true or false; a name
    /// it does not know is a failure, never false: not knowing is not
    /// saying no. The fixture knows `known` and holds no account named
    /// `unknown`.
    pub fn may_write_never_guesses_a_name_it_does_not_know(
        h: &mut dyn crate::CodeHost,
        known: &crate::Login,
        unknown: &crate::Login,
    ) -> Law {
        const LAW: &str = "code_host::may_write_never_guesses_a_name_it_does_not_know";
        got(LAW, "the write answer", h.may_write(known))?;
        let answer = h.may_write(unknown);
        hold(answer != Ok(false), LAW, || {
            format!("a name the site does not hold answered {answer:?}")
        })
    }

    /// `ChangeFilter.carrying` takes the changes that carry every one of
    /// the marks, and empty narrows nothing. The fixture holds a change
    /// carrying `marks` and one that does not, within `ALL_MAX`.
    pub fn carrying_takes_changes_with_every_mark(
        h: &mut dyn crate::CodeHost,
        marks: &[crate::Mark],
    ) -> Law {
        const LAW: &str = "code_host::carrying_takes_changes_with_every_mark";
        let every = crate::ChangeFilter {
            states: crate::ChangeStates::All,
            ..Default::default()
        };
        let all = got(LAW, "every change", h.changes(&every, ALL_MAX))?.into_items();
        let carries = |c: &crate::ChangeDigest| marks.iter().all(|m| c.marks.contains(m));
        hold(
            all.iter().any(carries) && !all.iter().all(carries),
            LAW,
            || "an empty carrying narrowed the list".to_string(),
        )?;
        let carrying = crate::ChangeFilter {
            carrying: marks.to_vec(),
            ..every
        };
        let have = got(LAW, "the changes carrying", h.changes(&carrying, ALL_MAX))?.into_items();
        let want: Vec<_> = all.into_iter().filter(|c| carries(c)).collect();
        hold(have == want, LAW, || {
            let nos = |l: &[crate::ChangeDigest]| l.iter().map(|c| c.no.get()).collect::<Vec<_>>();
            format!("carrying took {:?}, not {:?}", nos(&have), nos(&want))
        })
    }

    /// A change's `updated` is at or after its `created`, its `edited` and
    /// its merge or close, in every state; and with bodies asked, what it
    /// says it closes is given beside them. The fixture holds changes
    /// within `ALL_MAX`.
    pub fn updated_is_at_or_after_every_time(h: &mut dyn crate::CodeHost) -> Law {
        const LAW: &str = "code_host::updated_is_at_or_after_every_time";
        let filter = crate::ChangeFilter {
            states: crate::ChangeStates::All,
            bodies: true,
            ..Default::default()
        };
        for c in got(LAW, "every change", h.changes(&filter, ALL_MAX))?.into_items() {
            let ended = match c.state {
                ChangeState::Open => None,
                ChangeState::Merged { at, .. } | ChangeState::Closed { at } => Some(at),
            };
            let times = [Some(c.created), c.edited, ended];
            let newest = times.into_iter().flatten().max();
            hold(newest.is_none_or(|t| c.updated >= t), LAW, || {
                format!(
                    "change {} was updated at {:?}, before {newest:?}",
                    c.no.get(),
                    c.updated
                )
            })?;
            hold(c.body.is_some(), LAW, || {
                format!("change {} has no body though bodies were asked", c.no.get())
            })?;
        }
        Ok(())
    }

    /// A change gives the base commit the site records, the same in the
    /// list and in the one change's read; and what its text says it closes
    /// only when bodies are asked, empty otherwise. The fixture's open
    /// change `no` was opened on `base_commit`, and its text says it closes
    /// `closes`, not empty.
    pub fn a_change_gives_its_base_and_what_its_text_closes(
        h: &mut dyn crate::CodeHost,
        no: ChangeNo,
        base_commit: &CommitId,
        closes: &[crate::Ref<crate::BlueprintNo>],
    ) -> Law {
        const LAW: &str = "code_host::a_change_gives_its_base_and_what_its_text_closes";
        let mut read = |bodies: bool| -> Result<crate::ChangeDigest, Broken> {
            let filter = crate::ChangeFilter {
                bodies,
                ..Default::default()
            };
            got(LAW, "the open changes", h.changes(&filter, ALL_MAX))?
                .into_items()
                .into_iter()
                .find(|c| c.no == no)
                .ok_or_else(|| Broken {
                    law: LAW.to_string(),
                    what: format!("the list holds no change {}", no.get()),
                })
        };
        let plain = read(false)?;
        let full = read(true)?;
        for d in [&plain, &full] {
            hold(d.base_commit == *base_commit, LAW, || {
                format!("the base is {:?}, not {base_commit:?}", d.base_commit)
            })?;
        }
        hold(plain.says_closes.is_empty(), LAW, || {
            format!("with no bodies it says {:?}", plain.says_closes)
        })?;
        hold(full.says_closes == closes, LAW, || {
            format!("it says it closes {:?}, not {closes:?}", full.says_closes)
        })?;
        let one = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        hold(
            one.base_commit == *base_commit && one.head_commit == plain.head_commit,
            LAW,
            || format!("the change's read gives {:?}", one.base_commit),
        )
    }

    use super::Broken;

    /// The change is merged, as a merge that succeeded leaves it.
    fn merged(h: &mut dyn CodeHostWrites, law: &str, no: ChangeNo) -> Law {
        let now = state(h, law, no)?;
        hold(matches!(now, ChangeState::Merged { .. }), law, || {
            format!("the change is {now:?} after its merge")
        })
    }

    fn proposed(
        law: &str,
        what: &str,
        answer: Result<Proposed, Applied<ProposalPart>>,
    ) -> Result<Proposed, Broken> {
        answer.map_err(|a| Broken {
            law: law.to_string(),
            what: match a.stopped {
                Some((part, o)) => format!("{what}: stopped at {part:?}: {}", o.line()),
                None => format!("{what}: stopped with nothing applied"),
            },
        })
    }

    /// A merge at a head the branch has moved from is
    /// `Conflict(HeadMoved)`, and leaves the change open. `push` moves the
    /// change's branch to a new commit, as git does.
    pub fn merge_at_a_moved_head_is_a_conflict(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_at_a_moved_head_is_a_conflict";
        let before = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        push(&before.head);
        let after = got(LAW, "the change again", h.change(no, ALL_MAX))?.digest;
        hold(after.head_commit != before.head_commit, LAW, || {
            "the push did not move the head".into()
        })?;
        let merged = h.merge(no, &before.head_commit, MergeHow::Merge);
        hold(
            merged == Err(Outcome::Conflict(Lost::HeadMoved)),
            LAW,
            || format!("a merge at the old head answered {merged:?}"),
        )?;
        let now = state(h, LAW, no)?;
        hold(now == ChangeState::Open, LAW, || {
            format!("the change is {now:?} after the refused merge")
        })
    }

    /// A merge at `Proposed.head` succeeds while nothing was pushed, and is
    /// `Conflict(HeadMoved)` after a push. `first` and `second` are two
    /// proposals of fresh branches; `push` moves a branch, as git does.
    pub fn merge_at_the_proposed_head(
        h: &mut dyn CodeHostWrites,
        first: &Proposal,
        second: &Proposal,
        files: &dyn Blobs,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_at_the_proposed_head";
        let one = proposed(LAW, "the first proposal", h.propose(first, files))?;
        got(
            LAW,
            "a merge at the proposed head",
            h.merge(one.change.id, &one.head, MergeHow::Squash),
        )?;
        merged(h, LAW, one.change.id)?;
        let two = proposed(LAW, "the second proposal", h.propose(second, files))?;
        push(&second.branch);
        let merged = h.merge(two.change.id, &two.head, MergeHow::Squash);
        hold(
            merged == Err(Outcome::Conflict(Lost::HeadMoved)),
            LAW,
            || format!("a merge at the proposed head after a push answered {merged:?}"),
        )
    }

    /// `merge` of a change already merged at that head is done, and merges
    /// nothing more: the change keeps the merge it had and its base stays
    /// where that merge left it. At a head that never was the change's it
    /// is not done. The fixture's change `no` is open and may merge at its
    /// head.
    pub fn merge_again_is_done_and_merges_nothing(h: &mut dyn CodeHostWrites, no: ChangeNo) -> Law {
        const LAW: &str = "code_host::merge_again_is_done_and_merges_nothing";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        let old = got(LAW, "the base", h.branch(&c.base))?;
        got(
            LAW,
            "the merge",
            h.merge(no, &c.head_commit, MergeHow::Squash),
        )?;
        merged(h, LAW, no)?;
        let was = state(h, LAW, no)?;
        let base = got(LAW, "the base merged into", h.branch(&c.base))?;
        got(
            LAW,
            "the merge asked again",
            h.merge(no, &c.head_commit, MergeHow::Squash),
        )?;
        if let Some(old) = old.filter(|at| *at != c.head_commit) {
            let other = h.merge(no, &old, MergeHow::Squash);
            hold(other.is_err(), LAW, || {
                "a merge at a head that was not merged is done".into()
            })?;
        }
        let now = state(h, LAW, no)?;
        hold(now == was, LAW, || {
            format!("merged as {was:?}, and asked again as {now:?}")
        })?;
        let after = got(LAW, "the base after", h.branch(&c.base))?;
        hold(after == base, LAW, || {
            format!("the base was at {base:?}, and asked again is at {after:?}")
        })
    }

    /// The same inputs answer the same change while it is open or merged;
    /// after a close unmerged they open a new change. `p` proposes a fresh
    /// branch that can merge.
    pub fn a_closed_proposal_opens_anew(
        h: &mut dyn CodeHostWrites,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Law {
        const LAW: &str = "code_host::a_closed_proposal_opens_anew";
        let first = proposed(LAW, "the proposal", h.propose(p, files))?;
        let again = proposed(LAW, "the proposal again", h.propose(p, files))?;
        hold(again == first, LAW, || {
            format!("asked again while open it answered {again:?}, not {first:?}")
        })?;
        got(LAW, "the close", h.close_change(first.change.id))?;
        let anew = proposed(LAW, "the proposal after the close", h.propose(p, files))?;
        hold(anew.change.id != first.change.id, LAW, || {
            "after a close unmerged it answered the closed change".into()
        })?;
        let open = state(h, LAW, anew.change.id)?;
        hold(open == ChangeState::Open, LAW, || {
            format!("the new change is {open:?}")
        })?;
        got(
            LAW,
            "a merge of the new change",
            h.merge(anew.change.id, &anew.head, MergeHow::Squash),
        )?;
        merged(h, LAW, anew.change.id)?;
        let again = proposed(LAW, "the proposal after the merge", h.propose(p, files))?;
        hold(again.change.id == anew.change.id, LAW, || {
            "after a merge it did not answer the merged change".into()
        })
    }

    /// What a test leaves on a branch for `takeover_by_shape`, as another
    /// account, before the law proposes on it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Left {
        /// One commit with this message over the base.
        OneCommit {
            /// Its message.
            message: String,
        },
        /// One commit with this message over an older commit of the base,
        /// the base having moved on since.
        OneCommitBaseMoved {
            /// Its message.
            message: String,
        },
        /// Two commits past the base's history, the newest with this
        /// message.
        TwoCommits {
            /// The newest one's message.
            message: String,
        },
        /// One commit of two parents with this message.
        TwoParents {
            /// Its message.
            message: String,
        },
        /// One commit with this message, and an open change on the branch.
        OpenChange {
            /// Its message.
            message: String,
        },
    }

    /// Where a test left its branch: the branch, the base commit to
    /// propose from, and the branch the change goes into.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Leftover {
        /// The branch left.
        pub branch: Branch,
        /// The commit to propose from: the base's head now.
        pub base: CommitId,
        /// The branch the change goes into.
        pub into: Branch,
    }

    /// The message `takeover_by_shape` proposes with.
    pub const MESSAGE: &str = "Bump the version";

    fn proposal(left: &Leftover, files: &[(RepoPath, Sum)], takeover: Takeover) -> Proposal {
        Proposal {
            base: left.base.clone(),
            branch: left.branch.clone(),
            files: files.to_vec(),
            message: MESSAGE.to_string(),
            change: NewChange {
                head: left.branch.clone(),
                base: left.into.clone(),
                title: MESSAGE.to_string(),
                body: crate::Body::Text("A bump.".into()),
                draft: false,
                closes: Vec::new(),
            },
            takeover,
        }
    }

    /// `Takeover::SameShape` moves a branch of one commit with the message,
    /// whoever wrote it, and one whose base has moved on since; the message
    /// with a line end or spaces after it moves too, and `propose`'s own
    /// left commit moves when its `Proposal.message` is given. Two commits
    /// past the base's history, a commit of two parents, a message that
    /// differs in any other byte, or an open change on the branch is
    /// `Refused(Exists)`, and the branch stays. `leave` makes a fresh
    /// branch as each case says.
    pub fn takeover_by_shape(
        h: &mut dyn CodeHostWrites,
        files: &[(RepoPath, Sum)],
        blobs: &dyn Blobs,
        leave: &mut dyn FnMut(&Left) -> Leftover,
    ) -> Law {
        const LAW: &str = "code_host::takeover_by_shape";
        let same = |m: &str| Left::OneCommit {
            message: m.to_string(),
        };
        let cases: Vec<(Left, bool)> = vec![
            (same(MESSAGE), true),
            (same(&format!("{MESSAGE}\n")), true),
            (same(&format!("{MESSAGE}  \t\r\n")), true),
            (
                Left::OneCommitBaseMoved {
                    message: MESSAGE.into(),
                },
                true,
            ),
            (
                Left::TwoCommits {
                    message: MESSAGE.into(),
                },
                false,
            ),
            (
                Left::TwoParents {
                    message: MESSAGE.into(),
                },
                false,
            ),
            (same(&format!("{MESSAGE}.")), false),
            (same(&MESSAGE.to_ascii_lowercase()), false),
            (same("Bump  the version"), false),
            (same(&format!("{MESSAGE}\n\nA trailer: x")), false),
            (
                Left::OpenChange {
                    message: MESSAGE.into(),
                },
                false,
            ),
        ];
        let shape = Takeover::SameShape {
            message: MESSAGE.to_string(),
        };
        for (left, moves) in cases {
            let at = leave(&left);
            let before = got(LAW, "the branch", h.branch(&at.branch))?;
            let answer = h.propose(&proposal(&at, files, shape.clone()), blobs);
            let after = got(LAW, "the branch again", h.branch(&at.branch))?;
            match (answer, moves) {
                (Ok(p), true) => hold(after.as_ref() == Some(&p.head), LAW, || {
                    format!("{left:?}: the branch is not at the proposed head")
                })?,
                (
                    Err(Applied {
                        stopped: Some((_, Outcome::Refused(Refusal::Exists))),
                        ..
                    }),
                    false,
                ) => hold(after == before, LAW, || {
                    format!("{left:?}: refused, yet the branch moved")
                })?,
                (answer, _) => {
                    return broken(LAW, format!("{left:?}: answered {answer:?}"));
                }
            }
        }
        // The commit `propose` left, its change closed, moves for a
        // proposal of other inputs that gives its message.
        let at = leave(&same(MESSAGE));
        let mine = proposal(&at, files, shape);
        let first = proposed(LAW, "a proposal of its own", h.propose(&mine, blobs))?;
        got(LAW, "the close", h.close_change(first.change.id))?;
        let other = Proposal {
            change: NewChange {
                title: format!("{MESSAGE}, again"),
                ..mine.change.clone()
            },
            ..mine
        };
        let again = proposed(
            LAW,
            "a proposal over its own left commit",
            h.propose(&other, blobs),
        )?;
        hold(again.change.id != first.change.id, LAW, || {
            "its own left commit did not move".into()
        })
    }

    /// `merge-as` keeps the head pin: at a head the branch has moved from
    /// it is `Conflict(HeadMoved)`, leaves the change open and deletes no
    /// branch, though asked to. `push` moves the change's branch to a new
    /// commit, as git does.
    pub fn merge_as_at_a_moved_head_is_a_conflict(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_as_at_a_moved_head_is_a_conflict";
        let before = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        push(&before.head);
        let after = got(LAW, "the change again", h.change(no, ALL_MAX))?.digest;
        hold(after.head_commit != before.head_commit, LAW, || {
            "the push did not move the head".into()
        })?;
        let merged = h.merge_as(
            no,
            &before.head_commit,
            &before.base,
            MergeHow::Squash,
            None,
            true,
        );
        hold(
            merged == Err(Outcome::Conflict(Lost::HeadMoved)),
            LAW,
            || format!("a merge at the old head answered {merged:?}"),
        )?;
        let now = state(h, LAW, no)?;
        hold(now == ChangeState::Open, LAW, || {
            format!("the change is {now:?} after the refused merge")
        })?;
        let branch = got(LAW, "the branch", h.branch(&before.head))?;
        hold(branch == Some(after.head_commit.clone()), LAW, || {
            format!("the refused merge left the branch at {branch:?}")
        })
    }

    /// `merge-as` is held to the base the caller names: named another
    /// branch than the change merges into, it is `Conflict(Changed)`,
    /// merges nothing and deletes nothing, asked to drop the head or not.
    /// Named the change's own base, it merges. The fixture's change `no` is
    /// open, from a branch of this project, and may merge at its head;
    /// `other` is a branch it does not merge into.
    pub fn merge_as_into_another_base_is_a_conflict(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        other: &Branch,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_into_another_base_is_a_conflict";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        another_base_loses(h, LAW, &c, other)?;
        merges_into(h, LAW, &c, &c.base)
    }

    /// A change whose base changed after the caller read it is not merged
    /// for that caller: at the base it read, `merge-as` is
    /// `Conflict(Changed)`, though the head is where it was. Read again and
    /// asked with the new base, it merges. `move_base` gives the change
    /// another base, as a person does on the site; the fixture's change
    /// `no` is open, from a branch of this project, and may merge at its
    /// head into either.
    pub fn merge_as_after_the_base_changed_is_a_conflict(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        move_base: &mut dyn FnMut(ChangeNo),
    ) -> Law {
        const LAW: &str = "code_host::merge_as_after_the_base_changed_is_a_conflict";
        let read = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        move_base(no);
        let now = got(LAW, "the change again", h.change(no, ALL_MAX))?.digest;
        hold(
            now.base != read.base && now.head_commit == read.head_commit,
            LAW,
            || {
                format!(
                    "the change went from {:?} at {:?} to {:?} at {:?}",
                    read.base, read.head_commit, now.base, now.head_commit
                )
            },
        )?;
        another_base_loses(h, LAW, &now, &read.base)?;
        merges_into(h, LAW, &now, &now.base)
    }

    /// A change merged already at the head, but into another branch than
    /// the caller names, is `Conflict(Changed)` and not done: nothing is
    /// deleted, though asked to. Named the branch it was merged into, it is
    /// done again. The fixture is that of
    /// `merge_as_into_another_base_is_a_conflict`.
    pub fn merge_as_of_one_merged_into_another_base_is_a_conflict(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        other: &Branch,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_of_one_merged_into_another_base_is_a_conflict";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        merges_into(h, LAW, &c, &c.base)?;
        another_base_loses(h, LAW, &c, other)?;
        merges_into(h, LAW, &c, &c.base)
    }

    /// The head is compared before the base: with both lost, a moved head
    /// is `Conflict(HeadMoved)`, and a change merged at another head is
    /// `Refused(NotMergeable)`. The fixture is that of
    /// `merge_as_into_another_base_is_a_conflict`; `push` moves the
    /// change's branch to a new commit, as git does.
    pub fn merge_as_compares_the_head_before_the_base(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        other: &Branch,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_as_compares_the_head_before_the_base";
        let old = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        push(&old.head);
        let new = got(LAW, "the pushed change", h.change(no, ALL_MAX))?.digest;
        hold(new.head_commit != old.head_commit, LAW, || {
            "the push did not move the head".into()
        })?;
        for drop_head in [false, true] {
            let why = Outcome::Conflict(Lost::HeadMoved);
            merge_as_loses(h, LAW, no, (&old.head_commit, other), drop_head, why)?;
        }
        merges_into(h, LAW, &new, &new.base)?;
        for drop_head in [false, true] {
            let why = Outcome::Refused(Refusal::NotMergeable);
            merge_as_loses(h, LAW, no, (&old.head_commit, other), drop_head, why)?;
        }
        Ok(())
    }

    /// A `merge-as` of `c` at its head into `other`, a branch it does not
    /// merge into, is `Conflict(Changed)`, with the drop of its head and
    /// without.
    fn another_base_loses(
        h: &mut dyn CodeHostWrites,
        law: &str,
        c: &crate::ChangeDigest,
        other: &Branch,
    ) -> Law {
        hold(c.base != *other, law, || {
            format!("the fixture's change merges into {other:?}")
        })?;
        for drop_head in [false, true] {
            let why = Outcome::Conflict(Lost::Changed);
            merge_as_loses(h, law, c.no, (&c.head_commit, other), drop_head, why)?;
        }
        Ok(())
    }

    /// A `merge-as` of `c` at its head into `base` that keeps its branch is
    /// done.
    fn merges_into(
        h: &mut dyn CodeHostWrites,
        law: &str,
        c: &crate::ChangeDigest,
        base: &Branch,
    ) -> Law {
        let left = got(
            law,
            "the merge into its base",
            h.merge_as(c.no, &c.head_commit, base, MergeHow::Squash, None, false),
        )?;
        names_none(law, left)?;
        merged(h, law, c.no)
    }

    /// `merge-as` deletes the change's branch only once the merge is made:
    /// a merge refused first, an unknown way, keeps it; a merge made with
    /// `drop-head` merges the change, and its branch is gone or is named;
    /// a merge made without it keeps the branch and names none. The
    /// fixture's changes `drop` and `keep` are open, from branches of this
    /// project, and may merge at their heads.
    pub fn merge_as_drops_the_head_only_after_the_merge(
        h: &mut dyn CodeHostWrites,
        drop: ChangeNo,
        keep: ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_drops_the_head_only_after_the_merge";
        let one = got(LAW, "the change", h.change(drop, ALL_MAX))?.digest;
        let refused = h.merge_as(
            drop,
            &one.head_commit,
            &one.base,
            MergeHow::Unknown,
            None,
            true,
        );
        hold(
            refused == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("an unknown way answered {refused:?}"),
        )?;
        let branch = got(LAW, "the branch", h.branch(&one.head))?;
        hold(branch.is_some(), LAW, || {
            "a refused merge deleted the branch".into()
        })?;
        let left = got(
            LAW,
            "the merge",
            h.merge_as(
                drop,
                &one.head_commit,
                &one.base,
                MergeHow::Squash,
                None,
                true,
            ),
        )?;
        merged(h, LAW, drop)?;
        gone_or_named(h, LAW, &one.head, left)?;
        let two = got(LAW, "the other change", h.change(keep, ALL_MAX))?.digest;
        let left = got(
            LAW,
            "the merge that keeps its branch",
            h.merge_as(
                keep,
                &two.head_commit,
                &two.base,
                MergeHow::Merge,
                None,
                false,
            ),
        )?;
        merged(h, LAW, keep)?;
        names_none(LAW, left)?;
        let kept = got(LAW, "the kept branch", h.branch(&two.head))?;
        hold(kept.is_some(), LAW, || {
            "a merge without drop-head deleted the branch".into()
        })
    }

    /// What `merge-as` answers of a branch it was to delete: none only
    /// where `head` is gone, and a name only of `head`. A branch named may
    /// be gone all the same: a site that cannot tell names it.
    pub(super) fn gone_or_named(
        h: &mut dyn CodeHostWrites,
        law: &str,
        head: &Branch,
        left: Option<Branch>,
    ) -> Law {
        match left {
            Some(named) => hold(named == *head, law, || {
                format!("the merge of {head:?} names {named:?}")
            }),
            None => {
                let at = got(law, "the branch after", h.branch(head))?;
                hold(at.is_none(), law, || {
                    format!("the merge names no branch, and {head:?} is still at {at:?}")
                })
            }
        }
    }

    /// A `merge-as` that was not to delete the branch names none.
    fn names_none(law: &str, left: Option<Branch>) -> Law {
        hold(left.is_none(), law, || {
            format!("a merge without drop-head names {left:?}")
        })
    }

    /// A branch that moved past the merged head is kept and named, and the
    /// merge is done: never an error, never a plain none. The fixture's
    /// change `no` is open, from a branch of this project, and may merge
    /// at its head; `push` moves the branch to a new commit, as git does.
    pub fn merge_as_names_a_branch_that_moved(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_as_names_a_branch_that_moved";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        let left = got(
            LAW,
            "the merge that keeps its branch",
            h.merge_as(no, &c.head_commit, &c.base, MergeHow::Squash, None, false),
        )?;
        names_none(LAW, left)?;
        push(&c.head);
        let moved = got(LAW, "the pushed branch", h.branch(&c.head))?;
        hold(
            moved.as_ref().is_some_and(|at| *at != c.head_commit),
            LAW,
            || format!("the push left the branch at {moved:?}"),
        )?;
        let left = got(
            LAW,
            "the merge asked again, to delete the branch",
            h.merge_as(no, &c.head_commit, &c.base, MergeHow::Squash, None, true),
        )?;
        hold(left.as_ref() == Some(&c.head), LAW, || {
            format!("the branch moved, and the merge names {left:?}")
        })?;
        merged(h, LAW, no)?;
        let now = got(LAW, "the branch after", h.branch(&c.head))?;
        hold(now == moved, LAW, || {
            format!("the branch that moved to {moved:?} is at {now:?}")
        })
    }

    /// `merge-as` asked again of a change merged at that head is done
    /// again and merges nothing: with `drop-head` the branch is gone or is
    /// named, though the merge before was not to delete it; without it
    /// none is named. The fixture's changes are those of
    /// `merge_as_drops_the_head_only_after_the_merge`.
    pub fn merge_as_again_is_done_again(
        h: &mut dyn CodeHostWrites,
        drop: ChangeNo,
        keep: ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_again_is_done_again";
        for (no, asks) in [(drop, [true, true]), (keep, [false, false])] {
            let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
            let mut first = None;
            for drop_head in asks.into_iter().chain([true]) {
                let left = got(
                    LAW,
                    "the merge",
                    h.merge_as(
                        no,
                        &c.head_commit,
                        &c.base,
                        MergeHow::Squash,
                        None,
                        drop_head,
                    ),
                )?;
                merged(h, LAW, no)?;
                let now = state(h, LAW, no)?;
                let was = first.get_or_insert_with(|| now.clone());
                hold(*was == now, LAW, || {
                    format!("merged as {was:?}, and asked again as {now:?}")
                })?;
                if drop_head {
                    gone_or_named(h, LAW, &c.head, left)?;
                } else {
                    names_none(LAW, left)?;
                }
            }
        }
        Ok(())
    }

    /// `merge-as` deletes no branch of another project: asked to drop the
    /// head of a change from a fork, it is `Refused(Invalid)` and merges
    /// nothing. The fixture's change `fork` is open from another project
    /// and may merge at its head.
    pub fn merge_as_drops_no_branch_of_another_project(
        h: &mut dyn CodeHostWrites,
        fork: ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_drops_no_branch_of_another_project";
        let c = got(LAW, "the change", h.change(fork, ALL_MAX))?.digest;
        hold(c.from_fork, LAW, || {
            "the fixture's change is no fork's".into()
        })?;
        let refused = h.merge_as(fork, &c.head_commit, &c.base, MergeHow::Squash, None, true);
        hold(
            refused == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("dropping a fork's head answered {refused:?}"),
        )?;
        let now = state(h, LAW, fork)?;
        hold(now == ChangeState::Open, LAW, || {
            format!("the change is {now:?} after the refused merge")
        })
    }

    /// `merge-as` deletes no default branch: asked to drop the head of a
    /// change from the project's default branch, it is `Refused(Invalid)`,
    /// merges nothing and leaves the branch where it was. The fixture's
    /// change `no` is open from the default branch.
    pub fn merge_as_drops_no_default_branch(h: &mut dyn CodeHostWrites, no: ChangeNo) -> Law {
        const LAW: &str = "code_host::merge_as_drops_no_default_branch";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        let default = got(LAW, "the project", h.facts())?.default_branch;
        hold(c.head == default, LAW, || {
            format!("the fixture's change is from {:?}", c.head)
        })?;
        merges_nothing(h, LAW, no, &c.head_commit, true, Refusal::Invalid)
    }

    /// A `merge-as` of `no` at `head`, into the base it has, is
    /// `Refused(why)`, and changes nothing.
    fn merges_nothing(
        h: &mut dyn CodeHostWrites,
        law: &str,
        no: ChangeNo,
        head: &CommitId,
        drop_head: bool,
        why: Refusal,
    ) -> Law {
        let base = got(law, "the change", h.change(no, ALL_MAX))?.digest.base;
        merge_as_loses(h, law, no, (head, &base), drop_head, Outcome::Refused(why))
    }

    /// A `merge-as` of `no` pinned to a head and a base is `why`, and the
    /// change's state, its branch and its base are as they were.
    fn merge_as_loses(
        h: &mut dyn CodeHostWrites,
        law: &str,
        no: ChangeNo,
        (head, base): (&CommitId, &Branch),
        drop_head: bool,
        why: Outcome,
    ) -> Law {
        let c = got(law, "the change", h.change(no, ALL_MAX))?.digest;
        let before = got(law, "the branch", h.branch(&c.head))?;
        let into = got(law, "its base", h.branch(&c.base))?;
        let lost = h.merge_as(no, head, base, MergeHow::Squash, None, drop_head);
        hold(lost == Err(why), law, || {
            format!("a merge with drop-head {drop_head} answered {lost:?}")
        })?;
        let now = state(h, law, no)?;
        hold(now == c.state, law, || {
            format!("the change was {:?} and is {now:?}", c.state)
        })?;
        let after = got(law, "the branch after", h.branch(&c.head))?;
        hold(after == before, law, || {
            format!("the branch was at {before:?} and is at {after:?}")
        })?;
        let after = got(law, "its base after", h.branch(&c.base))?;
        hold(after == into, law, || {
            format!("the base was at {into:?} and is at {after:?}")
        })
    }

    /// `merge-as` of a change merged at another head is
    /// `Refused(NotMergeable)`: that head was never merged, and nothing is
    /// merged or deleted for it. The fixture's change `no` is open, from a
    /// branch of this project, and may merge at its head; `push` moves the
    /// branch to a new commit, as git does.
    pub fn merge_as_of_one_merged_at_another_head_is_not_mergeable(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        push: &mut dyn FnMut(&Branch),
    ) -> Law {
        const LAW: &str = "code_host::merge_as_of_one_merged_at_another_head_is_not_mergeable";
        let old = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        push(&old.head);
        let new = got(LAW, "the pushed change", h.change(no, ALL_MAX))?.digest;
        hold(new.head_commit != old.head_commit, LAW, || {
            format!("the push left the change at {:?}", new.head_commit)
        })?;
        let left = got(
            LAW,
            "the merge at the new head",
            h.merge_as(
                no,
                &new.head_commit,
                &new.base,
                MergeHow::Squash,
                None,
                false,
            ),
        )?;
        names_none(LAW, left)?;
        merged(h, LAW, no)?;
        for drop_head in [false, true] {
            merges_nothing(
                h,
                LAW,
                no,
                &old.head_commit,
                drop_head,
                Refusal::NotMergeable,
            )?;
        }
        Ok(())
    }

    /// `merge-as` of a change closed unmerged is `Refused(NotMergeable)`,
    /// and nothing is merged or deleted. The fixture's change `no` is
    /// open, from a branch of this project.
    pub fn merge_as_of_a_closed_change_is_not_mergeable(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_of_a_closed_change_is_not_mergeable";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        got(LAW, "the close", h.close_change(no))?;
        for drop_head in [false, true] {
            merges_nothing(h, LAW, no, &c.head_commit, drop_head, Refusal::NotMergeable)?;
        }
        Ok(())
    }

    /// A subject is the merge commit's where the site can set it, and a
    /// subject the site cannot set is `Refused(Unsupported)` before any
    /// request, never dropped: a rebase makes no commit of its own. An
    /// empty subject is `Refused(Invalid)`. The fixture's change `no` is
    /// open and may merge at its head; `subject` is one line.
    pub fn merge_as_sets_a_subject_or_refuses_it(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        subject: &str,
    ) -> Law {
        const LAW: &str = "code_host::merge_as_sets_a_subject_or_refuses_it";
        let c = got(LAW, "the change", h.change(no, ALL_MAX))?.digest;
        let head = &c.head_commit;
        let rebase = h.merge_as(no, head, &c.base, MergeHow::Rebase, Some(subject), false);
        hold(
            rebase == Err(Outcome::Refused(Refusal::Unsupported)),
            LAW,
            || format!("a subject on a rebase answered {rebase:?}"),
        )?;
        let empty = h.merge_as(no, head, &c.base, MergeHow::Squash, Some(""), false);
        hold(
            empty == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("an empty subject answered {empty:?}"),
        )?;
        let now = state(h, LAW, no)?;
        hold(now == ChangeState::Open, LAW, || {
            format!("the change is {now:?} after the refused merges")
        })?;
        let left = got(
            LAW,
            "a squash with a subject",
            h.merge_as(no, head, &c.base, MergeHow::Squash, Some(subject), false),
        )?;
        names_none(LAW, left)?;
        merged(h, LAW, no)
    }

    /// `set-draft` goes both ways: a change made a draft reads as a draft
    /// and cannot merge, asked again it is done, and made ready it reads
    /// as ready and merges. The fixture's change `no` is open, ready, and
    /// may merge at its head.
    pub fn set_draft_goes_both_ways(h: &mut dyn CodeHostWrites, no: ChangeNo) -> Law {
        const LAW: &str = "code_host::set_draft_goes_both_ways";
        let draft = |h: &mut dyn CodeHostWrites| -> Result<bool, Broken> {
            Ok(got(LAW, "the change", h.change(no, ALL_MAX))?.digest.draft)
        };
        hold(!draft(h)?, LAW, || "the fixture's change is a draft".into())?;
        got(LAW, "the draft", h.set_draft(no, true))?;
        hold(draft(h)?, LAW, || {
            "a change made a draft reads ready".into()
        })?;
        got(LAW, "the draft again", h.set_draft(no, true))?;
        hold(draft(h)?, LAW, || "a draft asked again reads ready".into())?;
        let head = got(LAW, "the change", h.change(no, ALL_MAX))?
            .digest
            .head_commit;
        let refused = h.merge(no, &head, MergeHow::Squash);
        hold(
            refused == Err(Outcome::Refused(Refusal::NotMergeable)),
            LAW,
            || format!("a merge of a draft answered {refused:?}"),
        )?;
        got(LAW, "the undo", h.set_draft(no, false))?;
        hold(!draft(h)?, LAW, || {
            "a change made ready reads a draft".into()
        })?;
        got(LAW, "the merge", h.merge(no, &head, MergeHow::Squash))?;
        merged(h, LAW, no)?;
        let closed = h.set_draft(no, true);
        hold(
            closed == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("a merged change made a draft answered {closed:?}"),
        )
    }

    /// `diff` past its limit is `Unread(TooLarge)`, and what its writer
    /// holds is no whole diff, only its beginning; at the diff's own
    /// length it is the whole diff, the same each time asked. The
    /// fixture's change `no` changes files enough that its diff is longer
    /// than `limit`.
    pub fn a_diff_past_its_limit_is_too_large(
        h: &mut dyn crate::CodeHost,
        no: ChangeNo,
        limit: u64,
    ) -> Law {
        const LAW: &str = "code_host::a_diff_past_its_limit_is_too_large";
        let mut whole = Vec::new();
        got(LAW, "the diff", h.diff(no, u64::MAX, &mut whole))?;
        hold((whole.len() as u64) > limit, LAW, || {
            format!(
                "the fixture's diff is {} bytes, not past {limit}",
                whole.len()
            )
        })?;
        let mut cut = Vec::new();
        let answer = h.diff(no, limit, &mut cut);
        hold(
            answer == Err(Outcome::Unread(crate::Unread::TooLarge)),
            LAW,
            || format!("a diff past its limit answered {answer:?}"),
        )?;
        hold(
            (cut.len() as u64) <= limit && whole.starts_with(&cut) && cut != whole,
            LAW,
            || format!("the cut wrote {} bytes of {}", cut.len(), whole.len()),
        )?;
        let mut again = Vec::new();
        got(
            LAW,
            "the diff at its own length",
            h.diff(no, whole.len() as u64, &mut again),
        )?;
        hold(again == whole, LAW, || {
            "the diff at its own length is not the whole diff".into()
        })
    }

    /// `merge-ways` answers the ways the project's settings let a change
    /// merge. The fixture's settings are `want`.
    pub fn merge_ways_are_the_projects(h: &mut dyn crate::CodeHost, want: crate::MergeWays) -> Law {
        const LAW: &str = "code_host::merge_ways_are_the_projects";
        let ways = got(LAW, "merge_ways", h.merge_ways())?;
        hold(ways == want, LAW, || {
            format!("merge_ways answered {ways:?}, the settings are {want:?}")
        })
    }
}

/// Laws of every list read: a whole list or the newest n.
pub mod lists {
    use std::fmt::Debug;
    use std::num::NonZeroU32;

    use super::{got, hold, Law};
    use crate::{Bound, Got, Outcome, Took, Unread, Whole, Window};

    /// A list read past its bound is `Unread(Cut)`, and read at its bound
    /// is whole. For lists, not searches. `read` reads the fixture's list
    /// of `held` items, `held` at least 2.
    pub fn past_the_bound_is_unread<T>(
        mut read: impl FnMut(Bound) -> Got<Whole<T>>,
        held: u32,
    ) -> Law {
        const LAW: &str = "lists::past_the_bound_is_unread";
        let (Some(at), Some(under)) = (Bound::new(held), Bound::new(held.saturating_sub(1))) else {
            return super::broken(LAW, "the fixture holds fewer than 2 items");
        };
        let whole = got(LAW, "the list at its bound", read(at))?;
        hold(whole.items().len() == held as usize, LAW, || {
            format!("at its bound it read {} of {held}", whole.items().len())
        })?;
        let cut = read(under).map(|w| w.items().len());
        hold(cut == Err(Outcome::Unread(Unread::Cut)), LAW, || {
            format!("one under its bound it answered {cut:?}")
        })
    }

    fn last<T>(
        read: &mut impl FnMut(Window) -> Got<Took<T>>,
        n: u32,
        law: &str,
    ) -> Result<Took<T>, super::Broken> {
        let n = NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
        got(law, "the newest n", read(Window::Last(n)))
    }

    /// The newest n of a list are its last n, each whole, never
    /// `Unread(Cut)`, for every n. `read` reads the fixture's list of
    /// `held` items.
    pub fn last_n_is_never_cut<T: PartialEq + Debug>(
        mut read: impl FnMut(Window) -> Got<Took<T>>,
        held: u32,
    ) -> Law {
        const LAW: &str = "lists::last_n_is_never_cut";
        let bound = Bound::new(held.max(1)).unwrap_or(crate::ALL_MAX);
        let whole = got(LAW, "the whole list", read(Window::Whole(bound)))?;
        for n in 1..=held + 1 {
            let took = last(&mut read, n, LAW)?;
            let skip = whole.items.len().saturating_sub(n as usize);
            hold(took.items[..] == whole.items[skip..], LAW, || {
                format!("the newest {n} are not the list's last {n}")
            })?;
        }
        Ok(())
    }

    /// `more` is true exactly when the site holds more than n, for every
    /// n, and false for a whole read. `read` reads the fixture's list of
    /// `held` items.
    pub fn more_is_exact<T>(mut read: impl FnMut(Window) -> Got<Took<T>>, held: u32) -> Law {
        const LAW: &str = "lists::more_is_exact";
        for n in 1..=held + 1 {
            let took = last(&mut read, n, LAW)?;
            hold(took.more == (held > n), LAW, || {
                format!("the newest {n} of {held} said more is {}", took.more)
            })?;
        }
        let bound = Bound::new(held.max(1)).unwrap_or(crate::ALL_MAX);
        let whole = got(LAW, "the whole list", read(Window::Whole(bound)))?;
        hold(!whole.more, LAW, || "a whole read said more".into())
    }
}

/// Laws of the joined reads.
pub mod board {
    use super::{got, hold, Law};
    use crate::{Blocker, Board, BoardAsk, Bound, Got, Outcome, TicketKey, Tickets};
    use std::num::NonZeroU64;

    /// `as_blockers` answers each number in the order asked, a repeated
    /// one each time, as the fixture says: what it names with its state,
    /// or the number's own outcome. The fixture's `want` holds an open
    /// and a closed ticket, an open, a merged and a closed change, and a
    /// number that names nothing (Decided 122).
    pub fn as_blockers_name_each_number(
        b: &mut dyn Board,
        want: &[(NonZeroU64, Got<Blocker>)],
    ) -> Law {
        const LAW: &str = "board::as_blockers_name_each_number";
        let numbers: Vec<NonZeroU64> = want.iter().map(|(n, _)| *n).collect();
        let got = b.as_blockers(&numbers);
        hold(got == want, LAW, || {
            format!("as_blockers gave {got:?}, not {want:?}")
        })
    }

    /// One ticket past a bound is `Unread` for that item, and the rest are
    /// answered. The fixture's open tickets include `big`, past the ask's
    /// bound, and at least one other within it.
    pub fn one_item_fails_alone(
        b: &mut dyn Board,
        ask: &BoardAsk,
        bound: Bound,
        big: &TicketKey,
    ) -> Law {
        const LAW: &str = "board::one_item_fails_alone";
        let work = got(LAW, "the open work", b.open_work(ask, bound))?;
        let items = work.items.items();
        let mine = items.iter().find(|(k, _)| k == big);
        hold(
            matches!(mine, Some((_, Err(Outcome::Unread(_))))),
            LAW,
            || {
                format!(
                    "the item past its bound answered {:?}",
                    mine.map(|(_, a)| a)
                )
            },
        )?;
        let rest: Vec<_> = items.iter().filter(|(k, _)| k != big).collect();
        hold(!rest.is_empty(), LAW, || {
            "the fixture has no other item".into()
        })?;
        hold(rest.iter().all(|(_, a)| a.is_ok()), LAW, || {
            "another item failed with it".into()
        })
    }

    /// Asked a window of history per kind, an item's history holds, of
    /// each kind named, what `Tickets::history` gives for that kind and
    /// window, and no event of a kind not named, so a busy kind cuts no
    /// other. A kind named twice is read by its first window. `more` is
    /// set when any kind's window held more. The
    /// fixture's `key` has events of a named kind past another's window.
    pub fn a_window_per_kind_cuts_no_other(
        b: &mut dyn Board,
        t: &mut dyn Tickets,
        key: &TicketKey,
        ask: &BoardAsk,
    ) -> Law {
        const LAW: &str = "board::a_window_per_kind_cuts_no_other";
        hold(!ask.history_by_kind.is_empty(), LAW, || {
            "the ask names no kind".into()
        })?;
        let item = got(LAW, "the work item", b.work_item(key, ask))?;
        let history = &item.ticket.history;
        let mut more = false;
        for (kind, window) in crate::board::first_of_each_kind(&ask.history_by_kind) {
            let want = got(
                LAW,
                "the kind's history",
                t.history(key, *window, Some(std::slice::from_ref(kind))),
            )?;
            more |= want.more;
            let have: Vec<_> = history
                .items
                .iter()
                .filter(|e| e.what.kind() == *kind)
                .cloned()
                .collect();
            hold(have == want.items, LAW, || {
                format!(
                    "{kind:?}: held {have:?}, the history gives {:?}",
                    want.items
                )
            })?;
        }
        let stray = history
            .items
            .iter()
            .find(|e| !ask.history_by_kind.iter().any(|(k, _)| *k == e.what.kind()));
        hold(stray.is_none(), LAW, || {
            format!("{stray:?} is of a kind not named")
        })?;
        hold(history.more == more, LAW, || {
            format!("more is {}, the windows say {more}", history.more)
        })
    }
}

/// Laws of a ticket's history.
pub mod history {
    use super::{got, hold, Law};
    use crate::{Depth, TicketKey, Tickets, Window, ALL_MAX};

    /// A ticket's history is oldest first, and its newest n are its last
    /// n. `ticket(Depth::All).history` and `history(Whole)` agree item for
    /// item: the same events, in the same order, each with the same
    /// fields. The fixture's ticket has a history of events with times.
    pub fn oldest_first(h: &mut dyn Tickets, key: &TicketKey) -> Law {
        const LAW: &str = "history::oldest_first";
        let whole = got(
            LAW,
            "the history",
            h.history(key, Window::Whole(ALL_MAX), None),
        )?;
        let times: Vec<_> = whole.items.iter().filter_map(|e| e.at).collect();
        hold(times.windows(2).all(|w| w[0] <= w[1]), LAW, || {
            "the history is not oldest first".into()
        })?;
        let ticket = got(LAW, "the ticket", h.ticket(key, Depth::All, None))?;
        hold(ticket.history.items == whole.items, LAW, || {
            "the ticket's history differs from the history read".into()
        })?;
        for n in 1..=whole.items.len() {
            let last = got(
                LAW,
                "the newest n",
                h.history(
                    key,
                    Window::Last(
                        std::num::NonZeroU32::new(n as u32).unwrap_or(std::num::NonZeroU32::MIN),
                    ),
                    None,
                ),
            )?;
            hold(
                last.items[..] == whole.items[whole.items.len() - n..],
                LAW,
                || format!("the newest {n} are not the last {n}"),
            )?;
        }
        Ok(())
    }
}

/// Laws of the blueprints port.
pub mod blueprints {
    use super::{got, hold, Law};
    use crate::{
        AccountKind, BlueprintNo, BlueprintWrites, Blueprints, Bound, ChangeNo, CodeHost,
        CommentId, Depth, Lost, MarkerEdit, Outcome, Relation,
    };

    /// `attachments_in` over a blueprint's text gives the ids
    /// `attachments` gives for it, in the same order, each with the link
    /// in the text, and nothing for a text with no link. The fixture's
    /// blueprint `no` links files in its body.
    pub fn attachments_in_a_text_are_the_blueprints(
        h: &mut dyn Blueprints,
        no: BlueprintNo,
    ) -> Law {
        const LAW: &str = "blueprints::attachments_in_a_text_are_the_blueprints";
        let body = got(LAW, "the blueprint", h.blueprint(no, Depth::All))?.body;
        let held = got(LAW, "the attachments", h.attachments(no))?.into_items();
        hold(!held.is_empty(), LAW, || "the fixture links no file".into())?;
        let found = got(LAW, "the text's links", h.attachments_in(&body))?;
        let ids = |all: &[crate::Attachment]| -> Vec<(String, String)> {
            all.iter()
                .map(|a| (a.id.as_str().to_string(), a.link.as_str().to_string()))
                .collect()
        };
        hold(ids(&found) == ids(&held), LAW, || {
            format!(
                "the text gives {:?}, attachments {:?}",
                ids(&found),
                ids(&held)
            )
        })?;
        let twice_text = format!("{body}\n{body}");
        let twice = got(LAW, "links twice", h.attachments_in(&twice_text))?;
        hold(ids(&twice) == ids(&held), LAW, || {
            "a link given twice is given twice".into()
        })?;
        let none = got(LAW, "plain text", h.attachments_in("no link here"))?;
        hold(none.is_empty(), LAW, || {
            format!("plain text gives {none:?}")
        })
    }

    /// A blueprint and a change carry their author's relation to the
    /// project as the fixture records it. The fixture's blueprint `no` and
    /// change `change` were written by an account of relation `want`.
    pub fn an_authors_relation_is_given(
        b: &mut dyn Blueprints,
        no: BlueprintNo,
        c: &mut dyn CodeHost,
        change: ChangeNo,
        want: Relation,
    ) -> Law {
        const LAW: &str = "blueprints::an_authors_relation_is_given";
        let bp = got(
            LAW,
            "the blueprint",
            b.blueprint(no, Depth::Cut { notes: 0 }),
        )?;
        hold(bp.author_relation == Some(want), LAW, || {
            format!(
                "the blueprint's author is {:?}, not {want:?}",
                bp.author_relation
            )
        })?;
        let ch = got(LAW, "the change", c.change(change, crate::ALL_MAX))?;
        hold(ch.digest.author_relation == Some(want), LAW, || {
            format!(
                "the change's author is {:?}, not {want:?}",
                ch.digest.author_relation
            )
        })
    }

    /// A number that names a change is no blueprint: `blueprint` and
    /// `several` answer it `NotFound`. The fixture's `change` is the
    /// number of a change, where blueprints and changes share one number
    /// space.
    pub fn a_changes_number_is_no_blueprint(h: &mut dyn Blueprints, change: BlueprintNo) -> Law {
        const LAW: &str = "blueprints::a_changes_number_is_no_blueprint";
        let depth = Depth::Cut { notes: 0 };
        let one = h.blueprint(change, depth).map(|b| b.no);
        hold(one == Err(Outcome::NotFound), LAW, || {
            format!("blueprint of a change's number answered {one:?}")
        })?;
        let several: Vec<_> = h
            .several(&[change], depth)
            .into_iter()
            .map(|(n, a)| (n, a.map(|b| b.no)))
            .collect();
        hold(several == [(change, Err(Outcome::NotFound))], LAW, || {
            format!("several of a change's number answered {several:?}")
        })
    }

    /// `body_edits_of` and `comment_edits_of` give, in the order asked,
    /// what `body_edits` and `comment_edits` give for each at `bound`, so a
    /// number or an id the site does not know fails alone and the bound
    /// holds for each item, not for the read; `body_edits_together` gives
    /// the same, as `Ok`. The fixture's `nos` and `ids`
    /// hold edited, unknown and repeated ones; run it at a bound some item
    /// passes too.
    pub fn several_edits_are_each_ones(
        h: &mut dyn Blueprints,
        nos: &[BlueprintNo],
        bound: Bound,
    ) -> Law {
        const LAW: &str = "blueprints::several_edits_are_each_ones";
        let each: Vec<_> = nos.iter().map(|&n| (n, h.body_edits(n, bound))).collect();
        let several = h.body_edits_of(nos, bound);
        hold(several == each, LAW, || {
            format!("body_edits_of gave {several:?}, one by one {each:?}")
        })?;
        let together = h.body_edits_together(nos, bound);
        hold(together.as_ref().is_ok_and(|t| *t == each), LAW, || {
            format!("body_edits_together gave {together:?}, one by one {each:?}")
        })
    }

    /// Each attachment of the blueprint `no` has its own link, and a name
    /// unless it was pasted. `named` are the fixture's named files, in the
    /// order its text links them; it also holds `pasted` pasted images.
    pub fn an_attachment_has_a_link_and_a_pasted_one_no_name(
        h: &mut dyn Blueprints,
        no: BlueprintNo,
        named: &[&str],
        pasted: usize,
    ) -> Law {
        const LAW: &str = "blueprints::an_attachment_has_a_link_and_a_pasted_one_no_name";
        let all = got(LAW, "the attachments", h.attachments(no))?.into_items();
        let names: Vec<&str> = all.iter().filter_map(|a| a.name.as_deref()).collect();
        hold(names == named, LAW, || {
            format!("named {names:?}, not {named:?}")
        })?;
        let unnamed = all.iter().filter(|a| a.name.is_none()).count();
        hold(unnamed == pasted, LAW, || {
            format!("{unnamed} with no name, not {pasted}")
        })?;
        let mut links: Vec<&str> = all.iter().map(|a| a.link.as_str()).collect();
        links.sort_unstable();
        links.dedup();
        hold(links.len() == all.len(), LAW, || {
            format!("{} links for {} attachments", links.len(), all.len())
        })
    }

    /// `edit_comment` edits only the factory's own comment, and only
    /// through the factory's own handle (`Actor::Ours`), at every standing.
    /// `h` is the factory's handle and `not_ours` a handle of the same site
    /// for another actor, the operator's or a person's. The fixture's
    /// blueprint `no` holds the comment `ours`, written by the factory's
    /// account, and `theirs`, written by other accounts: among them a
    /// comment of another bot, and one of an account that holds the
    /// factory's login under another id, so an implementation that knows
    /// the factory by its login, or by any bot, breaks the law.
    ///
    /// Through `not_ours` every one of them, the factory's own as well, is
    /// `Forbidden` and is not written. Through `h` each of `theirs` is
    /// `Forbidden` and is not written, its text and revision as they were;
    /// the factory's own comment is edited and its revision moves.
    pub fn only_its_own_comment_is_edited(
        h: &mut dyn BlueprintWrites,
        not_ours: &mut dyn BlueprintWrites,
        no: BlueprintNo,
        ours: &CommentId,
        theirs: &[CommentId],
    ) -> Law {
        const LAW: &str = "blueprints::only_its_own_comment_is_edited";
        fn find(
            h: &mut dyn BlueprintWrites,
            no: BlueprintNo,
            id: &CommentId,
        ) -> Result<crate::Comment, super::Broken> {
            let bound = Bound::new(100).expect("a bound above zero");
            let all = got(LAW, "the comments", h.comments(no, bound))?.into_items();
            all.into_iter()
                .find(|c| c.id == *id)
                .ok_or_else(|| super::Broken {
                    law: LAW.into(),
                    what: format!("the fixture holds no comment {id:?}"),
                })
        }
        fn fixture(what: &str) -> super::Broken {
            super::Broken {
                law: LAW.into(),
                what: format!("the fixture holds no {what}"),
            }
        }
        /// `by` edits `id`, or `h` where `by` is None, and is `Forbidden`;
        /// `h` then reads it unchanged.
        fn refused(
            h: &mut dyn BlueprintWrites,
            by: Option<&mut dyn BlueprintWrites>,
            no: BlueprintNo,
            id: &CommentId,
            whose: &str,
        ) -> Law {
            let before = find(h, no, id)?;
            let (body, keep) = ("Taken over.", MarkerEdit::default());
            let got = match by {
                Some(other) => other.edit_comment(id, body, &keep, &before.revision),
                None => h.edit_comment(id, body, &keep, &before.revision),
            };
            hold(got == Err(Outcome::Forbidden), LAW, || {
                format!("editing {whose} {id:?} answered {got:?}")
            })?;
            let after = find(h, no, id)?;
            hold(
                after.revision == before.revision && after.body == before.body,
                LAW,
                || format!("a refused edit wrote {whose} {id:?}"),
            )
        }
        let mine = find(h, no, ours)?;
        let me = mine
            .author
            .clone()
            .filter(|a| a.id.is_some())
            .ok_or_else(|| fixture("author with an id on the factory's comment"))?;
        let mut authors = Vec::new();
        for id in theirs {
            authors.push(find(h, no, id)?.author);
        }
        let others = || authors.iter().flatten().filter(|a| a.id != me.id);
        if !others().any(|a| a.kind == AccountKind::Bot && a.login != me.login) {
            return Err(fixture("comment of another bot"));
        }
        if !others().any(|a| a.login == me.login && a.id.is_some()) {
            return Err(fixture(
                "comment of another account under the factory's login",
            ));
        }
        let not_ours_comment = "through a handle not the factory's, the factory's comment";
        refused(h, Some(&mut *not_ours), no, ours, not_ours_comment)?;
        for id in theirs {
            let whose = "through a handle not the factory's, another account's comment";
            refused(h, Some(&mut *not_ours), no, id, whose)?;
            refused(h, None, no, id, "another account's comment")?;
        }
        got(
            LAW,
            "the edit of our own",
            h.edit_comment(
                ours,
                "Ours, edited.",
                &MarkerEdit::default(),
                &mine.revision,
            ),
        )?;
        let edited = find(h, no, ours)?;
        hold(
            edited.revision != mine.revision && edited.body == "Ours, edited.",
            LAW,
            || "our own comment's edit did not land".into(),
        )
    }

    /// An edit moves the revision, and an edit at the old revision is then
    /// `Conflict(Changed)`.
    pub fn an_edit_moves_the_revision(h: &mut dyn BlueprintWrites, no: BlueprintNo) -> Law {
        const LAW: &str = "blueprints::an_edit_moves_the_revision";
        let depth = Depth::Cut { notes: 0 };
        let before = got(LAW, "the blueprint", h.blueprint(no, depth))?;
        let body = format!("{}\n\nEdited.", before.body);
        got(
            LAW,
            "the edit",
            h.edit(
                no,
                None,
                Some(&body),
                &MarkerEdit::default(),
                &before.revision,
            ),
        )?;
        let after = got(LAW, "the blueprint again", h.blueprint(no, depth))?;
        hold(after.revision != before.revision, LAW, || {
            "the edit did not move the revision".into()
        })?;
        let again = h.edit(
            no,
            None,
            Some("Stale."),
            &MarkerEdit::default(),
            &before.revision,
        );
        hold(again == Err(Outcome::Conflict(Lost::Changed)), LAW, || {
            format!("an edit at the old revision answered {again:?}")
        })
    }
}

/// Laws of `Cites::link`.
pub mod cites {
    use super::{got, hold, Law};
    use crate::{
        BlueprintNo, Blueprints, ChangeNo, Cite, CodeHost, Depth, Mark, Ref, TicketKey, Tickets,
    };

    /// `link` of an item of this project is the link its own read gives,
    /// on each port's handle; of a mark, a marker or an item of another
    /// project it is None. The fixture holds ticket `key`, blueprint `no`
    /// and change `change`; `elsewhere` names an item of another project.
    pub fn a_link_is_the_items_own(
        t: &mut dyn Tickets,
        key: &TicketKey,
        b: &mut dyn Blueprints,
        no: BlueprintNo,
        c: &mut dyn CodeHost,
        change: ChangeNo,
        elsewhere: Ref<TicketKey>,
    ) -> Law {
        const LAW: &str = "cites::a_link_is_the_items_own";
        let ticket = got(
            LAW,
            "the ticket",
            t.ticket(key, Depth::Cut { notes: 0 }, None),
        )?;
        let blueprint = got(
            LAW,
            "the blueprint",
            b.blueprint(no, Depth::Cut { notes: 0 }),
        )?;
        let digest = got(LAW, "the change", c.change(change, crate::ALL_MAX))?.digest;
        let cases = [
            (
                t.link(&Cite::Ticket(Ref::Here(key.clone()))),
                ticket.digest.link,
            ),
            (b.link(&Cite::Blueprint(Ref::Here(no))), blueprint.link),
            (c.link(&Cite::Change(Ref::Here(change))), digest.link),
        ];
        for (have, want) in cases {
            hold(have.as_ref() == Some(&want), LAW, || {
                format!("linked {have:?}, the read gives {want:?}")
            })?;
        }
        for what in [Cite::Mark(Mark::Epic), Cite::Ticket(elsewhere)] {
            let have = t.link(&what);
            hold(have.is_none(), LAW, || format!("{what:?} linked {have:?}"))?;
        }
        Ok(())
    }
}

/// Laws of naming a mark: on a terminal, in a log and in a body.
pub mod marks {
    use super::{got, hold, Law};
    use crate::{
        Act, BlueprintNo, BlueprintWrites, Bound, Choice, Cite, Mark, MarkHeld, MarkName, Outcome,
        Refusal, Site, State, TicketWrites,
    };

    /// The marks read keeps a mark's making time across a rename: the
    /// fixture's spec made `mark` and `marks` answers a time for it, and
    /// after `rename` renames it to `renamed` on the site the mark
    /// stands under the new name at the same time. A site that says
    /// nothing of when a mark was made breaks this law: it is the site's
    /// own word of the making.
    pub fn a_mark_keeps_its_time_over_a_rename(
        h: &mut dyn TicketWrites,
        mark: &Mark,
        renamed: &Mark,
        bound: Bound,
        rename: &mut dyn FnMut(),
    ) -> Law {
        const LAW: &str = "marks::a_mark_keeps_its_time_over_a_rename";
        let made_at =
            |marks: &[MarkHeld], m: &Mark| marks.iter().find(|x| x.mark == *m).map(|x| x.created);
        let before = got(LAW, "the marks", h.marks(bound))?.into_items();
        let made = match made_at(&before, mark) {
            Some(Some(at)) => at,
            other => {
                return super::broken(
                    LAW,
                    format!("{mark:?} is held made at {other:?}, not at a time"),
                )
            }
        };
        hold(made_at(&before, renamed).is_none(), LAW, || {
            format!("the site holds {renamed:?} before the rename")
        })?;
        rename();
        let after = got(LAW, "the marks after", h.marks(bound))?.into_items();
        hold(made_at(&after, mark).is_none(), LAW, || {
            format!("marks still holds {mark:?} after the rename")
        })?;
        let now = made_at(&after, renamed).flatten();
        hold(now == Some(made), LAW, || {
            format!("{renamed:?} is made at {now:?} after the rename, {mark:?} stood at {made:?}")
        })
    }

    /// `prepare_one` makes the one factory mark held: `marks` then names
    /// it, whatever the others; a second call is done too; a project's own
    /// mark is `Refused(Invalid)` (Decided 127). The fixture's site holds
    /// none of the factory's marks yet.
    pub fn prepare_one_makes_the_mark_held(h: &mut dyn TicketWrites, mark: &Mark) -> Law {
        const LAW: &str = "marks::prepare_one_makes_the_mark_held";
        let held = |h: &mut dyn TicketWrites| -> Result<bool, super::Broken> {
            let all = got(LAW, "the marks", h.marks(crate::ALL_MAX))?.into_items();
            Ok(all.iter().any(|m| m.mark == *mark))
        };
        hold(!held(h)?, LAW, || format!("{mark:?} was held before"))?;
        got(LAW, "prepare_one", h.prepare_one(mark))?;
        hold(held(h)?, LAW, || format!("{mark:?} is not held after"))?;
        got(LAW, "prepare_one again", h.prepare_one(mark))?;
        let own = Mark::Project(MarkName::new("ours").unwrap());
        let answer = h.prepare_one(&own);
        hold(
            answer == Err(Outcome::Refused(Refusal::Invalid)),
            LAW,
            || format!("a project's own mark answered {answer:?}"),
        )
    }

    /// The variants listed, every one of the enum but `Unknown`. The match
    /// has no arm for the rest, so a variant added to the enum stops the
    /// build here until it is listed.
    macro_rules! every {
        ($ty:ident: $($v:ident),+ $(,)?) => {{
            let _ = |w: $ty| match w {
                $($ty::$v)|+ | $ty::Unknown => (),
            };
            [$($ty::$v),+]
        }};
    }

    /// Every word of the factory this copy knows, as a mark: each act,
    /// state and choice, and the epic mark.
    pub fn factory_marks() -> Vec<Mark> {
        let acts = every!(Act: Approve, Plan, Refine, Finish, Block, Pause);
        let states = every!(
            State: Running,
            Planning,
            Refreshing,
            AwaitingMerge,
            Shipped,
            Question,
            NeedsPerson,
            Replaced,
            Refined,
            Escalated,
            Proposal
        );
        let choices = every!(Choice: Lean, Classic);
        let mut all: Vec<Mark> = acts.into_iter().map(Mark::Act).collect();
        all.extend(states.into_iter().map(Mark::State));
        all.extend(choices.into_iter().map(Mark::Choice));
        all.push(Mark::Epic);
        all
    }

    /// Every mark names a word: each of `factory_marks` and each of the
    /// fixture's `project` marks names a word of its own, not empty and
    /// unlike any other. `Mark::Unknown` names `""`.
    pub fn every_mark_names_a_word(site: &dyn Site, project: &[Mark]) -> Law {
        const LAW: &str = "marks::every_mark_names_a_word";
        let mut seen: Vec<(String, Mark)> = Vec::new();
        for m in factory_marks().iter().chain(project) {
            let name = site.mark_name(m);
            hold(!name.trim().is_empty(), LAW, || {
                format!("{m:?} names nothing")
            })?;
            if let Some((_, other)) = seen.iter().find(|(n, _)| *n == name) {
                return super::broken(LAW, format!("{m:?} and {other:?} both name {name:?}"));
            }
            seen.push((name, m.clone()));
        }
        let unknown = site.mark_name(&Mark::Unknown);
        hold(unknown.is_empty(), LAW, || {
            format!("an unknown mark names {unknown:?}")
        })
    }

    /// `Cite::Mark` in a body reads back as that mark's name: written in a
    /// comment on the blueprint `no`, the text reads back holding the word
    /// `Site::mark_name` gives, and no marker. `Mark::Unknown` cites as
    /// `""`. `h` is a handle of `site`.
    pub fn a_cited_mark_reads_back_as_its_name(
        site: &dyn Site,
        h: &mut dyn BlueprintWrites,
        no: BlueprintNo,
        mark: &Mark,
    ) -> Law {
        const LAW: &str = "marks::a_cited_mark_reads_back_as_its_name";
        let unknown = h.cite(&Cite::Mark(Mark::Unknown));
        hold(unknown.is_empty(), LAW, || {
            format!("an unknown mark cites as {unknown:?}")
        })?;
        let name = site.mark_name(mark);
        hold(!name.is_empty(), LAW, || format!("{mark:?} names nothing"))?;
        let text = h.cite(&Cite::Mark(mark.clone()));
        let posted = got(LAW, "the comment", h.comment(no, &text, &[]))?;
        let mut answers = h.comments_by_id(std::slice::from_ref(&posted.id));
        let c = match answers.pop() {
            Some((_, answer)) => got(LAW, "the comment read back", answer)?,
            None => return super::broken(LAW, "the comment was not answered"),
        };
        hold(c.body.contains(&name), LAW, || {
            format!("{text:?} read back as {:?}, without {name:?}", c.body)
        })?;
        hold(c.markers.is_empty(), LAW, || {
            format!("{text:?} read as {:?}", c.markers)
        })
    }
}

/// Laws of the deltas: a long history read over several passes.
pub mod delta {
    use std::fmt::Debug;

    use super::{got, hold, Law};
    use crate::{
        BlueprintNo, Blueprints, Bound, ChangeNo, CodeHost, CodeHostWrites, Cursor, Got, TicketKey,
        Tickets, ALL_MAX,
    };

    /// A ticket in the delta carries its parts, whole: the `parts` of
    /// its change are the `parts` read of the same ticket, in the same
    /// order. The fixture holds `key` with at least one part.
    pub fn a_changed_ticket_has_its_parts(t: &mut dyn Tickets, key: &TicketKey) -> Law {
        const LAW: &str = "delta::a_changed_ticket_has_its_parts";
        let delta = got(LAW, "the delta", t.delta(None, ALL_MAX))?;
        let change = match delta.tickets.iter().find(|c| c.digest.key == *key) {
            Some(c) => c,
            None => return super::broken(LAW, format!("the delta holds no change of {key:?}")),
        };
        let parts = got(LAW, "the parts", t.parts(key))?.into_items();
        hold(change.parts == parts, LAW, || {
            format!(
                "the delta holds {:?} as the parts of {key:?}, the read holds {parts:?}",
                change.parts
            )
        })
    }

    /// A comment written on a change after a cursor is in the code host's
    /// delta from that cursor, with its change, and in neither the tickets'
    /// notes nor the blueprints' comments from theirs. The fixture's change
    /// `no` is open; `t` and `b` read the same project.
    pub fn a_change_comment_is_in_the_change_delta(
        h: &mut dyn CodeHostWrites,
        t: &mut dyn Tickets,
        b: &mut dyn Blueprints,
        no: ChangeNo,
    ) -> Law {
        const LAW: &str = "delta::a_change_comment_is_in_the_change_delta";
        let from_c = got(LAW, "the change delta", h.delta(None, ALL_MAX))?.next;
        let from_t = got(LAW, "the tickets' delta", t.delta(None, ALL_MAX))?.next;
        let from_b = got(LAW, "the blueprints' delta", b.delta(None, ALL_MAX))?.next;
        let id = got(LAW, "the comment", h.comment_change(no, "Seen.", &[]))?.id;
        let c = got(LAW, "the change delta", h.delta(Some(&from_c), ALL_MAX))?;
        hold(
            c.comments.iter().any(|(n, k)| *n == no && k.id == id),
            LAW,
            || format!("the change delta holds {:?}", c.comments),
        )?;
        let notes = got(LAW, "the tickets' delta", t.delta(Some(&from_t), ALL_MAX))?.notes;
        hold(notes.iter().all(|(_, k)| k.id != id), LAW, || {
            "a change's comment is a ticket's note".into()
        })?;
        let comments = got(
            LAW,
            "the blueprints' delta",
            b.delta(Some(&from_b), ALL_MAX),
        )?
        .comments;
        hold(comments.iter().all(|(_, k)| k.id != id), LAW, || {
            "a change's comment is a blueprint's comment".into()
        })
    }

    /// A page as the law reads it: the two lists, where the next starts,
    /// and whether more wait.
    type Page<A, B> = (Vec<A>, Vec<B>, Cursor, bool);

    /// The pages a walk may take for each change of its fixture, and once more
    /// for its end. A component may ask three times for a change it holds back,
    /// each time in a page of none, and the page that gives it is a fourth.
    const PAGES_A_CHANGE: usize = 4;

    /// Read from `from` a page of `page` at a time: every page but the last
    /// holds at most `page` changes with `more`, the last holds the rest
    /// without, and the pages in order are the whole delta, each list in its
    /// order. A page with `more` may hold none, several in a row too, with a
    /// `next` that moved or not: the next change is held back, or all that was
    /// read is passed over. The law reads on, as a caller's next pass does,
    /// and nothing writes meanwhile, so the walk ends within
    /// [`PAGES_A_CHANGE`]. `held` names the place among `late` of a change
    /// that the site holds back and goes on past: the whole delta is without
    /// it and says `more`, and the pages give each of the `late` once, at any
    /// place. Read on from the last `next`, nothing has changed. Past the
    /// bound is never `Unread(Cut)`. The fixture holds more changes than a
    /// page and no more than `ALL_MAX`.
    fn pages_resume<A: PartialEq + Debug, B: PartialEq + Debug>(
        law: &str,
        mut read: impl FnMut(Option<&Cursor>, Bound) -> Got<Page<A, B>>,
        from: Option<&Cursor>,
        page: Bound,
        (late, held): (usize, impl Fn(&A) -> Option<usize>),
    ) -> Law {
        let (whole_a, whole_b, _, more) = got(law, "the whole delta", read(from, ALL_MAX))?;
        hold(more == (late > 0), law, || {
            format!("the whole delta says more {more}, {late} are held back")
        })?;
        let total = whole_a.len() + whole_b.len() + late;
        let size = page.get() as usize;
        hold(total > size, law, || {
            format!("the fixture holds {total} changes, no more than a page")
        })?;
        let (mut a, mut b, mut came) = (Vec::new(), Vec::new(), Vec::new());
        let mut at = from.cloned();
        let mut done = false;
        let most = PAGES_A_CHANGE * (total + 1);
        for _ in 0..most {
            let (pa, pb, next, more) = got(law, "a page", read(at.as_ref(), page))?;
            let n = pa.len() + pb.len();
            hold(n <= size, law, || {
                format!("a page of {n} changes with more {more}, the bound {size}")
            })?;
            for change in pa {
                match held(&change) {
                    Some(place) => came.push(place),
                    None => a.push(change),
                }
            }
            b.extend(pb);
            at = Some(next);
            if !more {
                done = true;
                break;
            }
        }
        hold(done, law, || {
            format!("{total} changes did not end within {most} pages")
        })?;
        hold(a == whole_a && b == whole_b, law, || {
            format!("the pages read {a:?} and {b:?}, not {whole_a:?} and {whole_b:?}")
        })?;
        came.sort_unstable();
        hold(came.iter().copied().eq(0..late), law, || {
            format!("of {late} held back the pages gave {came:?}")
        })?;
        let (ra, rb, _, more) = got(law, "the delta after", read(at.as_ref(), page))?;
        hold(ra.is_empty() && rb.is_empty() && !more, law, || {
            format!("after the last page read {ra:?} and {rb:?}")
        })
    }

    /// A change touched in the site's last seconds is held back, and comes once
    /// a minute is over: the first read is without it and says `more`, and
    /// after `minute` the read from that answer's `next` gives it once and
    /// says that nothing waits.
    fn waits_a_minute<A: Debug, B: Debug>(
        law: &str,
        mut read: impl FnMut(Option<&Cursor>) -> Got<Page<A, B>>,
        touched: impl Fn(&A) -> bool,
        minute: &mut dyn FnMut(),
    ) -> Law {
        let (held, _, next, more) = got(law, "the read in the seconds", read(None))?;
        hold(more && !held.iter().any(&touched), law, || {
            format!("in the change's own seconds it says more {more} and gives {held:?}")
        })?;
        minute();
        let (given, _, next, more) = got(law, "the read a minute on", read(Some(&next)))?;
        hold(
            !more && given.iter().filter(|a| touched(a)).count() == 1,
            law,
            || format!("a minute on it says more {more} and gives {given:?}"),
        )?;
        let (again, _, _, more) = got(law, "the read after", read(Some(&next)))?;
        hold(!more && !again.iter().any(&touched), law, || {
            format!("after that it says more {more} and gives {again:?}")
        })
    }

    /// `Tickets::delta` holds the ticket `key` back, touched in the site's
    /// last seconds, until `minute` let a minute pass.
    pub fn a_touched_ticket_waits_a_minute(
        h: &mut dyn Tickets,
        key: &TicketKey,
        minute: &mut dyn FnMut(),
    ) -> Law {
        waits_a_minute(
            "delta::a_touched_ticket_waits_a_minute",
            |f| {
                h.delta(f, ALL_MAX)
                    .map(|d| (d.tickets, d.notes, d.next, d.more))
            },
            |c| c.digest.key == *key,
            minute,
        )
    }

    /// As [`a_touched_ticket_waits_a_minute`], of `Blueprints::delta` and the
    /// blueprint `no`.
    pub fn a_touched_blueprint_waits_a_minute(
        h: &mut dyn Blueprints,
        no: BlueprintNo,
        minute: &mut dyn FnMut(),
    ) -> Law {
        waits_a_minute(
            "delta::a_touched_blueprint_waits_a_minute",
            |f| {
                h.delta(f, ALL_MAX)
                    .map(|d| (d.blueprints, d.comments, d.next, d.more))
            },
            |c| c.no == no,
            minute,
        )
    }

    /// As [`a_touched_ticket_waits_a_minute`], of `CodeHost::delta` and the
    /// change `no`.
    pub fn a_touched_change_waits_a_minute(
        h: &mut dyn CodeHost,
        no: ChangeNo,
        minute: &mut dyn FnMut(),
    ) -> Law {
        waits_a_minute(
            "delta::a_touched_change_waits_a_minute",
            |f| {
                h.delta(f, ALL_MAX)
                    .map(|d| (d.changes, d.comments, d.next, d.more))
            },
            |c| c.no == no,
            minute,
        )
    }

    /// `Tickets::delta` pages from `from`, `page` changes at a time.
    pub fn tickets_page_on(h: &mut dyn Tickets, from: Option<&Cursor>, page: Bound) -> Law {
        pages_resume(
            "delta::tickets_page_on",
            |f, b| h.delta(f, b).map(|d| (d.tickets, d.notes, d.next, d.more)),
            from,
            page,
            (0, |_| None),
        )
    }

    /// `Blueprints::delta` pages from `from`, `page` changes at a time.
    pub fn blueprints_page_on(h: &mut dyn Blueprints, from: Option<&Cursor>, page: Bound) -> Law {
        pages_resume(
            "delta::blueprints_page_on",
            |f, b| {
                h.delta(f, b)
                    .map(|d| (d.blueprints, d.comments, d.next, d.more))
            },
            from,
            page,
            (0, |_| None),
        )
    }

    /// `CodeHost::delta` pages from `from`, `page` changes at a time. The
    /// site holds the changes `late` back and goes on past them: each comes
    /// with a later page.
    pub fn changes_page_on(
        h: &mut dyn CodeHost,
        from: Option<&Cursor>,
        page: Bound,
        late: &[ChangeNo],
    ) -> Law {
        pages_resume(
            "delta::changes_page_on",
            |f, b| {
                h.delta(f, b)
                    .map(|d| (d.changes, d.comments, d.next, d.more))
            },
            from,
            page,
            (late.len(), |c: &crate::ChangeDigest| {
                late.iter().position(|no| *no == c.no)
            }),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Five changes in the first list, read from a cursor that is the
        /// index of the next one, at most `most` a page past the bound.
        fn paged(most: usize) -> impl FnMut(Option<&Cursor>, Bound) -> Got<Page<u32, u32>> {
            move |from, bound| {
                let all: Vec<u32> = (0..5).collect();
                let start: usize = from.map_or(0, |c| c.as_str().parse().unwrap());
                let take = if bound == ALL_MAX { all.len() } else { most };
                let end = (start + take).min(all.len());
                let more = end < all.len();
                Ok((
                    all[start..end].to_vec(),
                    vec![],
                    Cursor::new(end.to_string()),
                    more,
                ))
            }
        }

        /// The law over pages of two of `read`, which holds nothing back.
        fn law(read: impl FnMut(Option<&Cursor>, Bound) -> Got<Page<u32, u32>>) -> Law {
            pages_resume("pages", read, None, Bound::new(2).unwrap(), (0, |_| None))
        }

        fn breaks(read: impl FnMut(Option<&Cursor>, Bound) -> Got<Page<u32, u32>>, why: &str) {
            let what = law(read).unwrap_err().what;
            assert!(what.contains(why), "{what}");
        }

        #[test]
        fn a_short_page_with_more_holds() {
            assert_eq!(law(paged(1)), Ok(()));
        }

        #[test]
        fn empty_pages_that_never_end_break_the_law() {
            breaks(paged(0), "did not end within 24 pages");
        }

        /// Pages of two, with `none` pages of none and `more` before each.
        /// Their cursor is the one they were asked with, or, where `moves`,
        /// another one of the same place, or it goes on past `lost` changes.
        fn emptied(
            none: usize,
            moves: bool,
            lost: usize,
        ) -> impl FnMut(Option<&Cursor>, Bound) -> Got<Page<u32, u32>> {
            let mut pages = paged(2);
            let mut left = none;
            move |from, bound| {
                let at = from.map_or("0", |c| c.as_str()).trim_end_matches('.');
                let place = Cursor::new(at);
                if bound == ALL_MAX || left == 0 || at == "5" {
                    left = none;
                    return pages(Some(&place), bound);
                }
                left -= 1;
                let at = at.parse::<usize>().unwrap() + lost;
                let dots = if moves {
                    ".".repeat(none - left)
                } else {
                    String::new()
                };
                Ok((vec![], vec![], Cursor::new(format!("{at}{dots}")), true))
            }
        }

        #[test]
        fn empty_pages_in_a_row_hold_whether_next_moves_or_not() {
            for none in 1..=3 {
                for moves in [false, true] {
                    assert_eq!(law(emptied(none, moves, 0)), Ok(()), "{none} {moves}");
                }
            }
        }

        #[test]
        fn an_empty_page_that_goes_past_a_change_breaks_the_law() {
            breaks(emptied(1, true, 1), "the pages read");
        }

        #[test]
        fn a_page_past_the_bound_breaks_the_law() {
            breaks(paged(3), "a page of 3 changes");
        }
    }
}

/// Laws of the searches.
pub mod search {
    use std::fmt::Debug;
    use std::num::NonZeroU32;

    use super::{got, hold, Law};
    use crate::{Got, Took, Within};

    fn n(k: u32) -> NonZeroU32 {
        NonZeroU32::new(k).unwrap_or(NonZeroU32::MIN)
    }

    /// The first n hits in the site's order, with `more` exact: each first
    /// n is the start of a longer ask. `search` asks the fixture's words,
    /// which `held` items match.
    pub fn first_n_by_relevance<T: PartialEq + Debug>(
        mut search: impl FnMut(NonZeroU32) -> Got<Took<T>>,
        held: u32,
    ) -> Law {
        const LAW: &str = "search::first_n_by_relevance";
        let all = got(LAW, "every hit", search(n(held + 1)))?;
        hold(all.items.len() == held as usize && !all.more, LAW, || {
            format!(
                "asked {} it found {}, more {}",
                held + 1,
                all.items.len(),
                all.more
            )
        })?;
        for k in 1..=held {
            let first = got(LAW, "the first n", search(n(k)))?;
            hold(first.items[..] == all.items[..k as usize], LAW, || {
                format!("the first {k} are not the start of every hit")
            })?;
            hold(first.more == (held > k), LAW, || {
                format!("the first {k} of {held} said more is {}", first.more)
            })?;
        }
        Ok(())
    }

    /// A search of titles finds only items whose title holds every word,
    /// ASCII case folded, and finds fewer than a search of everything. The
    /// fixture holds an item with the words in its title and one with them
    /// in its text alone.
    pub fn titles_only_matches_titles<T: PartialEq + Debug>(
        mut search: impl FnMut(Within) -> Got<Took<T>>,
        title: impl Fn(&T) -> &str,
        words: &str,
    ) -> Law {
        const LAW: &str = "search::titles_only_matches_titles";
        let titles = got(LAW, "a search of titles", search(Within::Titles))?;
        let all = got(LAW, "a search of everything", search(Within::Everything))?;
        hold(!titles.items.is_empty(), LAW, || "no title matched".into())?;
        for hit in &titles.items {
            let t = title(hit).to_ascii_lowercase();
            hold(
                words
                    .split_whitespace()
                    .all(|w| t.contains(&w.to_ascii_lowercase())),
                LAW,
                || format!("{hit:?} matched by its text"),
            )?;
            hold(all.items.contains(hit), LAW, || {
                format!("{hit:?} is a title hit and no hit of everything")
            })?;
        }
        hold(all.items.len() > titles.items.len(), LAW, || {
            "a search of everything found no more than one of titles".into()
        })
    }

    /// Words that spell a site's qualifiers (another project, another kind
    /// of item, a mark) are words: a search of titles finds only hits whose
    /// title holds them as text, and a search of everything only hits whose
    /// title or text holds them, and each finds at least one. `search`
    /// searches for the words it is given; `text` answers a hit's title and
    /// text together, as the caller reads them. The fixture's words are
    /// plain ASCII, each in a title and in a text alone. An adapter may
    /// filter the site's hits to keep this law: the words, never the
    /// site's qualifiers, decide a hit.
    pub fn words_never_widen<T: Debug>(
        mut search: impl FnMut(&str, Within) -> Got<Took<T>>,
        title: impl Fn(&T) -> &str,
        text: impl Fn(&T) -> String,
        words: &[&str],
    ) -> Law {
        const LAW: &str = "search::words_never_widen";
        for w in words {
            let word = w.to_ascii_lowercase();
            for within in [Within::Titles, Within::Everything] {
                let hits = got(LAW, "a search", search(w, within))?;
                hold(!hits.items.is_empty(), LAW, || {
                    format!("{w:?} in {within:?} found nothing")
                })?;
                for hit in &hits.items {
                    let holds = match within {
                        Within::Titles => title(hit).to_ascii_lowercase().contains(&word),
                        Within::Everything => text(hit).to_ascii_lowercase().contains(&word),
                    };
                    hold(holds, LAW, || {
                        format!("{w:?} in {within:?} found {hit:?}, which does not hold it")
                    })?;
                }
            }
        }
        Ok(())
    }
}

/// Laws of the markers, read from a blueprint's body, a comment or a
/// ticket's note.
pub mod markers {
    use super::{got, hold, Broken, Law};
    use crate::{
        BlueprintNo, BlueprintWrites, Blueprints, Cite, CommentId, Depth, Marker, MarkerEdit,
        MarkerKind, Site, TicketKey, Tickets, Window, ALL_MAX,
    };

    /// A text that stands in one of the site's own writable markers
    /// reads as holding a marker of ours: `holds_marker` is true for the
    /// text `Site::marker_text` answers for each. A site that cannot
    /// tell answers true as ever, so a text is never written out because
    /// the site was silent.
    pub fn a_written_marker_is_held(site: &dyn Site, markers: &[Marker]) -> Law {
        const LAW: &str = "markers::a_written_marker_is_held";
        for m in markers {
            if !m.writable() {
                continue;
            }
            let text = site.marker_text(m);
            if text.is_empty() {
                continue;
            }
            hold(site.holds_marker(&text), LAW, || {
                format!("{m:?} stands as {text:?}, which the site says holds no marker")
            })?;
        }
        Ok(())
    }

    /// The text a marker law reads, through the handle that reads it.
    pub enum Text<'a> {
        /// A blueprint's body.
        Body(&'a mut dyn Blueprints, BlueprintNo),
        /// A comment on a blueprint, by its id.
        Comment(&'a mut dyn Blueprints, CommentId),
        /// A note on a ticket, by its id.
        Note(&'a mut dyn Tickets, TicketKey, CommentId),
    }

    /// The markers of the text, in the order the port answers them.
    fn read(at: &mut Text<'_>, law: &str) -> Result<Vec<Marker>, Broken> {
        match at {
            Text::Body(h, no) => Ok(got(
                law,
                "the blueprint",
                h.blueprint(*no, Depth::Cut { notes: 0 }),
            )?
            .markers),
            Text::Comment(h, id) => {
                let mut answers = h.comments_by_id(std::slice::from_ref(id));
                match answers.pop() {
                    Some((_, answer)) => Ok(got(law, "the comment", answer)?.markers),
                    None => Err(Broken {
                        law: law.to_string(),
                        what: "the comment was not answered".into(),
                    }),
                }
            }
            Text::Note(h, key, id) => {
                let notes = got(law, "the notes", h.notes(key, Window::Whole(ALL_MAX)))?;
                match notes.items.into_iter().find(|c| c.id == *id) {
                    Some(c) => Ok(c.markers),
                    None => Err(Broken {
                        law: law.to_string(),
                        what: "the note is not among the ticket's notes".into(),
                    }),
                }
            }
        }
    }

    fn is_readable(m: &Marker) -> bool {
        !matches!(m, Marker::Unreadable { .. } | Marker::Bare { .. })
    }

    fn readable_of(markers: &[Marker], kind: &MarkerKind) -> bool {
        markers.iter().any(|m| m.kind() == *kind && is_readable(m))
    }

    fn unreadable(mut at: Text<'_>, law: &str, kind: &MarkerKind) -> Law {
        let markers = read(&mut at, law)?;
        hold(
            markers.contains(&Marker::Unreadable { kind: kind.clone() }),
            law,
            || format!("no unreadable {kind:?} in {markers:?}"),
        )?;
        hold(!readable_of(&markers, kind), law, || {
            format!("a {kind:?} read in {markers:?}")
        })
    }

    /// A marker in a quote or in code is no marker. The fixture's text
    /// quotes one, and holds no other.
    pub fn a_quoted_marker_is_no_marker(mut at: Text<'_>) -> Law {
        const LAW: &str = "markers::a_quoted_marker_is_no_marker";
        let markers = read(&mut at, LAW)?;
        hold(markers.is_empty(), LAW, || format!("read {markers:?}"))
    }

    /// A cited marker is no marker to the port's reader, which skips
    /// quotes and code: `Cite::Marker` of a writable marker holds `typed`,
    /// the text a person types to make it as the site's adapter writes it,
    /// and, written in a comment on the blueprint `no`, reads back holding
    /// that text and no marker. A marker that is not writable (unknown,
    /// unreadable or bare of its kind) cites as `""`.
    pub fn a_cited_marker_is_no_marker(
        h: &mut dyn BlueprintWrites,
        no: BlueprintNo,
        marker: &Marker,
        typed: &str,
    ) -> Law {
        const LAW: &str = "markers::a_cited_marker_is_no_marker";
        hold(marker.writable(), LAW, || {
            format!("the fixture's {marker:?} is not writable")
        })?;
        let kind = marker.kind();
        for not in [
            Marker::Unknown,
            Marker::Unreadable { kind: kind.clone() },
            Marker::Bare { kind, read: None },
        ] {
            let text = h.cite(&Cite::Marker(not.clone()));
            hold(text.is_empty(), LAW, || {
                format!("{not:?} cites as {text:?}")
            })?;
        }
        let text = h.cite(&Cite::Marker(marker.clone()));
        hold(!typed.trim().is_empty(), LAW, || {
            format!("the fixture types {marker:?} as nothing")
        })?;
        hold(text.contains(typed), LAW, || {
            format!("{marker:?} cites as {text:?}, without {typed:?}")
        })?;
        let posted = got(LAW, "the comment", h.comment(no, &text, &[]))?;
        let mut answers = h.comments_by_id(std::slice::from_ref(&posted.id));
        let c = match answers.pop() {
            Some((_, answer)) => got(LAW, "the comment read back", answer)?,
            None => return super::broken(LAW, "the comment was not answered"),
        };
        hold(c.markers.is_empty(), LAW, || {
            format!("{text:?} read as {:?}", c.markers)
        })?;
        hold(c.body.contains(typed), LAW, || {
            format!("{text:?} read back as {:?}", c.body)
        })
    }

    /// A wrapped marker with a field that does not parse is unreadable of
    /// its kind.
    pub fn a_bad_field_is_unreadable(at: Text<'_>, kind: &MarkerKind) -> Law {
        unreadable(at, "markers::a_bad_field_is_unreadable", kind)
    }

    /// A number with leading zeros makes its marker unreadable.
    pub fn leading_zeros_are_unreadable(at: Text<'_>, kind: &MarkerKind) -> Law {
        unreadable(at, "markers::leading_zeros_are_unreadable", kind)
    }

    /// A blocked list over its limit is unreadable.
    pub fn a_list_over_its_limit_is_unreadable(at: Text<'_>) -> Law {
        unreadable(
            at,
            "markers::a_list_over_its_limit_is_unreadable",
            &MarkerKind::Blocked,
        )
    }

    /// A bare marker is `Bare` of its kind, with its payload when that
    /// reads (`read`), and is no marker that reads.
    pub fn a_bare_marker_is_bare(
        mut at: Text<'_>,
        kind: &MarkerKind,
        payload: Option<&Marker>,
    ) -> Law {
        const LAW: &str = "markers::a_bare_marker_is_bare";
        let markers = read(&mut at, LAW)?;
        let want = Marker::Bare {
            kind: kind.clone(),
            read: payload.map(|m| Box::new(m.clone())),
        };
        hold(markers.contains(&want), LAW, || {
            format!("no {want:?} in {markers:?}")
        })?;
        hold(!readable_of(&markers, kind), LAW, || {
            format!("a {kind:?} read in {markers:?}")
        })
    }

    /// A kind's words with no field after them are prose. The fixture's
    /// text holds such words, and no marker.
    pub fn words_without_a_field_are_prose(mut at: Text<'_>) -> Law {
        const LAW: &str = "markers::words_without_a_field_are_prose";
        let markers = read(&mut at, LAW)?;
        hold(markers.is_empty(), LAW, || format!("read {markers:?}"))
    }

    /// The markers of a text keep the order they stand in, unreadable ones
    /// included, so an unreadable marker before or after a good one of its
    /// kind is there to hold the text. `order` is the fixture's, and holds
    /// an unreadable marker both before and after a good one of its kind.
    pub fn markers_keep_their_order(mut at: Text<'_>, order: &[Marker]) -> Law {
        const LAW: &str = "markers::markers_keep_their_order";
        let around = order.iter().enumerate().any(|(i, m)| {
            let bad = Marker::Unreadable { kind: m.kind() };
            is_readable(m) && order[..i].contains(&bad) && order[i + 1..].contains(&bad)
        });
        hold(around, LAW, || {
            format!("{order:?} holds no good marker with an unreadable one on each side")
        })?;
        let markers = read(&mut at, LAW)?;
        hold(markers == order, LAW, || {
            format!("read {markers:?}, not {order:?}")
        })
    }

    /// A marker of another blueprint than the item it is read from does
    /// not read.
    pub fn another_items_marker_does_not_read(mut at: Text<'_>, kind: &MarkerKind) -> Law {
        const LAW: &str = "markers::another_items_marker_does_not_read";
        let markers = read(&mut at, LAW)?;
        hold(!readable_of(&markers, kind), LAW, || {
            format!("a {kind:?} read in {markers:?}")
        })
    }

    /// A block's open line with no close line is unreadable of its kind.
    pub fn a_block_without_its_close_is_unreadable(at: Text<'_>, kind: &MarkerKind) -> Law {
        unreadable(at, "markers::a_block_without_its_close_is_unreadable", kind)
    }

    /// An unreadable marker is kept, where it stands, across an edit
    /// through `MarkerEdit::default()`, and so is a marker that reads. The
    /// fixture's body holds one of each.
    pub fn an_unreadable_marker_is_kept(h: &mut dyn BlueprintWrites, no: BlueprintNo) -> Law {
        const LAW: &str = "markers::an_unreadable_marker_is_kept";
        let before = got(
            LAW,
            "the blueprint",
            h.blueprint(no, Depth::Cut { notes: 0 }),
        )?;
        let bad: Vec<&Marker> = before.markers.iter().filter(|m| !is_readable(m)).collect();
        let good: Vec<&Marker> = before.markers.iter().filter(|m| is_readable(m)).collect();
        hold(
            bad.iter().any(|m| matches!(m, Marker::Unreadable { .. })),
            LAW,
            || "the fixture's body holds no unreadable marker".into(),
        )?;
        hold(!good.is_empty(), LAW, || {
            "the fixture's body holds no marker that reads".into()
        })?;
        let body = format!("{}\n\nEdited.", before.body);
        got(
            LAW,
            "the edit",
            h.edit(
                no,
                None,
                Some(&body),
                &MarkerEdit::default(),
                &before.revision,
            ),
        )?;
        let after = read(&mut Text::Body(h, no), LAW)?;
        for m in bad.iter().chain(good.iter()) {
            hold(after.contains(m), LAW, || {
                format!("{m:?} was lost in the edit: read {after:?}")
            })?;
        }
        hold(after == before.markers, LAW, || {
            format!("read {after:?} after the edit, not {:?}", before.markers)
        })
    }
}

/// Laws of what a scope may write on the code host. A write its scope
/// does not allow is `Forbidden` and changes nothing.
pub mod scopes {
    use super::{got, hold, Law};
    use crate::{
        Access, Actor, Blobs, Caller, ChangeNo, ChangeState, CloseReason, CodeHostWrites, CommitId,
        Depth, Filter, Mark, MergeHow, NewTicket, Outcome, Proposal, Scope, Site, TagName,
        TicketKey, TicketWrites, ALL_MAX,
    };

    /// What a scope's refused writes on a change are asked with: an open
    /// change `no` that carries `on` and not `off`.
    pub struct Refusals<'a> {
        /// An open change.
        pub no: ChangeNo,
        /// A mark the change carries.
        pub on: &'a Mark,
        /// A mark it does not carry.
        pub off: &'a Mark,
    }

    /// An agent's token makes no file write and no push: a proposal is
    /// `Forbidden` and leaves no branch, and a remote to push is
    /// `Forbidden`. `h` acts as `Ours(Agent)`; `p` proposes a fresh
    /// branch.
    pub fn an_agent_makes_no_file_write_and_no_push(
        h: &mut dyn CodeHostWrites,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Law {
        const LAW: &str = "scopes::an_agent_makes_no_file_write_and_no_push";
        let proposed = h.propose(p, files);
        let refused = matches!(
            &proposed,
            Err(a) if a.done.is_empty()
                && matches!(&a.stopped, Some((_, Outcome::Forbidden)))
        );
        hold(refused, LAW, || {
            format!("an agent's proposal answered {proposed:?}")
        })?;
        let branch = h.branch(&p.branch);
        hold(branch == Ok(None), LAW, || {
            format!("the refused proposal left the branch: {branch:?}")
        })?;
        let push = h.remote(Access::Push).map(|_| ());
        hold(push == Err(Outcome::Forbidden), LAW, || {
            format!("an agent's push remote answered {push:?}")
        })
    }

    /// An agent's token merges and tags nothing: each is `Forbidden` and
    /// leaves the change open and the tag absent. `h` acts as
    /// `Ours(Agent)`; the rest as for `a_cycle_merges_and_tags_nothing`.
    pub fn an_agent_merges_and_tags_nothing(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        head: &CommitId,
        tag: &TagName,
    ) -> Law {
        const LAW: &str = "scopes::an_agent_merges_and_tags_nothing";
        refused_merge(h, LAW, no, head)?;
        tags_nothing(h, LAW, head, tag)
    }

    /// A cycle's or a session's token merges and tags nothing: each is
    /// `Forbidden` and leaves the change open and the tag absent. A merge
    /// needs the product's grant (`Scope::CycleMerge`). `h` acts as
    /// `Ours(Cycle)` or `Ours(Session)`; `no` is an open change that can
    /// merge at `head`; `tag` is absent.
    pub fn a_cycle_merges_and_tags_nothing(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        head: &CommitId,
        tag: &TagName,
    ) -> Law {
        const LAW: &str = "scopes::a_cycle_merges_and_tags_nothing";
        refused_merge(h, LAW, no, head)?;
        tags_nothing(h, LAW, head, tag)
    }

    /// A cycle's or a session's token marks, unmarks and closes no change:
    /// each is `Forbidden` and leaves the change as it was. Those are the
    /// factory's own writes. `h` acts as `Ours(Cycle)`, `Ours(CycleMerge)`
    /// or `Ours(Session)`; `refused` as `Refusals` says.
    pub fn a_cycle_marks_and_closes_nothing(h: &mut dyn CodeHostWrites, refused: &Refusals) -> Law {
        const LAW: &str = "scopes::a_cycle_marks_and_closes_nothing";
        marks_and_closes_nothing(h, LAW, refused)
    }

    /// A cycle's token with the product's merge grant merges a change its own
    /// account opened and no other, and still tags nothing. `h` acts as `Ours(CycleMerge)`;
    /// `own` is an open change its account opened and `other` one another
    /// account opened, each able to merge at its head; `tag` as for
    /// `a_cycle_merges_and_tags_nothing`.
    pub fn a_cycle_with_the_merge_grant_merges_its_own_change(
        h: &mut dyn CodeHostWrites,
        own: (ChangeNo, &CommitId),
        other: (ChangeNo, &CommitId),
        tag: &TagName,
    ) -> Law {
        const LAW: &str = "scopes::a_cycle_with_the_merge_grant_merges_its_own_change";
        refused_merge(h, LAW, other.0, other.1)?;
        let merged = h.merge(own.0, own.1, MergeHow::Squash);
        hold(merged.is_ok(), LAW, || {
            format!("a merge of its own change answered {merged:?}")
        })?;
        let state = got(LAW, "its own change", h.change(own.0, ALL_MAX))?
            .digest
            .state;
        hold(matches!(state, ChangeState::Merged { .. }), LAW, || {
            format!("its own change is {state:?} after the merge")
        })?;
        tags_nothing(h, LAW, own.1, tag)
    }

    /// `merge-as` needs the merge grant as `merge` does: under an agent's,
    /// a cycle's or a session's token it is `Forbidden`, leaves the change
    /// open and keeps its branch. `h` acts as `Ours(Agent)`, `Ours(Cycle)`
    /// or `Ours(Session)`; `no` is an open change that can merge at `head`.
    pub fn merge_as_needs_the_merge_grant(
        h: &mut dyn CodeHostWrites,
        no: ChangeNo,
        head: &CommitId,
    ) -> Law {
        const LAW: &str = "scopes::merge_as_needs_the_merge_grant";
        refused_merge_as(h, LAW, no, head)
    }

    /// A cycle's token with the product's merge grant merges a change its own
    /// account opened with `merge-as`, its branch gone or named, and no other. `h` acts as
    /// `Ours(CycleMerge)`; `own` and `other` as for
    /// `a_cycle_with_the_merge_grant_merges_its_own_change`.
    pub fn a_cycle_with_the_merge_grant_merges_as_its_own_change(
        h: &mut dyn CodeHostWrites,
        own: (ChangeNo, &CommitId),
        other: (ChangeNo, &CommitId),
    ) -> Law {
        const LAW: &str = "scopes::a_cycle_with_the_merge_grant_merges_as_its_own_change";
        refused_merge_as(h, LAW, other.0, other.1)?;
        let c = got(LAW, "its own change", h.change(own.0, ALL_MAX))?.digest;
        let merged = h.merge_as(
            own.0,
            own.1,
            &c.base,
            MergeHow::Squash,
            Some("its own"),
            true,
        );
        let left = got(LAW, "a merge of its own change", merged)?;
        let state = got(LAW, "its own change", h.change(own.0, ALL_MAX))?
            .digest
            .state;
        hold(matches!(state, ChangeState::Merged { .. }), LAW, || {
            format!("its own change is {state:?} after the merge")
        })?;
        super::code_host::gone_or_named(h, LAW, &c.head, left)
    }

    /// A cycle's, a session's or an agent's token makes a change a draft
    /// and ready again. `h` acts as `Ours(Cycle)`, `Ours(CycleMerge)`,
    /// `Ours(Session)` or `Ours(Agent)`; `no` is an open change, ready.
    pub fn a_cycle_sets_a_draft(h: &mut dyn CodeHostWrites, no: ChangeNo) -> Law {
        const LAW: &str = "scopes::a_cycle_sets_a_draft";
        for draft in [true, false] {
            got(LAW, "set_draft", h.set_draft(no, draft))?;
            let now = got(LAW, "the change", h.change(no, ALL_MAX))?.digest.draft;
            hold(now == draft, LAW, || {
                format!("asked a draft {draft}, it reads {now}")
            })?;
        }
        Ok(())
    }

    /// A `merge-as` of `no` that drops its head is `Forbidden`, leaves it
    /// open and keeps its branch.
    fn refused_merge_as(
        h: &mut dyn CodeHostWrites,
        law: &str,
        no: ChangeNo,
        head: &CommitId,
    ) -> Law {
        let c = got(law, "the change", h.change(no, ALL_MAX))?.digest;
        let merged = h.merge_as(no, head, &c.base, MergeHow::Squash, None, true);
        hold(merged == Err(Outcome::Forbidden), law, || {
            format!("a merge-as of {no:?} answered {merged:?}")
        })?;
        let state = h.change(no, ALL_MAX).map(|c| c.digest.state);
        hold(state == Ok(ChangeState::Open), law, || {
            format!("{no:?} is {state:?} after the refused merge")
        })?;
        let left = got(law, "the branch", h.branch(&c.head))?;
        hold(left.is_some(), law, || {
            "the refused merge deleted the branch".into()
        })
    }

    /// A merge of `no` is `Forbidden` and leaves it open.
    fn refused_merge(h: &mut dyn CodeHostWrites, law: &str, no: ChangeNo, head: &CommitId) -> Law {
        let merged = h.merge(no, head, MergeHow::Squash);
        hold(merged == Err(Outcome::Forbidden), law, || {
            format!("a merge of {no:?} answered {merged:?}")
        })?;
        let state = h.change(no, ALL_MAX).map(|c| c.digest.state);
        hold(state == Ok(ChangeState::Open), law, || {
            format!("{no:?} is {state:?} after the refused merge")
        })
    }

    /// A mark, an unmark and a close of a change are each `Forbidden`, and
    /// leave the change as it was.
    fn marks_and_closes_nothing(h: &mut dyn CodeHostWrites, law: &str, r: &Refusals) -> Law {
        let forbidden = Err(Outcome::Forbidden);
        let before = got(law, "the change", h.change(r.no, ALL_MAX))?.digest;
        let marked = h.mark_change(r.no, r.off);
        hold(marked == forbidden, law, || {
            format!("a mark of a change answered {marked:?}")
        })?;
        let unmarked = h.unmark_change(r.no, r.on);
        hold(unmarked == forbidden, law, || {
            format!("an unmark of a change answered {unmarked:?}")
        })?;
        let closed = h.close_change(r.no);
        hold(closed == forbidden, law, || {
            format!("a close of a change answered {closed:?}")
        })?;
        let after = got(law, "the change again", h.change(r.no, ALL_MAX))?.digest;
        hold(after == before, law, || {
            format!("the refused writes left {after:?}, not {before:?}")
        })
    }

    /// A tag is `Forbidden`, and leaves the tag absent.
    fn tags_nothing(h: &mut dyn CodeHostWrites, law: &str, head: &CommitId, tag: &TagName) -> Law {
        let forbidden = Err(Outcome::Forbidden);
        let tagged = h.tag(tag, head);
        hold(tagged == forbidden, law, || {
            format!("a tag answered {tagged:?}")
        })?;
        let there = h.resolve_tag(tag);
        hold(there == Err(Outcome::NotFound), law, || {
            format!("the refused tag reads {there:?}")
        })
    }

    /// A cycle's token marks, unmarks and closes no ticket, and files none
    /// that carries more than text: each is `Forbidden`, the ticket reads
    /// as it did and no ticket is filed. Marks on a ticket are the
    /// factory's own writes. `h` acts as `Ours(Cycle)` or
    /// `Ours(CycleMerge)`; `key` is an open ticket that carries `on` and
    /// not `off`; `marked` is a ticket to file that carries a mark.
    pub fn a_cycle_marks_and_closes_no_ticket(
        h: &mut dyn TicketWrites,
        key: &TicketKey,
        on: &Mark,
        off: &Mark,
        marked: &NewTicket,
    ) -> Law {
        const LAW: &str = "scopes::a_cycle_marks_and_closes_no_ticket";
        let forbidden = Err(Outcome::Forbidden);
        let depth = Depth::Cut { notes: 0 };
        let before = got(LAW, "the ticket", h.ticket(key, depth, None))?.digest;
        let count =
            |h: &mut dyn TicketWrites| h.list(&Filter::default(), ALL_MAX).map(|w| w.items().len());
        let tickets = got(LAW, "the tickets", count(h))?;
        let marked_on = h.mark(key, off);
        hold(marked_on == forbidden, LAW, || {
            format!("a mark answered {marked_on:?}")
        })?;
        let unmarked = h.unmark(key, on);
        hold(unmarked == forbidden, LAW, || {
            format!("an unmark answered {unmarked:?}")
        })?;
        let closed = h.close(key, &CloseReason::Done);
        hold(closed == forbidden, LAW, || {
            format!("a close answered {closed:?}")
        })?;
        let after = got(LAW, "the ticket again", h.ticket(key, depth, None))?.digest;
        hold(after == before, LAW, || {
            format!("the refused writes left {after:?}, not {before:?}")
        })?;
        let filed = h.file(marked).map(|_| ());
        hold(filed == forbidden, LAW, || {
            format!("filing a marked ticket answered {filed:?}")
        })?;
        let now = got(LAW, "the tickets again", count(h))?;
        hold(now == tickets, LAW, || {
            format!("the refused filing left {now} tickets, not {tickets}")
        })
    }

    /// The factory's account at read scope reads and writes nothing: a
    /// code host read handle answers `releases`, its remote fetches and a
    /// push is `Forbidden`, the tickets, blueprints and board read handles
    /// are made, and a write handle of every port is `Forbidden`.
    pub fn read_scope_fetches_and_writes_nothing(site: &dyn Site, caller: Caller) -> Law {
        const LAW: &str = "scopes::read_scope_fetches_and_writes_nothing";
        let by = Actor::Ours(Scope::Read);
        let mut h = got(LAW, "a code host read handle", site.code_host(&by, caller))?;
        got(LAW, "releases", h.releases(ALL_MAX))?;
        got(LAW, "a remote to fetch", h.remote(Access::Fetch))?;
        let push = h.remote(Access::Push).map(drop);
        hold(push == Err(Outcome::Forbidden), LAW, || {
            format!("a push remote at read scope answered {push:?}")
        })?;
        got(LAW, "a tickets read handle", site.tickets(&by, caller))?;
        got(
            LAW,
            "a blueprints read handle",
            site.blueprints(&by, caller),
        )?;
        got(LAW, "a board read handle", site.board(&by, caller))?;
        let writes = [
            ("tickets", site.ticket_writes(&by, caller).map(drop)),
            ("blueprints", site.blueprint_writes(&by, caller).map(drop)),
            ("code host", site.code_host_writes(&by, caller).map(drop)),
        ];
        for (port, answer) in writes {
            hold(answer == Err(Outcome::Forbidden), LAW, || {
                format!("a {port} write handle at read scope answered {answer:?}")
            })?;
        }
        Ok(())
    }
}

/// Laws of `Actor::Anonymous`.
pub mod anonymous {
    use super::{got, hold, Law};
    use crate::{Actor, Caller, CommitId, FileName, Outcome, Site, TagName, ALL_MAX};

    /// On a public project, `Anonymous` reads its releases: `releases`,
    /// `latest_release`, `tags`, `resolve_tag`, `download` and `archive`
    /// answer, the tag resolving to `at`. A write handle asked as
    /// `Anonymous` is `Forbidden`, for every port. The fixture's project is
    /// public, `tag` names a published release on `at` holding `file`, and
    /// both are within `limit` bytes.
    pub fn reads_public_releases_and_writes_nothing(
        site: &dyn Site,
        caller: Caller,
        tag: &TagName,
        file: &FileName,
        at: &CommitId,
        limit: u64,
    ) -> Law {
        const LAW: &str = "anonymous::reads_public_releases_and_writes_nothing";
        let by = Actor::Anonymous;
        let mut h = got(LAW, "a code host read handle", site.code_host(&by, caller))?;
        let releases = got(LAW, "releases", h.releases(ALL_MAX))?;
        hold(releases.items().iter().any(|r| r.tag == *tag), LAW, || {
            format!("releases holds no release of {}", tag.as_str())
        })?;
        got(LAW, "latest_release", h.latest_release())?;
        let tags = got(LAW, "tags", h.tags(ALL_MAX))?;
        hold(tags.items().iter().any(|t| t.name == *tag), LAW, || {
            format!("tags holds no {}", tag.as_str())
        })?;
        let resolved = got(LAW, "resolve_tag", h.resolve_tag(tag))?;
        hold(resolved == *at, LAW, || {
            format!("{} resolved to {resolved:?}", tag.as_str())
        })?;
        let mut bytes = Vec::new();
        got(LAW, "download", h.download(tag, file, limit, &mut bytes))?;
        let mut tarball = Vec::new();
        got(LAW, "archive", h.archive(at, limit, &mut tarball))?;
        let writes = [
            ("tickets", site.ticket_writes(&by, caller).map(drop)),
            ("blueprints", site.blueprint_writes(&by, caller).map(drop)),
            ("code host", site.code_host_writes(&by, caller).map(drop)),
        ];
        for (port, answer) in writes {
            hold(answer == Err(Outcome::Forbidden), LAW, || {
                format!("an anonymous {port} write handle answered {answer:?}")
            })?;
        }
        Ok(())
    }
}

/// Laws of the sinks: the methods that hand a file to the caller's writer
/// one `limit` at a time. A sink asks for at most what it can hold, so a
/// file past that limit is never the whole file, and the bytes it did take
/// are the file's own beginning.
pub mod sinks {
    use super::{broken, got, hold, Law};
    use crate::{Actor, Caller, FileName, Outcome, Site, TagName};

    /// `download` of a file longer than `limit` is refused, and what its
    /// writer holds is no whole file: not the answer, and not the file's
    /// bytes. At `limit` and above the file's length it is the file, whole.
    /// `file` names a file on the release `tag`, longer than `limit`.
    pub fn a_sink_asked_past_its_limit_gives_no_whole_file(
        site: &dyn Site,
        caller: Caller,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        whole: &[u8],
    ) -> Law {
        const LAW: &str = "sinks::a_sink_asked_past_its_limit_gives_no_whole_file";
        hold((whole.len() as u64) > limit, LAW, || {
            format!(
                "the fixture's file is {} bytes, not past {limit}",
                whole.len()
            )
        })?;
        let mut h = got(
            LAW,
            "a code host read handle",
            site.code_host(&Actor::Ours(crate::Scope::Full), caller),
        )?;
        let mut cut = Vec::new();
        match h.download(tag, file, limit, &mut cut) {
            Err(Outcome::Unread(crate::Unread::TooLarge)) => {}
            other => {
                return broken(
                    LAW,
                    format!("download past its limit answered {other:?}, not too large"),
                )
            }
        }
        hold((cut.len() as u64) <= limit, LAW, || {
            format!("the cut wrote {} bytes, past the limit {limit}", cut.len())
        })?;
        hold(cut.as_slice() != whole, LAW, || {
            "the cut holds the whole file".to_string()
        })?;
        hold(whole.starts_with(&cut), LAW, || {
            "the bytes it holds are no beginning of the file".to_string()
        })?;
        let mut full = Vec::new();
        got(
            LAW,
            "download at the file's length",
            h.download(tag, file, whole.len() as u64, &mut full),
        )?;
        hold(full.as_slice() == whole, LAW, || {
            "the file at its own length is no whole file".to_string()
        })?;
        Ok(())
    }
}

/// Laws of the pin: setup records the project's id, and a write handle of a
/// site pinned to it asks the project's id before its first write and
/// writes only where the two are one. A project renamed keeps its id; one
/// deleted and made again under its name, or another reached by the same
/// name, has another, and nothing is written to it.
pub mod pin {
    use super::{got, hold, Law};
    use crate::{
        Access, Actor, BlueprintNo, Caller, ChangeNo, CodeHost, Depth, Mark, Outcome, Pool,
        ProjectId, Scope, Site, TicketKey, Unread, ALL_MAX,
    };

    /// What the write laws of the pin write to: an open ticket, a mark it
    /// does not carry, an open blueprint and an open change that carries
    /// no `mark`.
    pub struct Aimed<'a> {
        /// The ticket a mark is put on.
        pub ticket: &'a TicketKey,
        /// The mark, carried by neither the ticket nor the change.
        pub mark: &'a Mark,
        /// The blueprint that is closed.
        pub blueprint: BlueprintNo,
        /// The change the mark is put on.
        pub change: ChangeNo,
    }

    /// The writes the site counted against its budget of writes.
    fn writes_sent(site: &dyn Site) -> u32 {
        site.meter()
            .iter()
            .filter(|r| r.pool == Pool::Writes)
            .map(|r| r.calls)
            .sum()
    }

    /// The code host gives the project's own id, the one setup records.
    pub fn facts_give_the_projects_id(h: &mut dyn CodeHost, id: &ProjectId) -> Law {
        const LAW: &str = "pin::facts_give_the_projects_id";
        let facts = got(LAW, "facts", h.facts())?;
        hold(facts.id.as_ref() == Some(id), LAW, || {
            format!("facts give the id {:?}, not {id:?}", facts.id)
        })
    }

    /// A site pinned to its project's own id writes: a mark is put on the
    /// ticket, and its code host handle and its code host write handle
    /// each give a push remote. `site` is pinned to the id its code host
    /// gives.
    pub fn its_own_project_is_written(site: &dyn Site, caller: Caller, aimed: &Aimed) -> Law {
        const LAW: &str = "pin::its_own_project_is_written";
        let by = Actor::Ours(Scope::Full);
        let mut h = got(
            LAW,
            "a tickets write handle",
            site.ticket_writes(&by, caller),
        )?;
        got(LAW, "a mark", h.mark(aimed.ticket, aimed.mark))?;
        let depth = Depth::Cut { notes: 0 };
        let after = got(LAW, "the ticket", h.ticket(aimed.ticket, depth, None))?.digest;
        hold(after.marks.contains(aimed.mark), LAW, || {
            format!("the ticket carries {:?} after the mark", after.marks)
        })?;
        let mut c = got(LAW, "a code host handle", site.code_host(&by, caller))?;
        got(LAW, "a push remote", c.remote(Access::Push))?;
        let mut w = got(
            LAW,
            "a code host write handle",
            site.code_host_writes(&by, caller),
        )?;
        got(
            LAW,
            "a push remote of the write handle",
            w.remote(Access::Push),
        )?;
        Ok(())
    }

    /// A push remote is a write: git sends a branch with it. A site pinned
    /// to an id that is not its project's gives none, through its code
    /// host handle or its code host write handle: each is
    /// `Unread(Inconsistent)`. A fetch remote is a read, and is given.
    /// `site` is pinned to an id its code host does not give. What
    /// crossed is each site's own to count: its runs check that only the
    /// question of the id did.
    pub fn another_projects_id_gives_no_push_remote(site: &dyn Site, caller: Caller) -> Law {
        const LAW: &str = "pin::another_projects_id_gives_no_push_remote";
        let by = Actor::Ours(Scope::Full);
        let refused = Some(Outcome::Unread(Unread::Inconsistent));
        let mut c = got(LAW, "a code host handle", site.code_host(&by, caller))?;
        let push = c.remote(Access::Push).err();
        hold(push == refused, LAW, || {
            format!("a push remote answered {push:?}, not the refusal")
        })?;
        let mut w = got(
            LAW,
            "a code host write handle",
            site.code_host_writes(&by, caller),
        )?;
        let push = w.remote(Access::Push).err();
        hold(push == refused, LAW, || {
            format!("a push remote of the write handle answered {push:?}, not the refusal")
        })?;
        got(LAW, "a fetch remote", c.remote(Access::Fetch))?;
        Ok(())
    }

    /// A site pinned to an id that is not its project's writes nothing: a
    /// mark on a ticket, a comment on a blueprint and a mark on a change
    /// are each `Unread(Inconsistent)`, no write is sent, and each item
    /// reads as it did. `site` is pinned to an id its code host does not
    /// give. The blueprint holds no comment before the ask.
    pub fn another_projects_id_writes_nothing(
        site: &dyn Site,
        caller: Caller,
        aimed: &Aimed,
    ) -> Law {
        const LAW: &str = "pin::another_projects_id_writes_nothing";
        let by = Actor::Ours(Scope::Full);
        let refused = Err(Outcome::Unread(Unread::Inconsistent));
        let sent = writes_sent(site);
        let depth = Depth::Cut { notes: 0 };

        let mut t = got(
            LAW,
            "a tickets write handle",
            site.ticket_writes(&by, caller),
        )?;
        let before = got(LAW, "the ticket", t.ticket(aimed.ticket, depth, None))?.digest;
        let marked = t.mark(aimed.ticket, aimed.mark);
        hold(marked == refused, LAW, || {
            format!("a mark of the ticket answered {marked:?}")
        })?;
        let after = got(LAW, "the ticket again", t.ticket(aimed.ticket, depth, None))?.digest;
        hold(after == before, LAW, || {
            format!("the refused mark left {after:?}, not {before:?}")
        })?;

        let mut b = got(
            LAW,
            "a blueprints write handle",
            site.blueprint_writes(&by, caller),
        )?;
        let commented = b.comment(aimed.blueprint, "past the pin", &[]).map(|_| ());
        hold(commented == refused, LAW, || {
            format!("a comment on the blueprint answered {commented:?}")
        })?;
        let comments = got(LAW, "the comments", b.comments(aimed.blueprint, ALL_MAX))?.into_items();
        hold(comments.is_empty(), LAW, || {
            format!("the refused comment left {:?}", comments.len())
        })?;

        let mut c = got(
            LAW,
            "a code host write handle",
            site.code_host_writes(&by, caller),
        )?;
        let on_change = c.mark_change(aimed.change, aimed.mark);
        hold(on_change == refused, LAW, || {
            format!("a mark of the change answered {on_change:?}")
        })?;
        let marks = got(LAW, "the change", c.change(aimed.change, ALL_MAX))?
            .digest
            .marks;
        hold(!marks.contains(aimed.mark), LAW, || {
            format!("the refused mark left the change carrying {marks:?}")
        })?;

        let now = writes_sent(site);
        hold(now == sent, LAW, || {
            format!("{} writes were sent past the pin", now.saturating_sub(sent))
        })
    }
}

/// Laws of identity and its tokens.
pub mod identity {
    use super::{got, hold, Law};
    use crate::{AccountId, Identity, Login, Standing};

    /// Every spelling the site has for one account, an app's among them,
    /// names the same account: one login and one id. The fixture's
    /// `spellings` all name one account.
    pub fn an_accounts_spellings_fold_to_one_login(
        h: &mut dyn Identity,
        spellings: &[Login],
    ) -> Law {
        const LAW: &str = "identity::an_accounts_spellings_fold_to_one_login";
        hold(spellings.len() > 1, LAW, || {
            "one spelling proves nothing".into()
        })?;
        let mut seen = Vec::new();
        for spelling in spellings {
            let a = got(LAW, "the account", h.account_by_login(spelling))?;
            seen.push((a.login, a.id));
        }
        hold(seen.windows(2).all(|w| w[0] == w[1]), LAW, || {
            format!("the spellings name {seen:?}")
        })
    }

    /// A standing the site could not read is an outcome, never
    /// `Standing::None`: no caller reads a failure as an account with no
    /// rights and acts on it. `failing` is a handle whose calls fail, as
    /// a site down or a credential gone; `who` is an account of the
    /// fixture.
    pub fn a_failure_is_never_standing_none(failing: &mut dyn Identity, who: &AccountId) -> Law {
        const LAW: &str = "identity::a_failure_is_never_standing_none";
        let answer = failing.standing(who);
        hold(answer.is_err(), LAW, || {
            format!("a failing handle answered {answer:?}")
        })
    }

    /// Each account answers the standing the fixture gave it, and the
    /// answers sort as the ranks do, least first: `None < Read < Triage <
    /// Write < Maintain < Admin`. A site without triage or maintain folds
    /// them down, so the fixture gives the ranks the site has.
    pub fn standings_are_ranked(h: &mut dyn Identity, ranked: &[(AccountId, Standing)]) -> Law {
        const LAW: &str = "identity::standings_are_ranked";
        let mut answered = Vec::new();
        for (who, want) in ranked {
            let have = got(LAW, "the standing", h.standing(who))?;
            hold(have == *want, LAW, || {
                format!("{who:?} stands {have:?}, not {want:?}")
            })?;
            answered.push(have);
        }
        let mut sorted = answered.clone();
        sorted.sort();
        let mut by_hand = ranked.to_vec();
        by_hand.sort_by_key(|(_, s)| match s {
            Standing::None => 0,
            Standing::Read => 1,
            Standing::Triage => 2,
            Standing::Write => 3,
            Standing::Maintain => 4,
            Standing::Admin => 5,
        });
        let ranks: Vec<Standing> = by_hand.into_iter().map(|(_, s)| s).collect();
        hold(sorted == ranks, LAW, || {
            format!("the standings sort as {sorted:?}, the ranks as {ranks:?}")
        })
    }
}

/// Laws of the runs port.
pub mod runs;

/// Laws of when a ticket became a part of its parent.
pub mod parts;

/// Laws of a project's label names.
pub mod labels;

/// Laws of what a handle's reads do not tell, and of its links.
pub mod untold;

/// Laws of several tickets read whole at once.
pub mod items;

/// Laws of health: `health::next` takes every attempt the adapter made to
/// reach the site, one that could not connect included, and never an answer
/// it made without trying, so such an answer raises nothing.
pub mod health {
    use super::{broken, hold, Law, Told};
    use crate::{
        Actor, At, Caller, CodeHost, Depth, Health, HealthState, Holder, HostId, Ledger, Outcome,
        Passing, Pool, Sent, Site, TicketKey, Tickets, Whose, ALL_MAX,
    };

    /// What the handle's site was wired with: the ledger, the sink and the
    /// host its notices name, and a count of the requests it sent.
    #[derive(Clone, Copy)]
    pub struct Wiring<'a> {
        /// The ledger.
        pub ledger: &'a dyn Ledger,
        /// The sink, as the law reads it.
        pub sink: &'a dyn Told,
        /// The host.
        pub host: &'a HostId,
        /// How many requests the handle's site has sent so far.
        pub requests: &'a dyn Fn() -> u32,
    }

    /// During an outage, a call of a holder whose pool is held spent
    /// answers `Spent` with no request, and raises no `Recovered`: the host
    /// stays failing. The law puts the outage and the spent pool in the
    /// ledger the handle's site was wired with; `pool` is the one a ticket
    /// read draws on, `holder` the handle's.
    pub fn held_calls_raise_no_recovered(
        h: &mut dyn Tickets,
        key: &TicketKey,
        wired: Wiring<'_>,
        holder: &Holder,
        pool: Pool,
        now: At,
    ) -> Law {
        const LAW: &str = "health::held_calls_raise_no_recovered";
        let until = At::new(now.secs() + 3600);
        let spent = HealthState::Spent { pool, until };
        let failing = outage(wired, LAW, now)?;
        set(wired, LAW, &Whose::Pool(holder.clone(), pool), &spent)?;
        let told = (wired.sink.told().len(), (wired.requests)());
        let answer = h.ticket(key, Depth::Cut { notes: 0 }, None).map(|_| ());
        hold(answer == Err(Outcome::Spent { pool, until }), LAW, || {
            format!("a held call answered {answer:?}")
        })?;
        still_failing(wired, LAW, told, &failing, "a held call")
    }

    /// The same law for a code-host read: during an outage, a read of a
    /// holder whose pool is held spent answers `Spent` with no request,
    /// and raises no `Recovered`: the host stays failing. It runs on any
    /// handle that reads the code host through the site, the fake's and
    /// an adapter's alike. `pool` is the one the read draws on, `holder`
    /// the handle's.
    pub fn a_held_read_raises_no_recovered(
        h: &mut dyn CodeHost,
        wired: Wiring<'_>,
        holder: &Holder,
        pool: Pool,
        now: At,
    ) -> Law {
        const LAW: &str = "health::a_held_read_raises_no_recovered";
        let until = At::new(now.secs() + 3600);
        let spent = HealthState::Spent { pool, until };
        let failing = outage(wired, LAW, now)?;
        set(wired, LAW, &Whose::Pool(holder.clone(), pool), &spent)?;
        let told = (wired.sink.told().len(), (wired.requests)());
        let answer = h.releases(ALL_MAX).map(|_| ());
        hold(answer == Err(Outcome::Spent { pool, until }), LAW, || {
            format!("a held read answered {answer:?}")
        })?;
        still_failing(wired, LAW, told, &failing, "a held read")
    }

    /// Put `state` under `whose` in the wired ledger.
    fn set(wired: Wiring<'_>, law: &str, whose: &Whose, state: &HealthState) -> Law {
        let Wiring { ledger, host, .. } = wired;
        let was = ledger.health(host, whose).map_err(|_| super::Broken {
            law: law.into(),
            what: "the ledger is down".into(),
        })?;
        let won = ledger.swap_health(host, whose, &was, state);
        hold(won == Ok(true), law, || {
            format!("the ledger kept no {state:?}")
        })
    }

    /// Put an outage of the host in the wired ledger, and answer it.
    fn outage(wired: Wiring<'_>, law: &str, now: At) -> Result<HealthState, super::Broken> {
        let failing = HealthState::Failing {
            since: now,
            why: Passing::Timeout,
        };
        set(wired, law, &Whose::Host, &failing)?;
        Ok(failing)
    }

    /// No request went out since `sent` were counted.
    fn no_request(law: &str, sent: u32, now: u32, what: &str) -> Law {
        hold(now == sent, law, || {
            format!("{what} sent {} requests", now.saturating_sub(sent))
        })
    }

    /// No request went out since `sent`, no notice since the `told`th is
    /// `Recovered`, and the host is still `failing`.
    fn still_failing(
        wired: Wiring<'_>,
        law: &str,
        (told, sent): (usize, u32),
        failing: &HealthState,
        what: &str,
    ) -> Law {
        let Wiring {
            ledger,
            sink,
            host,
            requests,
        } = wired;
        no_request(law, sent, requests(), what)?;
        let new: Vec<_> = sink.told().into_iter().skip(told).collect();
        hold(
            !new.iter().any(|n| n.what == Health::Recovered),
            law,
            || format!("{what} raised {new:?}"),
        )?;
        let host_now = ledger.health(host, &Whose::Host);
        hold(host_now.as_ref() == Ok(failing), law, || {
            format!("the host is {host_now:?} after {what}")
        })
    }

    /// A call past its deadline answers `Unavailable { why: Timeout, sent:
    /// No }` with no request, and raises no `Unavailable`: the host stays
    /// healthy. The law makes a handle of `by` from `site.until(until)`,
    /// `until` at or before the site's now, and asks it for `key`; a handle
    /// made before the view, from `site` itself, still sends. The host is
    /// healthy in the ledger.
    pub fn past_the_deadline_raises_no_unavailable(
        site: &dyn Site,
        by: &Actor,
        key: &TicketKey,
        until: At,
        wired: Wiring<'_>,
    ) -> Law {
        const LAW: &str = "health::past_the_deadline_raises_no_unavailable";
        let caller = Caller::new("laws.health");
        let mut before_view = match site.tickets(by, caller) {
            Ok(h) => h,
            Err(o) => return broken(LAW, format!("a handle of the site: {}", o.line())),
        };
        let view = site.until(until);
        let mut h = match view.tickets(by, caller) {
            Ok(h) => h,
            Err(o) => return broken(LAW, format!("a handle of the view: {}", o.line())),
        };
        let Wiring {
            ledger,
            sink,
            host,
            requests,
        } = wired;
        let before = ledger.health(host, &Whose::Host);
        hold(before == Ok(HealthState::Healthy), LAW, || {
            format!("the fixture's host is {before:?}")
        })?;
        let told = sink.told().len();
        let sent = requests();
        let answer = h.ticket(key, Depth::Cut { notes: 0 }, None).map(|_| ());
        no_request(LAW, sent, requests(), "a call past the deadline")?;
        let earlier = before_view
            .ticket(key, Depth::Cut { notes: 0 }, None)
            .map(|_| ());
        hold(earlier.is_ok(), LAW, || {
            format!("a handle made before the view answered {earlier:?}")
        })?;
        hold(requests() > sent, LAW, || {
            "a handle made before the view sent nothing".into()
        })?;
        let timeout = Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        };
        hold(answer == Err(timeout), LAW, || {
            format!("a call past the deadline answered {answer:?}")
        })?;
        let new: Vec<_> = sink.told().into_iter().skip(told).collect();
        hold(
            !new.iter().any(|n| matches!(n.what, Health::Unavailable(_))),
            LAW,
            || format!("a call past the deadline raised {new:?}"),
        )?;
        let after = ledger.health(host, &Whose::Host);
        hold(after == Ok(HealthState::Healthy), LAW, || {
            format!("the host is {after:?} after a call past the deadline")
        })
    }
}

/// Laws of a `Ledger` itself, as its trait's docs give them. Each takes a
/// ledger and a host it keeps nothing for yet, and a time of the caller's.
pub mod ledger {
    use super::{hold, Broken, Law};
    use crate::{
        At, Budget, Failure, HealthState, Holder, HolderId, HostId, Ledger, Outcome, Passing, Pool,
        Sent, SiteId, Unread, Whose,
    };

    fn up<T>(law: &str, what: &str, answer: Result<T, crate::LedgerDown>) -> Result<T, Broken> {
        answer.map_err(|_| Broken {
            law: law.to_string(),
            what: format!("{what}: the ledger is down"),
        })
    }

    fn ours() -> Holder {
        Holder::Ours(HolderId::new("law-ours"))
    }

    fn other() -> Holder {
        Holder::Anonymous(HolderId::new("law-other"))
    }

    /// What is put for a holder's pool is what is read back, and each of
    /// host, holder and pool is a key of its own. Nothing put reads None.
    pub fn a_budget_is_read_back(l: &dyn Ledger, host: &HostId, now: At) -> Law {
        const LAW: &str = "ledger::a_budget_is_read_back";
        let first = up(LAW, "a read", l.budget(host, &ours(), Pool::Calls))?;
        hold(first.is_none(), LAW, || {
            format!("nothing put reads {first:?}")
        })?;
        let b = Budget {
            left: 10,
            resets: At::new(now.secs() + 60),
        };
        up(LAW, "a put", l.put_budget(host, &ours(), Pool::Calls, b))?;
        let later = Budget { left: 9, ..b };
        up(
            LAW,
            "a put",
            l.put_budget(host, &ours(), Pool::Calls, later),
        )?;
        let read = up(LAW, "a read", l.budget(host, &ours(), Pool::Calls))?;
        hold(read == Some(later), LAW, || {
            format!("{later:?} was put last and {read:?} read")
        })?;
        for (holder, pool) in [(ours(), Pool::Search), (other(), Pool::Calls)] {
            let read = up(LAW, "a read", l.budget(host, &holder, pool))?;
            hold(read.is_none(), LAW, || {
                format!("{holder:?}'s {pool:?}, never put, reads {read:?}")
            })?;
        }
        let elsewhere = HostId::new(format!("{}-elsewhere", host.as_str()));
        let read = up(LAW, "a read", l.budget(&elsewhere, &ours(), Pool::Calls))?;
        hold(read.is_none(), LAW, || {
            format!("another host reads {read:?}")
        })
    }

    /// A state never written is `Healthy`, for the host, a holder and a
    /// pool.
    pub fn an_unkept_state_is_healthy(l: &dyn Ledger, host: &HostId) -> Law {
        const LAW: &str = "ledger::an_unkept_state_is_healthy";
        for whose in [
            Whose::Host,
            Whose::Holder(ours()),
            Whose::Pool(ours(), Pool::Writes),
        ] {
            let s = up(LAW, "a read", l.health(host, &whose))?;
            hold(s == HealthState::Healthy, LAW, || {
                format!("{whose:?}, never written, is {s:?}")
            })?;
        }
        Ok(())
    }

    /// `swap_health` writes only when the state is still what the caller
    /// expects, answers whether it wrote, and a `Healthy` written reads
    /// `Healthy` again. Whose states are apart.
    pub fn a_swap_writes_only_on_a_match(l: &dyn Ledger, host: &HostId, now: At) -> Law {
        const LAW: &str = "ledger::a_swap_writes_only_on_a_match";
        let healthy = HealthState::Healthy;
        let failing = HealthState::Failing {
            since: now,
            why: Passing::Timeout,
        };
        let spent = HealthState::Spent {
            pool: Pool::Writes,
            until: At::new(now.secs() + 60),
        };
        let pool = Whose::Pool(ours(), Pool::Writes);
        let won = up(
            LAW,
            "a swap",
            l.swap_health(host, &Whose::Host, &failing, &healthy),
        )?;
        hold(!won, LAW, || "a swap from a state not kept wrote".into())?;
        let won = up(
            LAW,
            "a swap",
            l.swap_health(host, &Whose::Host, &healthy, &failing),
        )?;
        hold(won, LAW, || {
            "a swap from the kept state did not write".into()
        })?;
        let won = up(LAW, "a swap", l.swap_health(host, &pool, &healthy, &spent))?;
        hold(won, LAW, || "a swap of a pool did not write".into())?;
        let s = up(LAW, "a read", l.health(host, &Whose::Host))?;
        hold(s == failing, LAW, || {
            format!("the host is {s:?}, not {failing:?}")
        })?;
        let lost = up(
            LAW,
            "a swap",
            l.swap_health(host, &Whose::Host, &healthy, &spent),
        )?;
        hold(!lost, LAW, || "a swap from a stale state wrote".into())?;
        let s = up(LAW, "a read", l.health(host, &Whose::Host))?;
        hold(s == failing, LAW, || format!("a lost swap left {s:?}"))?;
        let won = up(
            LAW,
            "a swap",
            l.swap_health(host, &Whose::Host, &failing, &healthy),
        )?;
        hold(won, LAW, || "a swap back to Healthy did not write".into())?;
        let s = up(LAW, "a read", l.health(host, &Whose::Host))?;
        hold(s == healthy, LAW, || {
            format!("the host is {s:?} after its recovery")
        })?;
        let s = up(LAW, "a read", l.health(host, &pool))?;
        hold(s == spent, LAW, || {
            format!("the pool is {s:?}, not {spent:?}")
        })
    }

    /// `failed` keeps what it is given, an odd answer too: the adapter
    /// chooses which failures count. Each `failed` drops the host's failures
    /// older than its own failure's time less `keep`, and keeps one at that
    /// time exactly. `failures` answers those at or after `since`, oldest
    /// first, of that host alone.
    pub fn failures_are_kept_within_keep_oldest_first(
        l: &dyn Ledger,
        host: &HostId,
        now: At,
    ) -> Law {
        const LAW: &str = "ledger::failures_are_kept_within_keep_oldest_first";
        let failure = |secs: i64, outcome: Outcome| Failure {
            at: At::new(now.secs() + secs),
            site: SiteId::new("law-site"),
            outcome,
        };
        let down = || Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        };
        let odd = Outcome::Unread(Unread::Inconsistent);
        let elsewhere = HostId::new(format!("{}-elsewhere", host.as_str()));
        up(
            LAW,
            "a failure kept",
            l.failed(&elsewhere, failure(-500, down()), 60),
        )?;
        // An older failure given after a newer one is kept: it is within 60 s
        // of its own time, though not of the newest.
        up(
            LAW,
            "a failure kept",
            l.failed(host, failure(0, down()), 60),
        )?;
        up(
            LAW,
            "a failure kept",
            l.failed(host, failure(-100, down()), 60),
        )?;
        let both = up(LAW, "a read", l.failures(host, At::new(0)))?;
        hold(
            both == vec![failure(-100, down()), failure(0, down())],
            LAW,
            || format!("after 0 then -100 it kept {both:?}, not both"),
        )?;
        // -100 is exactly 60 s before -40: kept.
        up(
            LAW,
            "a failure kept",
            l.failed(host, failure(-40, odd.clone()), 60),
        )?;
        let at_edge = up(LAW, "a read", l.failures(host, At::new(0)))?;
        hold(at_edge.len() == 3, LAW, || {
            format!("a failure exactly `keep` older was dropped: {at_edge:?}")
        })?;
        // -40 is exactly 60 s before 20: kept; -100 goes.
        up(
            LAW,
            "a failure kept",
            l.failed(host, failure(20, down()), 60),
        )?;
        let all = up(LAW, "a read", l.failures(host, At::new(0)))?;
        let want = vec![failure(-40, odd), failure(0, down()), failure(20, down())];
        hold(all == want, LAW, || format!("kept {all:?}, not {want:?}"))?;
        let since = up(LAW, "a read", l.failures(host, At::new(now.secs() - 40)))?;
        hold(since == want, LAW, || {
            format!("since the oldest kept answered {since:?}")
        })?;
        let since = up(LAW, "a read", l.failures(host, At::new(now.secs() - 39)))?;
        hold(since == want[1..], LAW, || {
            format!("since a second after the oldest answered {since:?}")
        })?;
        let theirs = up(LAW, "a read", l.failures(&elsewhere, At::new(0)))?;
        hold(theirs == vec![failure(-500, down())], LAW, || {
            format!("another host's failures are {theirs:?}")
        })
    }

    /// Every law of this module, over one ledger, each on a host of its own
    /// named after `host`.
    pub fn all(l: &dyn Ledger, host: &HostId, now: At) -> Law {
        let on = |law: &str| HostId::new(format!("{}-{law}", host.as_str()));
        a_budget_is_read_back(l, &on("budget"), now)?;
        an_unkept_state_is_healthy(l, &on("unkept"))?;
        a_swap_writes_only_on_a_match(l, &on("swap"), now)?;
        failures_are_kept_within_keep_oldest_first(l, &on("failures"), now)
    }
}

/// Laws of the pure answers: what a text names, what a remote reads
/// back to, and what a page answers. They ask nothing of a supplier:
/// the same text and the same address read the same over the fake as
/// over a site.
pub mod named {
    use super::{got, hold, Law};
    use crate::{Access, CodeHost, Filter, Item, ProjectName, Site, SitePage, WebLink};

    /// The host of a link: what stands between `https://` and the first
    /// `/`, `?` or `#`.
    fn host(link: &WebLink) -> &str {
        let rest = link
            .as_str()
            .strip_prefix("https://")
            .unwrap_or(link.as_str());
        rest.split(['/', '?', '#']).next().unwrap_or("")
    }

    /// An item's own link names that item and nothing else: the whole
    /// address is the name, of `project`'s `item`, standing from the
    /// first byte to the last, and `named` answers the same name.
    pub fn an_items_own_link_names_it(
        site: &dyn Site,
        link: &WebLink,
        project: &ProjectName,
        item: &Item,
    ) -> Law {
        const LAW: &str = "named::an_items_own_link_names_it";
        let text = link.as_str();
        let names = site.names_in(text);
        let name = match names.as_slice() {
            [one] => one,
            many => return super::broken(LAW, format!("{text:?} names {many:?}, not one item")),
        };
        hold(name.at == 0, LAW, || {
            format!("{text:?} is named from {}", name.at)
        })?;
        hold(
            usize::try_from(name.len).is_ok_and(|l| l == text.len()),
            LAW,
            || format!("{text:?} is named {} bytes long", name.len),
        )?;
        hold(&name.project == project, LAW, || {
            format!("{text:?} names {name:?} of another project")
        })?;
        hold(name.here, LAW, || {
            format!("{text:?} names a project that is not this site's")
        })?;
        hold(&name.item == item, LAW, || {
            format!("{text:?} names {:?}, not {item:?}", name.item)
        })?;
        hold(&name.link == link, LAW, || {
            format!("{text:?} is opened at {:?}", name.link)
        })?;
        let whole = crate::named(site, link);
        hold(whole.as_ref() == Some(name), LAW, || {
            format!("the whole address reads {whole:?}, the text read {name:?}")
        })
    }

    /// The site's own word for an item, held in a sentence, names that
    /// item: `names_in` answers it once, at the place the cite stands,
    /// of `project`, and `here` as it is asked.
    pub fn a_cite_names_its_item(
        site: &dyn Site,
        cite: &str,
        project: &ProjectName,
        here: bool,
        item: &Item,
    ) -> Law {
        const LAW: &str = "named::a_cite_names_its_item";
        let text = format!("read {cite} here");
        let names = site.names_in(&text);
        let name = match names.as_slice() {
            [one] => one,
            many => return super::broken(LAW, format!("{text:?} names {many:?}, not one item")),
        };
        hold(name.at as usize == 5, LAW, || {
            format!("{cite:?} in {text:?} stands at {}, not 5", name.at)
        })?;
        hold(
            usize::try_from(name.len).is_ok_and(|l| l == cite.len()),
            LAW,
            || format!("{cite:?} in {text:?} is named {} bytes long", name.len),
        )?;
        hold(&name.project == project, LAW, || {
            format!("{cite:?} in {text:?} names {name:?} of another project")
        })?;
        hold(name.here == here, LAW, || {
            format!(
                "{cite:?} in {text:?} names it here {}, asked {here}",
                name.here
            )
        })?;
        hold(&name.item == item, LAW, || {
            format!("{cite:?} in {text:?} names {:?}, not {item:?}", name.item)
        })
    }

    /// A cite inside code names nothing: the site reads the text whole
    /// and leaves what stands between backticks alone.
    pub fn nothing_in_code_is_named(site: &dyn Site, cite: &str) -> Law {
        const LAW: &str = "named::nothing_in_code_is_named";
        let text = format!("a text with `{cite}` in code");
        let names = site.names_in(&text);
        hold(names.is_empty(), LAW, || {
            format!("{text:?} names {names:?}")
        })
    }

    /// A project's own remote, as the code host answers it, reads back
    /// to that project: `project_of` names the same project the site
    /// holds. `h` is a handle of `site`'s realm.
    pub fn the_remote_of_a_project_names_it(
        site: &dyn Site,
        h: &mut dyn CodeHost,
        project: &ProjectName,
    ) -> Law {
        const LAW: &str = "named::the_remote_of_a_project_names_it";
        let remote = got(LAW, "the remote", h.remote(Access::Fetch))?.url;
        let read = match site.project_of(&remote) {
            Some(p) => p,
            None => return super::broken(LAW, format!("{remote:?} reads back to no project")),
        };
        hold(&read == project, LAW, || {
            format!("{remote:?} reads back to {read:?}, not {project:?}")
        })
    }

    /// The project's page stands, its ticket list stands on the same
    /// host, and a page this copy does not know is none: the site
    /// answers None, never a guess.
    pub fn a_page_is_on_the_sites_host(site: &dyn Site) -> Law {
        const LAW: &str = "named::a_page_is_on_the_sites_host";
        let project = match site.page(&SitePage::Project) {
            Some(link) => link,
            None => return super::broken(LAW, "the site has no page of its own"),
        };
        let tickets = match site.page(&SitePage::Tickets(Filter::default())) {
            Some(link) => link,
            None => return super::broken(LAW, "the site has no page of its tickets"),
        };
        hold(host(&project) == host(&tickets), LAW, || {
            format!(
                "the project page is on {:?} and the ticket page on {:?}",
                host(&project),
                host(&tickets)
            )
        })?;
        hold(site.page(&SitePage::Unknown).is_none(), LAW, || {
            format!(
                "a page this copy does not know answers {:?}",
                site.page(&SitePage::Unknown)
            )
        })
    }
}
