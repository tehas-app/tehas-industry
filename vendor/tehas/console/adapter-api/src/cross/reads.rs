//! The crossings of the reads the world's minor 3.1.0 added to the
//! tickets, the blueprints and the code host: since when a ticket is a
//! part, the names of the labels, and what a handle's reads do not tell.
//! What the ports check when a value is made, `from` checks again.

/// The reads' types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{account, ref_ticket_key};
    use tehas_ports as p;

    pub fn part_since(v: &p::PartSince) -> w::PartSince {
        w::PartSince {
            parent: v.parent.as_ref().map(ref_ticket_key),
            since: v.since.map(|at| at.secs()),
            by: v.by.as_ref().map(account),
        }
    }

    pub fn label_unfit(v: p::LabelUnfit) -> w::LabelUnfit {
        match v {
            p::LabelUnfit::Empty => w::LabelUnfit::Empty,
            p::LabelUnfit::TooLong => w::LabelUnfit::TooLong,
            p::LabelUnfit::Control => w::LabelUnfit::Control,
            _ => w::LabelUnfit::Unknown,
        }
    }

    pub fn label_names(v: &p::LabelNames) -> w::LabelNames {
        let left_out = v.left_out.iter().map(|l| w::LabelLeftOut {
            why: label_unfit(l.why),
            count: l.count,
        });
        w::LabelNames {
            names: v.names.iter().map(|n| n.as_str().to_string()).collect(),
            left_out: left_out.collect(),
        }
    }

    pub fn untold(v: p::Untold) -> w::Untold {
        match v {
            p::Untold::TextEdits => w::Untold::TextEdits,
            p::Untold::Closes => w::Untold::Closes,
            _ => w::Untold::Unknown,
        }
    }
}

/// The reads' types read back, each checked against what the ports say of
/// them.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{account, list, ref_ticket_key, MALFORMED};
    use tehas_ports as p;

    const INCONSISTENT: p::Outcome = p::Outcome::Unread(p::Unread::Inconsistent);

    /// A ticket of no parent is a part since no time, and a link of no time
    /// was made by nobody: an answer that says else does not hold together.
    pub fn part_since(v: w::PartSince) -> p::Got<p::PartSince> {
        let mut out = p::PartSince::new();
        out.parent = v.parent.map(ref_ticket_key).transpose()?;
        out.since = v.since.map(p::At::new);
        out.by = v.by.map(account).transpose()?;
        if out.since.is_some() && out.parent.is_none() || out.by.is_some() && out.since.is_none() {
            return Err(INCONSISTENT);
        }
        Ok(out)
    }

    pub fn label_unfit(v: w::LabelUnfit) -> p::LabelUnfit {
        match v {
            w::LabelUnfit::Empty => p::LabelUnfit::Empty,
            w::LabelUnfit::TooLong => p::LabelUnfit::TooLong,
            w::LabelUnfit::Control => p::LabelUnfit::Control,
            w::LabelUnfit::Unknown => p::LabelUnfit::Unknown,
        }
    }

    /// The names, each once, and each reason once with the labels it left
    /// out, one or more: a name or a reason twice does not hold together,
    /// and a reason of no label does not read.
    pub fn label_names(v: w::LabelNames) -> p::Got<p::LabelNames> {
        let mut out = p::LabelNames::new();
        out.names = list(v.names, |n| p::LabelName::new(n).map_err(|_| MALFORMED))?;
        for l in v.left_out {
            let why = label_unfit(l.why);
            if l.count == 0 {
                return Err(MALFORMED);
            }
            if out.left_out.iter().any(|o| o.why == why) {
                return Err(INCONSISTENT);
            }
            out.left_out.push(p::LabelLeftOut::new(why, l.count));
        }
        let mut once = std::collections::BTreeSet::new();
        match out.names.iter().all(|n| once.insert(n)) {
            true => Ok(out),
            false => Err(INCONSISTENT),
        }
    }

    /// The names the world has for what is untold: an answer holds each
    /// once at the most.
    const NAMES: usize = 3;

    /// What a handle's reads do not tell: at most as many rows as there are
    /// names, each once. The rows are counted before any is read.
    pub fn untold(v: Vec<w::Untold>) -> p::Got<Vec<p::Untold>> {
        if v.len() > NAMES {
            return Err(MALFORMED);
        }
        let mut out = Vec::with_capacity(v.len());
        for name in v {
            let name = match name {
                w::Untold::TextEdits => p::Untold::TextEdits,
                w::Untold::Closes => p::Untold::Closes,
                w::Untold::Unknown => p::Untold::Unknown,
            };
            if out.contains(&name) {
                return Err(MALFORMED);
            }
            out.push(name);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{from, to};
    use crate::bindings::tehas::adapter::outcome as w;
    use std::num::NonZeroU64;
    use tehas_ports as p;

    #[test]
    fn a_part_since_crosses_whole_and_one_that_contradicts_itself_does_not_read() {
        let one = p::TicketKey::Number(NonZeroU64::new(1).unwrap());
        let who = p::Account::new(
            p::Realm::CodeHost,
            p::Login::new("pat"),
            p::AccountKind::Person,
        );
        let mut whole = p::PartSince::new();
        assert_eq!(from::part_since(to::part_since(&whole)), Ok(whole.clone()));
        whole.parent = Some(p::Ref::Here(one));
        assert_eq!(from::part_since(to::part_since(&whole)), Ok(whole.clone()));
        whole.since = Some(p::At::new(70));
        whole.by = Some(who);
        let wire = to::part_since(&whole);
        assert_eq!(wire.since, Some(70));
        assert_eq!(from::part_since(wire.clone()), Ok(whole));
        let bad = Err(p::Outcome::Unread(p::Unread::Inconsistent));
        let (mut orphan, mut timeless) = (wire.clone(), wire);
        orphan.parent = None;
        assert_eq!(from::part_since(orphan), bad, "a link to no parent");
        timeless.since = None;
        assert_eq!(from::part_since(timeless), bad, "made by one at no time");
    }

    #[test]
    fn label_names_cross_whole_and_a_list_that_breaks_its_rule_does_not_read() {
        let long = "x".repeat(257);
        let names = p::LabelNames::read_list(["bug", "", "a b", long.as_str(), "a\nb", ""]);
        let wire = to::label_names(&names);
        assert_eq!(wire.names, ["bug", "a b"]);
        assert_eq!(from::label_names(wire), Ok(names));
        let list = |names: &[&str], left: &[(w::LabelUnfit, u32)]| {
            let left = left
                .iter()
                .map(|&(why, count)| w::LabelLeftOut { why, count });
            from::label_names(w::LabelNames {
                names: names.iter().map(|n| n.to_string()).collect(),
                left_out: left.collect(),
            })
            .map(drop)
        };
        let (malformed, twice) = (p::Unread::Malformed, p::Unread::Inconsistent);
        let empty = w::LabelUnfit::Empty;
        assert_eq!(list(&["a\nb"], &[]), Err(p::Outcome::Unread(malformed)));
        assert_eq!(list(&[], &[(empty, 0)]), Err(p::Outcome::Unread(malformed)));
        assert_eq!(list(&["a", "a"], &[]), Err(p::Outcome::Unread(twice)));
        let both = [(empty, 1), (empty, 2)];
        assert_eq!(list(&[], &both), Err(p::Outcome::Unread(twice)));
    }
}
