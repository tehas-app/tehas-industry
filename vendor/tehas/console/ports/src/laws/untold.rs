//! Laws of `untold`, what the reads of a handle do not tell, and of `link`
//! and `page`, which ask nothing of the site.

use super::{got, hold, Broken, Law};
use crate::{
    BlueprintNo, Blueprints, ChangeFilter, ChangeNo, ChangeStates, Cite, CodeHost, Depth, Filter,
    Ref, Site, SitePage, TicketKey, Tickets, Untold, WebLink, ALL_MAX,
};

/// Runs `ask`, and holds that it made no request: `sent` counts the
/// requests made so far.
fn unsent<T>(
    law: &str,
    what: &str,
    sent: &mut dyn FnMut() -> u64,
    ask: impl FnOnce() -> T,
) -> Result<T, Broken> {
    let before = sent();
    let answer = ask();
    let made = sent() - before;
    hold(made == 0, law, || format!("{what} made {made} requests"))?;
    Ok(answer)
}

/// `untold` makes no request and answers the same as long as the handle
/// lives: before any read, after one, and after one that failed. The
/// fixture holds blueprint `no` and change `change`; `sent` counts the
/// requests made so far.
pub fn untold_asks_nothing_and_stays(
    b: &mut dyn Blueprints,
    no: BlueprintNo,
    c: &mut dyn CodeHost,
    change: ChangeNo,
    sent: &mut dyn FnMut() -> u64,
) -> Law {
    const LAW: &str = "untold::untold_asks_nothing_and_stays";
    const CUT: Depth = Depth::Cut { notes: 0 };
    let first = unsent(LAW, "untold", sent, || (b.untold(), c.untold()))?;
    got(LAW, "the blueprint", b.blueprint(no, CUT))?;
    got(LAW, "the change", c.change(change, ALL_MAX))?;
    let read = unsent(LAW, "untold", sent, || (b.untold(), c.untold()))?;
    let _ = b.blueprint(BlueprintNo::from(std::num::NonZeroU64::MAX), CUT);
    let failed = unsent(LAW, "untold", sent, || (b.untold(), c.untold()))?;
    hold(first == read && read == failed, LAW, || {
        format!("untold is {first:?}, after a read {read:?}, after a failed one {failed:?}")
    })
}

/// The factory's own handles, `ours` and `given`, tell all: `untold` is
/// empty on both ports. The handles are of such an actor.
pub fn our_own_handles_tell_all(b: &dyn Blueprints, c: &dyn CodeHost) -> Law {
    const LAW: &str = "untold::our_own_handles_tell_all";
    let have = (b.untold(), c.untold());
    hold(have.0.is_empty() && have.1.is_empty(), LAW, || {
        format!("a handle of our own does not tell {have:?}")
    })
}

/// A field a handle does not name in `untold` is told, and one it names
/// stands empty in every read of the handle: the last edit of a
/// blueprint's text and of a change's, and the blueprints a change closes.
/// The site holds blueprint `no` and change `change` as edited by an
/// account, and `change` as one that closes a blueprint.
pub fn a_field_is_told_or_named(
    b: &mut dyn Blueprints,
    no: BlueprintNo,
    c: &mut dyn CodeHost,
    change: ChangeNo,
) -> Law {
    const LAW: &str = "untold::a_field_is_told_or_named";
    const CUT: Depth = Depth::Cut { notes: 0 };
    let named = b.untold();
    let one = got(LAW, "the blueprint", b.blueprint(no, CUT))?;
    let mut read = vec![("blueprint", one.edited.is_some(), one.editor.is_some())];
    for (_, answer) in b.several(&[no], CUT) {
        let one = got(LAW, "several", answer)?;
        read.push(("several", one.edited.is_some(), one.editor.is_some()));
    }
    let told = !named.contains(&Untold::TextEdits);
    for (what, edited, editor) in read {
        hold(edited == told && editor == told, LAW, || {
            format!(
                "{what} gave an edited text edited {edited}, editor {editor}; untold is {named:?}"
            )
        })?;
    }
    let named = c.untold();
    let filter = ChangeFilter {
        states: ChangeStates::All,
        numbers: vec![change],
        ..ChangeFilter::default()
    };
    let listed = got(LAW, "the changes", c.changes(&filter, ALL_MAX))?.into_items();
    let delta = got(LAW, "the delta", c.delta(None, ALL_MAX))?.changes;
    let mut read = vec![(
        "change",
        got(LAW, "the change", c.change(change, ALL_MAX))?.digest,
    )];
    read.extend(listed.into_iter().map(|d| ("changes", d)));
    read.extend(delta.into_iter().map(|d| ("delta", d)));
    let edits = !named.contains(&Untold::TextEdits);
    let closes = !named.contains(&Untold::Closes);
    for (what, d) in read.iter().filter(|(_, d)| d.no == change) {
        let have = (d.edited.is_some(), d.editor.is_some(), !d.closes.is_empty());
        hold(have == (edits, edits, closes), LAW, || {
            format!("{what} gave edited, editor, closes as {have:?}; untold is {named:?}")
        })?;
    }
    Ok(())
}

/// `link` and `page` make no request, whatever they name, and answer the
/// same before and after the item is read: they are made from what the
/// adapter is set to, never from a text. The fixture holds ticket `key`,
/// blueprint `no` and change `change`, whose texts hold the address
/// `foreign` of another host; no link is on that host.
pub fn a_link_asks_nothing(
    site: &dyn Site,
    (t, key): (&mut dyn Tickets, &TicketKey),
    (b, no): (&mut dyn Blueprints, BlueprintNo),
    (c, change): (&mut dyn CodeHost, ChangeNo),
    foreign: &str,
    sent: &mut dyn FnMut() -> u64,
) -> Law {
    const LAW: &str = "untold::a_link_asks_nothing";
    let cites = [
        Cite::Ticket(Ref::Here(key.clone())),
        Cite::Blueprint(Ref::Here(no)),
        Cite::Change(Ref::Here(change)),
    ];
    let pages = [SitePage::Project, SitePage::Tickets(Filter::default())];
    let mut read: Vec<Vec<Option<WebLink>>> = Vec::new();
    for round in 0..2 {
        read.push(unsent(LAW, "a link", sent, || {
            let mut all: Vec<Option<WebLink>> = Vec::new();
            for what in &cites {
                all.extend([t.link(what), b.link(what), c.link(what)]);
            }
            all.extend(pages.iter().map(|p| site.page(p)));
            all
        })?);
        if round == 0 {
            got(LAW, "the ticket", t.ticket(key, Depth::All, None))?;
            got(LAW, "the blueprint", b.blueprint(no, Depth::All))?;
            got(LAW, "the change", c.change(change, ALL_MAX))?;
        }
    }
    hold(read[0] == read[1], LAW, || {
        format!("linked {:?}, after the reads {:?}", read[0], read[1])
    })?;
    let stray = read[0]
        .iter()
        .flatten()
        .find(|l| l.as_str().starts_with(foreign));
    hold(stray.is_none(), LAW, || {
        format!("{stray:?} is from the item's text")
    })
}
