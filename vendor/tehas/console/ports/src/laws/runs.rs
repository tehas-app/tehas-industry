//! Laws of the runs port. A list is one page of the newest runs, as the
//! other first-n reads of the ports are: `first` of them, with `more`.

use std::num::NonZeroU32;

use super::{got, hold, Law};
use crate::{Outcome, RunFilter, RunId, Runs};

/// A page large enough for every fixture's runs.
const ALL: NonZeroU32 = NonZeroU32::new(100).unwrap();

/// The runs the filter takes are the fixture's `want`, newest first, and
/// a page of `first` holds the newest `first` of them, with `more` exactly
/// when it leaves some out, for every `first` up to one past them all.
/// No run of a page is one the filter does not take.
pub fn a_list_keeps_its_filter(h: &mut dyn Runs, filter: &RunFilter, want: &[RunId]) -> Law {
    const LAW: &str = "runs::a_list_keeps_its_filter";
    let past = u32::try_from(want.len()).unwrap_or(u32::MAX - 1) + 1;
    for n in (1..=past).filter_map(NonZeroU32::new) {
        let page = got(LAW, "the page", h.recent(filter, n))?;
        let ids: Vec<RunId> = page.items.iter().map(|r| r.id).collect();
        let newest = &want[..want.len().min(n.get() as usize)];
        hold(ids == newest, LAW, || {
            format!("a page of {n} listed {ids:?}, not {newest:?}")
        })?;
        let more = want.len() > n.get() as usize;
        hold(page.more == more, LAW, || {
            format!("a page of {n} of {} said more {}", want.len(), page.more)
        })?;
        let stray: Vec<RunId> = (page.items.iter())
            .filter(|r| !filter.takes(r))
            .map(|r| r.id)
            .collect();
        hold(stray.is_empty(), LAW, || {
            format!("{stray:?} are not runs the filter takes")
        })?;
    }
    Ok(())
}

/// Each run of a list reads back by its number as the list gave it.
/// The fixture holds at least one run the filter takes.
pub fn a_listed_run_reads_back_the_same(h: &mut dyn Runs, filter: &RunFilter) -> Law {
    const LAW: &str = "runs::a_listed_run_reads_back_the_same";
    let page = got(LAW, "the list", h.recent(filter, ALL))?;
    hold(!page.items.is_empty(), LAW, || {
        "the fixture lists no run".into()
    })?;
    for listed in &page.items {
        let one = got(LAW, "the run", h.run(listed.id))?;
        hold(one == *listed, LAW, || {
            format!("{:?} reads as {one:?}, listed as {listed:?}", listed.id)
        })?;
    }
    Ok(())
}

/// A number the project has no run of is `NotFound`, never another run.
/// `absent` is a number the fixture holds no run of.
pub fn an_unknown_run_is_not_found(h: &mut dyn Runs, absent: RunId) -> Law {
    const LAW: &str = "runs::an_unknown_run_is_not_found";
    let answer = h.run(absent);
    hold(answer == Err(Outcome::NotFound), LAW, || {
        format!("{absent:?} answered {answer:?}")
    })
}

/// A list the site could not read is an outcome, never an empty list: no
/// caller reads a failure as a branch with no run. `failing` is a handle
/// whose calls fail, as a site down or a credential gone. A call that this
/// side refuses never asked the site, so it shows nothing of a failure there.
pub fn a_failure_is_never_no_runs(failing: &mut dyn Runs) -> Law {
    const LAW: &str = "runs::a_failure_is_never_no_runs";
    let answer = failing.recent(&RunFilter::default(), ALL);
    let failed = matches!(&answer, Err(o) if !matches!(o, Outcome::Refused(_)));
    hold(failed, LAW, || {
        format!("a failing handle answered {answer:?}")
    })
}
