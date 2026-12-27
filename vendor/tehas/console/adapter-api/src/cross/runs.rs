//! The crossings the `runs` resource reaches: a run, the filter of a list,
//! a page of runs and a run's number, `to` and `from`. What the ports check
//! when a value is made, `from` checks again: a run's number is the
//! decimal text of a number that is never zero, as a change's is.

/// The runs port's types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::check_status;
    use tehas_ports as p;

    pub fn run_id(v: p::RunId) -> String {
        v.get().to_string()
    }

    pub fn run_filter(v: &p::RunFilter) -> w::RunFilter {
        w::RunFilter {
            head_commit: v.head_commit.as_ref().map(|c| c.as_str().to_string()),
            branch: v.branch.as_ref().map(|b| b.as_str().to_string()),
            workflow: v.workflow.clone(),
        }
    }

    pub fn run(v: &p::Run) -> w::Run {
        w::Run {
            id: run_id(v.id),
            status: check_status(&v.status),
            head_commit: v.head_commit.as_str().to_string(),
            branch: v.branch.as_ref().map(|b| b.as_str().to_string()),
            workflow: v.workflow.clone(),
            link: v.link.as_ref().map(|l| l.as_str().to_string()),
        }
    }

    pub fn took_run(v: &p::Took<p::Run>) -> w::TookRun {
        w::TookRun {
            items: v.items.iter().map(run).collect(),
            more: v.more,
        }
    }
}

/// The runs port's types read back from the world's.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{check_status, nonzero, web_link, MALFORMED};
    use tehas_ports as p;

    /// A run's number: the decimal text of a number that is never zero,
    /// digits alone, no sign, no leading zero, within `u64`.
    pub fn run_id(text: &str) -> p::Got<p::RunId> {
        nonzero(text).map(p::RunId::from)
    }

    fn branch(text: String) -> p::Got<p::Branch> {
        p::Branch::new(text).map_err(|_| MALFORMED)
    }

    fn commit(text: String) -> p::Got<p::CommitId> {
        p::CommitId::new(text).map_err(|_| MALFORMED)
    }

    pub fn run_filter(v: w::RunFilter) -> p::Got<p::RunFilter> {
        Ok(p::RunFilter {
            head_commit: v.head_commit.map(commit).transpose()?,
            branch: v.branch.map(branch).transpose()?,
            workflow: v.workflow,
        })
    }

    pub fn run(v: w::Run) -> p::Got<p::Run> {
        let mut out = p::Run::new(
            run_id(&v.id)?,
            check_status(v.status)?,
            commit(v.head_commit)?,
        );
        out.branch = v.branch.map(branch).transpose()?;
        out.workflow = v.workflow;
        out.link = v.link.map(web_link).transpose()?;
        Ok(out)
    }

    pub fn took_run(v: w::TookRun) -> p::Got<p::Took<p::Run>> {
        let mut out = p::Took::<p::Run>::default();
        out.items = v.items.into_iter().map(run).collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{from, to};
    use tehas_ports as p;

    fn run(id: u64, branch: Option<&str>) -> p::Run {
        let mut r = p::Run::new(
            p::RunId::new(id).unwrap(),
            p::CheckStatus::Done(p::Conclusion::Passed),
            p::CommitId::new("c".repeat(40)).unwrap(),
        );
        r.branch = branch.map(|b| p::Branch::new(b).unwrap());
        r.workflow = "ci".into();
        r.link = Some(p::WebLink::new("https://fake.test/runs/7").unwrap());
        r
    }

    #[test]
    fn the_runs_types_cross_both_ways_as_themselves() {
        for r in [run(7, Some("main")), run(u64::MAX, None)] {
            assert_eq!(from::run(to::run(&r)), Ok(r.clone()));
        }
        let mut bare = run(1, None);
        (bare.workflow, bare.link, bare.status) = (String::new(), None, p::CheckStatus::Queued);
        assert_eq!(from::run(to::run(&bare)), Ok(bare));
        let mut page = p::Took::<p::Run>::default();
        page.items = vec![run(9, Some("main")), run(8, None)];
        page.more = true;
        assert_eq!(from::took_run(to::took_run(&page)), Ok(page));
        for filter in [
            p::RunFilter::default(),
            p::RunFilter {
                head_commit: Some(p::CommitId::new("c".repeat(40)).unwrap()),
                branch: Some(p::Branch::new("main").unwrap()),
                workflow: Some("ci".into()),
            },
        ] {
            assert_eq!(from::run_filter(to::run_filter(&filter)), Ok(filter));
        }
    }

    #[test]
    fn a_runs_number_reads_strictly() {
        assert_eq!(from::run_id("7"), Ok(p::RunId::new(7).unwrap()));
        assert_eq!(
            from::run_id(&u64::MAX.to_string()),
            Ok(p::RunId::new(u64::MAX).unwrap())
        );
        let past = format!("{}0", u64::MAX);
        for text in [
            "0", "", "-1", "+7", "07", "00", " 7", "7 ", "1e3", "seven", &past,
        ] {
            assert_eq!(from::run_id(text), Err(from_malformed()), "{text:?}");
        }
        let mut lying = to::run(&run(7, None));
        lying.id = "0".into();
        assert_eq!(from::run(lying), Err(from_malformed()));
    }

    fn from_malformed() -> p::Outcome {
        crate::cross::from::MALFORMED
    }
}
