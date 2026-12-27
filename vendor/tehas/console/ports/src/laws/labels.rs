//! Laws of `Tickets::label_names`: the names of a project's labels, for
//! display alone.

use super::{got, hold, Law};
use crate::{Bound, LabelName, LabelUnfit, Outcome, TicketKey, Tickets, Unread};

/// `label-names` holds every label the site holds: each name that keeps the
/// rule once, in the site's order, and the others counted by reason, each
/// reason once. The fixture's site holds `held`, in this order; for the
/// whole law it holds a name of each reason (`LabelUnfit`) beside good ones.
/// A project with no label is an answer with both lists empty.
pub fn every_label_is_named_or_counted(h: &mut dyn Tickets, held: &[String], bound: Bound) -> Law {
    const LAW: &str = "labels::every_label_is_named_or_counted";
    let have = got(LAW, "the label names", h.label_names(bound))?;
    let names: Vec<&str> = have.names.iter().map(LabelName::as_str).collect();
    let fit: Vec<&str> = (held.iter().map(String::as_str))
        .filter(|n| LabelName::unfit(n).is_none())
        .collect();
    hold(names == fit, LAW, || {
        format!("named {names:?}, the site holds {fit:?}")
    })?;
    for (i, row) in have.left_out.iter().enumerate() {
        let twice = have.left_out[..i].iter().any(|r| r.why == row.why);
        hold(!twice && row.count > 0, LAW, || {
            format!("the labels left out are {:?}", have.left_out)
        })?;
    }
    for why in [LabelUnfit::Empty, LabelUnfit::TooLong, LabelUnfit::Control] {
        let want = held.iter().filter(|n| LabelName::unfit(n) == Some(why));
        let want = want.count() as u64;
        let row = have.left_out.iter().find(|r| r.why == why);
        let count = row.map_or(0, |r| u64::from(r.count));
        hold(count == want, LAW, || {
            format!("{count} left out as {why:?}, the site holds {want}")
        })?;
    }
    let left: u64 = have.left_out.iter().map(|r| u64::from(r.count)).sum();
    hold(names.len() as u64 + left == held.len() as u64, LAW, || {
        format!(
            "{} named, {left} left out, {} held",
            names.len(),
            held.len()
        )
    })
}

/// More labels than the bound, those left out counted too, are
/// `Unread(Cut)`, never a short list; as many as the bound are given. The
/// fixture's site holds `held` labels, two or more.
pub fn past_the_bound_is_cut(h: &mut dyn Tickets, held: u32) -> Law {
    const LAW: &str = "labels::past_the_bound_is_cut";
    let (Some(all), Some(short)) = (Bound::new(held), Bound::new(held.saturating_sub(1))) else {
        return super::broken(LAW, "the fixture holds less than two labels");
    };
    got(LAW, "the whole list", h.label_names(all))?;
    let cut = h.label_names(short);
    hold(cut == Err(Outcome::Unread(Unread::Cut)), LAW, || {
        format!("a list past its bound answered {cut:?}")
    })
}

/// Every label a ticket carries is in the project's list, by the same
/// spelling, or is one the list leaves out. The fixture's `keys` carry
/// labels, one of a name no mark can have among them.
pub fn a_tickets_labels_are_in_the_list(
    h: &mut dyn Tickets,
    keys: &[TicketKey],
    bound: Bound,
) -> Law {
    const LAW: &str = "labels::a_tickets_labels_are_in_the_list";
    let have = got(LAW, "the label names", h.label_names(bound))?;
    let mut seen = 0;
    for (key, answer) in h.several(keys) {
        for label in got(LAW, "the digest", answer)?.labels {
            seen += 1;
            let known = match LabelName::unfit(&label) {
                None => have.names.iter().any(|n| n.as_str() == label),
                Some(why) => have.left_out.iter().any(|r| r.why == why),
            };
            hold(known, LAW, || {
                format!("{key:?} carries {label:?}, which the list does not tell")
            })?;
        }
    }
    hold(seen > 0, LAW, || {
        "the fixture's tickets carry no label".into()
    })
}
