//! The probe host's `tickets` resource: each method of the world's, asked
//! of the site's tickets handle.

use std::num::{NonZeroU32, NonZeroU64};

use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{
    AccountId, At, Bound, ChangeToken, CommentId, Cursor, Got, MarkerKey, TargetId, Tickets, Window,
};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::{arg, got, twice_took, twice_whole, Ctx, HeldTickets, Host, Lie};

type Handles = Box<dyn Tickets + Send>;
type H = Resource<HeldTickets>;

pub fn bound(n: u32) -> wasmtime::Result<Bound> {
    Bound::new(n).ok_or_else(|| wasmtime::format_err!("a bound of 0"))
}

pub fn first(n: u32) -> wasmtime::Result<NonZeroU32> {
    NonZeroU32::new(n).ok_or_else(|| wasmtime::format_err!("a first of 0"))
}

fn tickets<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    s.data_mut().handle::<Handles>(h.rep())
}

/// A whole list's answer as the world writes it.
pub fn whole<P, W>(
    answer: Got<tehas_ports::Whole<P>>,
    each: impl FnMut(&P) -> W,
) -> (Result<Vec<W>, w::Outcome>,) {
    got(answer, |l| to::whole(&l, each))
}

/// Links the `tickets` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "tickets",
        ResourceType::host::<HeldTickets>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]tickets.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened =
                s.data_mut()
                    .open::<HeldTickets, Handles>(by, caller, |site, by, caller| {
                        site.tickets(by, caller)
                    })?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]tickets.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = tickets(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]tickets.cite",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((text,));
            }
            Ok((tickets(&mut s, &h)?.cite(&what),))
        },
    )?;
    i.func_wrap(
        "[method]tickets.link",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((Some(text),));
            }
            let link = tickets(&mut s, &h)?.link(&what);
            Ok((link.map(|l| l.as_str().to_string()),))
        },
    )?;
    i.func_wrap(
        "[method]tickets.ticket",
        |mut s: Ctx<'_>,
         (h, key, depth, history): (H, w::TicketKey, w::Depth, Option<w::Window>)| {
            let key = arg(from::ticket_key(key))?;
            let depth = arg(from::depth(depth))?;
            let history = arg(history.map(from::window).transpose())?;
            let lie = s.data().lie().clone();
            let mut answer = tickets(&mut s, &h)?.ticket(&key, depth, history);
            if let (Lie::WholeHistory, Ok(t)) = (&lie, &mut answer) {
                let all = Window::Whole(tehas_ports::ALL_MAX);
                t.history = tickets(&mut s, &h)?
                    .history(&key, all, None)
                    .unwrap_or_default();
            }
            let answer = answer.map(|mut t| {
                t.history = twice_took(&lie, Ok(t.history)).unwrap_or_default();
                t
            });
            Ok(got(answer, |t| to::ticket(&t)))
        },
    )?;
    i.func_wrap(
        "[method]tickets.what-is",
        |mut s: Ctx<'_>, (h, number): (H, String)| {
            let number = arg(from::nonzero(&number))?;
            let answer = tickets(&mut s, &h)?.what_is(number);
            Ok(got(answer, |i| to::item(&i)))
        },
    )?;
    i.func_wrap(
        "[method]tickets.what-are",
        |mut s: Ctx<'_>, (h, numbers): (H, Vec<String>)| {
            let numbers: Vec<NonZeroU64> = arg(from::list(numbers, |n| from::nonzero(&n)))?;
            let answer = tickets(&mut s, &h)?.what_are(&numbers);
            let answer: Vec<(String, Result<w::Item, w::Outcome>)> = answer
                .into_iter()
                .map(|(n, i)| (n.get().to_string(), got(i, |i| to::item(&i)).0))
                .collect();
            Ok((answer,))
        },
    )?;
    i.func_wrap(
        "[method]tickets.list",
        |mut s: Ctx<'_>, (h, filter, b): (H, w::Filter, u32)| {
            let filter = arg(from::filter(filter))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.list(&filter, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::ticket_digest))
        },
    )?;
    i.func_wrap(
        "[method]tickets.recent",
        |mut s: Ctx<'_>, (h, filter, n): (H, w::Filter, u32)| {
            let filter = arg(from::filter(filter))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.recent(&filter, first(n)?);
            Ok(got(twice_took(&lie, answer), |t| {
                to::took_ticket_digest(&t)
            }))
        },
    )?;
    i.func_wrap(
        "[method]tickets.recently-closed",
        |mut s: Ctx<'_>, (h, n): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.recently_closed(first(n)?);
            Ok(got(twice_took(&lie, answer), |t| {
                to::took_closed_ticket(&t)
            }))
        },
    )?;
    i.func_wrap(
        "[method]tickets.count",
        |mut s: Ctx<'_>, (h, filter): (H, w::Filter)| {
            let filter = arg(from::filter(filter))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.count(&filter);
            if let Lie::Count(text) = lie {
                return Ok((Ok(text),));
            }
            Ok(got(answer, |n| n.to_string()))
        },
    )?;
    i.func_wrap(
        "[method]tickets.several",
        |mut s: Ctx<'_>, (h, keys): (H, Vec<w::TicketKey>)| {
            let keys = arg(from::list(keys, from::ticket_key))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.several(&keys);
            let mut answer: Vec<(w::TicketKey, Result<w::TicketDigest, w::Outcome>)> = answer
                .into_iter()
                .map(|(k, d)| (to::ticket_key(&k), got(d, |d| to::ticket_digest(&d)).0))
                .collect();
            if let (Lie::Ours, Some((_, Ok(d)))) = (&lie, answer.first_mut()) {
                super::ours(&mut d.author);
            }
            if matches!(lie, Lie::Several) {
                let _left_out = answer.remove(0);
                answer.push((
                    w::TicketKey::Number("999999".to_string()),
                    Err(w::Outcome::NotFound),
                ));
            }
            Ok((answer,))
        },
    )?;
    i.func_wrap(
        "[method]tickets.several-with-closers",
        |mut s: Ctx<'_>, (h, keys): (H, Vec<w::TicketKey>)| {
            let keys = arg(from::list(keys, from::ticket_key))?;
            let answer = tickets(&mut s, &h)?.several_with_closers(&keys);
            let answer: Vec<(w::TicketKey, Result<w::WithCloser, w::Outcome>)> = answer
                .into_iter()
                .map(|(k, d)| (to::ticket_key(&k), got(d, |d| to::with_closer(&d)).0))
                .collect();
            Ok((answer,))
        },
    )?;
    i.func_wrap(
        "[method]tickets.history",
        |mut s: Ctx<'_>,
         (h, key, window, only): (H, w::TicketKey, w::Window, Option<Vec<w::HappenedKind>>)| {
            let key = arg(from::ticket_key(key))?;
            let window = arg(from::window(window))?;
            let only = arg(only.map(|o| from::list(o, from::happened_kind)).transpose())?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.history(&key, window, only.as_deref());
            Ok(got(twice_took(&lie, answer), |t| to::took_ticket_event(&t)))
        },
    )?;
    i.func_wrap(
        "[method]tickets.notes",
        |mut s: Ctx<'_>, (h, key, window): (H, w::TicketKey, w::Window)| {
            let key = arg(from::ticket_key(key))?;
            let window = arg(from::window(window))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.notes(&key, window);
            Ok(got(twice_took(&lie, answer), |t| to::took_comment(&t)))
        },
    )?;
    i.func_wrap(
        "[method]tickets.note-edits",
        |mut s: Ctx<'_>, (h, id, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.note_edits(&CommentId::new(id), bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::edit))
        },
    )?;
    i.func_wrap(
        "[method]tickets.blockers",
        |mut s: Ctx<'_>, (h, key): (H, w::TicketKey)| {
            let key = arg(from::ticket_key(key))?;
            let answer = tickets(&mut s, &h)?.blockers(&key);
            Ok(whole(answer, to::blocker))
        },
    )?;
    i.func_wrap(
        "[method]tickets.parts",
        |mut s: Ctx<'_>, (h, key): (H, w::TicketKey)| {
            let key = arg(from::ticket_key(key))?;
            let answer = tickets(&mut s, &h)?.parts(&key);
            Ok(whole(answer, to::part))
        },
    )?;
    i.func_wrap(
        "[method]tickets.closed-since",
        |mut s: Ctx<'_>, (h, filter, since, b): (H, w::Filter, i64, u32)| {
            let filter = arg(from::filter(filter))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.closed_since(&filter, At::new(since), bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::closed_ticket))
        },
    )?;
    i.func_wrap(
        "[method]tickets.search",
        |mut s: Ctx<'_>, (h, words, within, open, n): (H, String, w::Within, Option<bool>, u32)| {
            let within = arg(from::within(within))?;
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.search(&words, within, open, first(n)?);
            Ok(got(twice_took(&lie, answer), |t| {
                to::took_ticket_digest(&t)
            }))
        },
    )?;
    i.func_wrap(
        "[method]tickets.filed-by",
        |mut s: Ctx<'_>, (h, by, since, b): (H, String, i64, u32)| {
            let lie = s.data().lie().clone();
            let answer =
                tickets(&mut s, &h)?.filed_by(&AccountId::new(by), At::new(since), bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::filed))
        },
    )?;
    i.func_wrap(
        "[method]tickets.find-marked",
        |mut s: Ctx<'_>,
         (h, mark, kind, key, open): (H, w::Mark, w::MarkerKind, String, Option<bool>)| {
            let mark = arg(from::mark(mark))?;
            let kind = arg(from::marker_kind(kind))?;
            let key = arg(MarkerKey::new(key).map_err(|_| from::MALFORMED))?;
            let answer = tickets(&mut s, &h)?.find_marked(&mark, &kind, &key, open);
            Ok(whole(answer, to::ticket_key))
        },
    )?;
    i.func_wrap("[method]tickets.kinds", |mut s: Ctx<'_>, (h,): (H,)| {
        let answer = tickets(&mut s, &h)?.kinds();
        Ok(whole(answer, to::kind))
    })?;
    i.func_wrap(
        "[method]tickets.marks",
        |mut s: Ctx<'_>, (h, b): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.marks(bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::mark_held))
        },
    )?;
    i.func_wrap(
        "[method]tickets.targets",
        |mut s: Ctx<'_>, (h, b): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.targets(bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::target))
        },
    )?;
    i.func_wrap(
        "[method]tickets.members",
        |mut s: Ctx<'_>, (h, target, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.members(&TargetId::new(target), bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::ticket_digest))
        },
    )?;
    i.func_wrap(
        "[method]tickets.changed",
        |mut s: Ctx<'_>, (h, since): (H, Option<String>)| {
            let since = since.map(ChangeToken::new);
            let answer = tickets(&mut s, &h)?.changed(since.as_ref());
            Ok(got(answer, |(c, t)| (c, t.as_str().to_string())))
        },
    )?;
    i.func_wrap(
        "[method]tickets.delta",
        |mut s: Ctx<'_>, (h, cursor, b): (H, Option<String>, u32)| {
            let cursor = cursor.map(Cursor::new);
            let lie = s.data().lie().clone();
            let answer = tickets(&mut s, &h)?.delta(cursor.as_ref(), bound(b)?);
            let answer = answer.map(|mut d| {
                if let Lie::Page([tickets, notes]) = lie {
                    d.tickets = vec![d.tickets[0].clone(); tickets];
                    d.notes = vec![d.notes[0].clone(); notes];
                }
                d
            });
            Ok(got(answer, |d| to::ticket_delta(&d)))
        },
    )?;
    i.func_wrap(
        "[method]tickets.new-ticket-link",
        |mut s: Ctx<'_>, (h, title, text): (H, String, String)| {
            let lie = s.data().lie().clone();
            let link = tickets(&mut s, &h)?.new_ticket_link(&title, &text);
            if let Lie::NewTicketLink(text) = lie {
                return Ok((text,));
            }
            Ok((link.as_str().to_string(),))
        },
    )?;
    Ok(())
}
