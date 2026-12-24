//! The runs handle over the adapter's `runs` resource. The host's typed
//! view of the world leaves the resource out (`minor`), so each of its
//! functions is called off the instance by its name in the site's
//! interface, through the handle's one call of an export the typed view
//! leaves out (`Adapter::open_export`, `Handle::ask_export`): bound,
//! deadline, trap count and the `ANSWER` cap are the typed call's own. A
//! component of an older minor exports none of it, and its open answers
//! `refused` of `unsupported` before anything enters it.

use std::num::NonZeroU32;

use tehas_ports::{Got, Outcome, Report, Reports, Run, RunFilter, RunId, Runs, Took, Unread};
use wasmtime::component::{ComponentNamedList, Instance, Lift, Lower, ResourceAny};
use wasmtime::Store;

use super::{as_number, at_most, from, site_func, to, w, Entry, Given, Handle};

/// The runs resource's open, its two reads and its reports, as the
/// site's interface names them.
pub(super) const OPEN: &str = "[static]runs.open";
const LIST: &str = "[method]runs.list-runs";
const RUN: &str = "[method]runs.run";
const REPORTS: &str = "[method]runs.take-reports";

/// The site's function `name` off `instance`, called with `params` as its
/// typed signature reads them. A component that exports no such function,
/// or one of another signature, gives no answer: wasmtime's error.
pub(super) fn reach<T, P, R>(
    store: &mut Store<T>,
    instance: &Instance,
    name: &str,
    params: P,
) -> wasmtime::Result<R>
where
    P: ComponentNamedList + Lower,
    R: ComponentNamedList + Lift,
{
    let func = site_func(store, instance, name)
        .ok_or_else(|| wasmtime::format_err!("the site exports no {name}"))?;
    func.typed::<P, R>(&*store)?.call(&mut *store, params)
}

/// The open of the runs resource: `[static]runs.open` with the actor and
/// the caller, as the typed opens of the other resources are made.
pub(super) fn open<T>(
    store: &mut Store<T>,
    instance: &Instance,
    by: &w::Actor,
    caller: &str,
) -> wasmtime::Result<Result<ResourceAny, w::Outcome>> {
    reach::<_, _, (Result<ResourceAny, w::Outcome>,)>(
        store,
        instance,
        OPEN,
        (by.clone(), caller.to_string()),
    )
    .map(|(opened,)| opened)
}

/// A page of the runs: how many, beside the filter's three words, each
/// none where the filter names none.
pub(super) fn en_list_runs(filter: &RunFilter, first: NonZeroU32) -> Entry {
    Entry::of(
        "runs.list_runs",
        vec![
            ("first", as_number(first.get())),
            (
                "head_commit",
                filter
                    .head_commit
                    .iter()
                    .map(|c| c.as_str().to_string())
                    .collect(),
            ),
            (
                "branch",
                filter
                    .branch
                    .iter()
                    .map(|b| b.as_str().to_string())
                    .collect(),
            ),
            ("workflow", filter.workflow.iter().cloned().collect()),
        ],
    )
}

pub(super) fn en_run(id: RunId) -> Entry {
    Entry::of("runs.run", vec![("id", as_number(id.get()))])
}

/// A page the filter asked: no more than `first` runs, each one the
/// filter takes and none twice, else the answer is no page the site could
/// have given, `Unread(Inconsistent)`. Its order is the site's own and is
/// not checked: the newest first is a known limit of what the host holds
/// a component to.
fn kept(page: &Took<Run>, filter: &RunFilter) -> Got<()> {
    let mut ids: Vec<RunId> = page.items.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != page.items.len() || !page.items.iter().all(|r| filter.takes(r)) {
        return Err(Outcome::Unread(Unread::Inconsistent));
    }
    Ok(())
}

/// A runs handle over the adapter's resource.
pub(super) struct RunsHandle<T: 'static>(pub(super) Handle<T>);

impl<T: Given + Send + 'static> Reports for RunsHandle<T> {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.reports_by(Box::new(|_, i, s, h| {
            reach::<_, _, (Vec<w::Report>,)>(s, i, REPORTS, (h,)).map(|(r,)| Ok(r))
        }))
    }
}

impl<T: Given + Send + 'static> Runs for RunsHandle<T> {
    fn runs(&mut self, filter: &RunFilter, first: NonZeroU32) -> Got<Took<Run>> {
        let entry = en_list_runs(filter, first);
        let asked = to::run_filter(filter);
        let until = self.0.until;
        self.0.ask_export(
            until,
            Some(LIST),
            &entry,
            Box::new(move |_, i, s, h| {
                reach::<_, _, (Result<w::TookRun, w::Outcome>,)>(
                    s,
                    i,
                    LIST,
                    (h, asked, first.get()),
                )
                .map(|(page,)| page)
            }),
            |page| {
                at_most(page.items.len(), first.get())?;
                let page = from::took_run(page)?;
                kept(&page, filter)?;
                Ok(page)
            },
        )
    }

    fn run(&mut self, id: RunId) -> Got<Run> {
        let entry = en_run(id);
        let until = self.0.until;
        self.0.ask_export(
            until,
            Some(RUN),
            &entry,
            Box::new(move |_, i, s, h| {
                reach::<_, _, (Result<w::Run, w::Outcome>,)>(s, i, RUN, (h, to::run_id(id)))
                    .map(|(run,)| run)
            }),
            from::run,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::{Branch, CheckStatus, CommitId};

    fn run(n: u64, branch: &str) -> Run {
        let mut r = Run::new(
            RunId::new(n).unwrap(),
            CheckStatus::Queued,
            CommitId::new("c".repeat(40)).unwrap(),
        );
        r.branch = Some(Branch::new(branch).unwrap());
        r
    }

    fn page(runs: Vec<Run>) -> Took<Run> {
        let mut page = Took::<Run>::default();
        page.items = runs;
        page
    }

    #[test]
    fn a_page_with_a_run_the_filter_does_not_take_or_one_twice_is_no_page() {
        let main = RunFilter {
            branch: Some(Branch::new("main").unwrap()),
            ..RunFilter::default()
        };
        let lie = Err(Outcome::Unread(Unread::Inconsistent));
        assert_eq!(
            kept(&page(vec![run(2, "main"), run(1, "main")]), &main),
            Ok(())
        );
        assert_eq!(kept(&page(Vec::new()), &main), Ok(()));
        assert_eq!(
            kept(&page(vec![run(2, "main"), run(1, "work")]), &main),
            lie
        );
        assert_eq!(
            kept(&page(vec![run(2, "main"), run(2, "main")]), &main),
            lie
        );
        let any = RunFilter::default();
        assert_eq!(
            kept(&page(vec![run(3, "a"), run(1, "b"), run(3, "c")]), &any),
            lie
        );
    }

    #[test]
    fn the_entries_name_the_runs_as_the_shim_names_its_methods() {
        let first = NonZeroU32::new(5).unwrap();
        let e = en_list_runs(&RunFilter::default(), first);
        assert_eq!(e.method, "runs.list_runs");
        assert_eq!(e.value("first"), Some(vec!["5".to_string()]));
        for none in ["head_commit", "branch", "workflow"] {
            assert_eq!(e.value(none), Some(Vec::new()), "{none}");
        }
        let e = en_run(RunId::new(7).unwrap());
        assert_eq!(e.method, "runs.run");
        assert_eq!(e.value("id"), Some(vec!["7".to_string()]));
    }
}
