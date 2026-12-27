//! Laws of `Tickets::parts_since`: since when a ticket is a part of the
//! parent it has now.

use super::{got, hold, Broken, Law};
use crate::{
    Account, AccountId, At, Got, Happened, HappenedKind, Outcome, PartSince, Refusal, TicketKey,
    Tickets, Unread, Window, ALL_MAX,
};

/// The answer of one key, asked alone.
fn alone(h: &mut dyn Tickets, law: &str, key: &TicketKey) -> Result<Got<PartSince>, Broken> {
    let mut all = h.parts_since(std::slice::from_ref(key));
    let one = all.len() == 1 && all[0].0 == *key;
    hold(one, law, || format!("{key:?} alone answered {all:?}"))?;
    Ok(all.remove(0).1)
}

/// `parts-since` gives one answer for each key, in the order asked, a key
/// asked twice twice, each what the key asked alone answers; one that
/// fails, fails alone. The fixture's `keys` hold at least one the site
/// answers, `missing` names nothing.
pub fn one_answer_for_each_key(
    h: &mut dyn Tickets,
    keys: &[TicketKey],
    missing: &TicketKey,
) -> Law {
    const LAW: &str = "parts::one_answer_for_each_key";
    let mut asked: Vec<TicketKey> = keys.to_vec();
    asked.push(missing.clone());
    asked.extend(keys.iter().rev().cloned());
    let answers = h.parts_since(&asked);
    let order: Vec<&TicketKey> = answers.iter().map(|(k, _)| k).collect();
    hold(order == asked.iter().collect::<Vec<_>>(), LAW, || {
        format!("asked {asked:?}, answered {order:?}")
    })?;
    for (key, answer) in &answers {
        let want = alone(h, LAW, key)?;
        hold(*answer == want, LAW, || {
            format!("{key:?} answered {answer:?} among others, {want:?} alone")
        })?;
        hold(
            key != missing || *answer == Err(Outcome::NotFound),
            LAW,
            || format!("a key that names nothing answered {answer:?}"),
        )?;
    }
    hold(answers.iter().any(|(_, a)| a.is_ok()), LAW, || {
        "the fixture has no ticket the site answers".into()
    })
}

/// `parts-since` answers what the fixture says of each ticket: the parent
/// of the ticket's own digest, the time of its newest link to it, or of its
/// later move into the project, and whose it was. Time and account None is
/// a ticket whose newest event is not the link to its parent, or that the
/// site shows no event of. No parent is an answer with nothing else in it.
/// The fixture has a ticket linked, taken off and linked again; one that
/// had another parent between; one whose newest event is a removal; one
/// moved after its link; one with no event; and one that is a part of none.
pub fn since_the_newest_link(
    h: &mut dyn Tickets,
    want: &[(TicketKey, Option<At>, Option<AccountId>)],
) -> Law {
    const LAW: &str = "parts::since_the_newest_link";
    let keys: Vec<TicketKey> = want.iter().map(|(k, _, _)| k.clone()).collect();
    let answers = h.parts_since(&keys);
    let digests = h.several(&keys);
    for (key, since, by) in want {
        let of = |what: &str| Broken {
            law: LAW.into(),
            what: format!("{what} left {key:?} out"),
        };
        let answer = answers.iter().find(|(k, _)| k == key);
        let have = got(
            LAW,
            "parts-since",
            answer.ok_or_else(|| of("parts-since"))?.1.clone(),
        )?;
        let digest = digests.iter().find(|(k, _)| k == key);
        let digest = got(
            LAW,
            "the digest",
            digest.ok_or_else(|| of("several"))?.1.clone(),
        )?;
        hold(have.parent == digest.parent, LAW, || {
            format!(
                "{key:?} is a part of {:?}, its digest says {:?}",
                have.parent, digest.parent
            )
        })?;
        let id = |a: &Option<Account>| a.as_ref().and_then(|a| a.id.clone());
        hold(have.since == *since && id(&have.by) == *by, LAW, || {
            format!(
                "{key:?} is one since {:?} by {:?}, not since {since:?} by {by:?}",
                have.since, have.by
            )
        })?;
        let empty = have.parent.is_none() || have.since.is_none();
        hold(!empty || have.by.is_none(), LAW, || {
            format!("{key:?} names {:?} with no link", have.by)
        })?;
    }
    Ok(())
}

/// A ticket of which the site cannot say that it gave the newest event is
/// `Unread(Cut)`, alone: never the time of an older link. The fixture's
/// `cut` is such a ticket, `other` one it can.
pub fn an_unseen_event_is_cut(h: &mut dyn Tickets, cut: &TicketKey, other: &TicketKey) -> Law {
    const LAW: &str = "parts::an_unseen_event_is_cut";
    let answers = h.parts_since(&[cut.clone(), other.clone()]);
    let sound = matches!(
        &answers[..],
        [(_, Err(Outcome::Unread(Unread::Cut))), (_, Ok(_))]
    );
    hold(sound, LAW, || format!("answered {answers:?}"))
}

/// A site that does not record when a link was made refuses each key,
/// `Refused(Unsupported)`, with no request: `sent` counts the requests
/// made so far.
pub fn a_site_without_a_record_refuses_each(
    h: &mut dyn Tickets,
    keys: &[TicketKey],
    sent: &mut dyn FnMut() -> u64,
) -> Law {
    const LAW: &str = "parts::a_site_without_a_record_refuses_each";
    let before = sent();
    let answers = h.parts_since(keys);
    let no = Err(Outcome::Refused(Refusal::Unsupported));
    let want: Vec<_> = keys.iter().map(|k| (k.clone(), no.clone())).collect();
    hold(answers == want, LAW, || format!("answered {answers:?}"))?;
    let after = sent();
    hold(after == before, LAW, || {
        format!("{} requests were made to refuse", after - before)
    })
}

/// A history asked for `unknown` holds the ticket's move into the project
/// with its time, and no event a case of `Happened` is not about, such as
/// a mention or a label no mark can be. The fixture's ticket `key` moved in
/// at `moved`, and nothing else of its history is unknown.
pub fn a_move_is_in_the_history(h: &mut dyn Tickets, key: &TicketKey, moved: At) -> Law {
    const LAW: &str = "parts::a_move_is_in_the_history";
    let only = [HappenedKind::Unknown];
    let read = got(
        LAW,
        "the history",
        h.history(key, Window::Whole(ALL_MAX), Some(&only)),
    )?;
    let sound =
        matches!(&read.items[..], [e] if e.what == Happened::Unknown && e.at == Some(moved));
    hold(sound, LAW, || {
        format!("the unknown events are {:?}", read.items)
    })
}
