//! Laws of `Board::work_items`, several tickets whole in one read.

use super::{hold, Broken, Law};
use crate::{Board, BoardAsk, Got, Outcome, TicketKey, TicketState, WorkItem};

/// The answers of `work-items`, held to be one for each key, in order.
fn asked(
    b: &mut dyn Board,
    law: &str,
    keys: &[TicketKey],
    ask: &BoardAsk,
) -> Result<Vec<Got<WorkItem>>, Broken> {
    let answers = b.work_items(keys, ask);
    let order: Vec<TicketKey> = answers.iter().map(|(k, _)| k.clone()).collect();
    hold(order == keys, law, || {
        format!("asked {keys:?}, answered {order:?}")
    })?;
    Ok(answers.into_iter().map(|(_, a)| a).collect())
}

/// Each answer of `work-items` is what `work-item` answers for the key and
/// the same ask, but that `mentioned-by` stands empty; one for each key, in
/// the order asked, a key asked twice twice, and one that fails fails
/// alone. The ask's filter is not applied, so a closed ticket is answered.
/// The fixture's `keys` hold an open ticket, a closed one, one that a
/// change names, and one that names nothing.
pub fn each_is_its_work_item(b: &mut dyn Board, keys: &[TicketKey], ask: &BoardAsk) -> Law {
    const LAW: &str = "items::each_is_its_work_item";
    let mut twice = keys.to_vec();
    twice.extend(keys.iter().rev().cloned());
    let answers = asked(b, LAW, &twice, ask)?;
    let (mut open, mut closed, mut missing) = (false, false, false);
    for (key, have) in twice.iter().zip(answers) {
        let mut want = b.work_item(key, ask);
        if let Ok(item) = &mut want {
            item.ticket.mentioned_by.clear();
        }
        match &want {
            Ok(item) if item.ticket.digest.state == TicketState::Open => open = true,
            Ok(_) => closed = true,
            Err(o) => missing |= *o == Outcome::NotFound,
        }
        hold(have == want, LAW, || {
            format!("{key:?} answered {have:?}, asked alone {want:?}")
        })?;
    }
    hold(open && closed && missing, LAW, || {
        "the fixture has not an open, a closed and a missing ticket".into()
    })
}

/// A ticket past a bound of the ask is `Unread`, alone: the others are
/// answered. The fixture's `big` is past the ask's bound, `others` within.
pub fn one_past_a_bound_fails_alone(
    b: &mut dyn Board,
    ask: &BoardAsk,
    big: &TicketKey,
    others: &[TicketKey],
) -> Law {
    const LAW: &str = "items::one_past_a_bound_fails_alone";
    let mut keys = vec![big.clone()];
    keys.extend(others.iter().cloned());
    let answers = asked(b, LAW, &keys, ask)?;
    hold(matches!(answers[0], Err(Outcome::Unread(_))), LAW, || {
        format!("the one past its bound answered {:?}", answers[0])
    })?;
    let rest = &answers[1..];
    hold(!rest.is_empty() && rest.iter().all(Got::is_ok), LAW, || {
        format!("the others answered {rest:?}")
    })
}
