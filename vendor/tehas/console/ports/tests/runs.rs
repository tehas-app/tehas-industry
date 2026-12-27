//! The runs port against the fake: its laws, the wrapper's faults on it,
//! who may make a runs handle, and the refusal every other site answers.

use std::sync::Arc;

use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, RunsOp, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.runs");

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn id(n: u64) -> RunId {
    RunId::new(n).unwrap()
}

fn n(first: u32) -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(first).unwrap()
}

fn ids(page: &Took<Run>) -> Vec<u64> {
    page.items.iter().map(|r| r.id.get()).collect()
}

fn commit(c: char) -> CommitId {
    CommitId::new(c.to_string().repeat(40)).unwrap()
}

fn run(n: u64, workflow: &str, branch: Option<&str>, at: char, status: CheckStatus) -> Run {
    let mut r = Run::new(id(n), status, commit(at));
    r.branch = branch.map(|b| Branch::new(b).unwrap());
    r.workflow = workflow.to_string();
    r.link = Some(WebLink::new(format!("https://example.test/runs/{n}")).unwrap());
    r
}

/// Five runs, oldest first: two workflows, two branches, a tag's run of
/// no branch, one still running and one queued.
fn world() -> World {
    let passed = CheckStatus::Done(Conclusion::Passed);
    World::new()
        .workflow_run(run(11, "ci", Some("main"), 'a', passed))
        .workflow_run(run(12, "release", None, 'a', passed))
        .workflow_run(run(13, "ci", Some("feature"), 'b', CheckStatus::Running))
        .workflow_run(run(
            14,
            "ci",
            Some("main"),
            'c',
            CheckStatus::Done(Conclusion::Failed),
        ))
        .workflow_run(run(15, "lint", Some("main"), 'c', CheckStatus::Queued))
}

fn filter(head: Option<char>, branch: Option<&str>, workflow: Option<&str>) -> RunFilter {
    RunFilter {
        head_commit: head.map(commit),
        branch: branch.map(|b| Branch::new(b).unwrap()),
        workflow: workflow.map(str::to_string),
    }
}

#[test]
fn runs_a_list_keeps_its_filter() {
    let site = FakeSite::new(&world());
    let mut h = site.runs(&full(), C).unwrap();
    let cases: [(RunFilter, &[u64]); 6] = [
        (RunFilter::default(), &[15, 14, 13, 12, 11]),
        (filter(None, Some("main"), None), &[15, 14, 11]),
        (filter(None, Some("main"), Some("ci")), &[14, 11]),
        (filter(Some('c'), None, None), &[15, 14]),
        (filter(Some('a'), None, Some("release")), &[12]),
        (filter(None, Some("gone"), None), &[]),
    ];
    for (f, want) in cases {
        let want: Vec<RunId> = want.iter().map(|n| id(*n)).collect();
        ok(laws::runs::a_list_keeps_its_filter(h.as_mut(), &f, &want));
    }
}

#[test]
fn runs_a_listed_run_reads_back_the_same() {
    let site = FakeSite::new(&world());
    let mut h = site.runs(&full(), C).unwrap();
    ok(laws::runs::a_listed_run_reads_back_the_same(
        h.as_mut(),
        &RunFilter::default(),
    ));
    ok(laws::runs::a_listed_run_reads_back_the_same(
        h.as_mut(),
        &filter(None, Some("feature"), None),
    ));
}

#[test]
fn runs_an_unknown_run_is_not_found() {
    let site = FakeSite::new(&world());
    let mut h = site.runs(&full(), C).unwrap();
    ok(laws::runs::an_unknown_run_is_not_found(h.as_mut(), id(99)));
}

#[test]
fn runs_a_page_is_the_newest_first() {
    let site = FakeSite::new(&world());
    let mut h = site.runs(&full(), C).unwrap();
    let main = filter(None, Some("main"), None);
    let one = h.recent(&main, n(1)).unwrap();
    assert_eq!(ids(&one), [15]);
    assert!(one.more);
    let two = h.recent(&main, n(2)).unwrap();
    assert_eq!(ids(&two), [15, 14]);
    assert!(two.more);
    let three = h.recent(&main, n(3)).unwrap();
    assert_eq!(ids(&three), [15, 14, 11]);
    assert!(!three.more);
    let past = h.recent(&main, n(50)).unwrap();
    assert_eq!(ids(&past), [15, 14, 11]);
    assert!(!past.more);
}

#[test]
fn runs_a_page_that_leaves_one_out_breaks_the_law() {
    // A handle that drops the newest run of every page: the law sees it.
    struct Skips(Box<dyn Runs + Send>);
    impl Reports for Skips {
        fn take_reports(&mut self) -> Got<Vec<Report>> {
            self.0.take_reports()
        }
    }
    impl Runs for Skips {
        fn recent(&mut self, f: &RunFilter, first: std::num::NonZeroU32) -> Got<Took<Run>> {
            let mut page = self.0.recent(f, first)?;
            if !page.items.is_empty() {
                page.items.remove(0);
            }
            Ok(page)
        }
        fn run(&mut self, id: RunId) -> Got<Run> {
            self.0.run(id)
        }
    }
    let site = FakeSite::new(&world());
    let mut h = Skips(site.runs(&full(), C).unwrap());
    let want = [id(15), id(14), id(11)];
    let main = filter(None, Some("main"), None);
    assert!(laws::runs::a_list_keeps_its_filter(&mut h, &main, &want).is_err());
}

#[test]
fn runs_a_failure_is_never_no_runs() {
    let w = world();
    let faulty = Faulty::new(FakeSite::new(&w)).on(Op::Runs(RunsOp::Recent), Fault::Timeout);
    let mut down = faulty.runs(&full(), C).unwrap();
    ok(laws::runs::a_failure_is_never_no_runs(down.as_mut()));
    assert_eq!(faulty.calls(Op::Runs(RunsOp::Recent)), 1);
    // The fault is on the list alone: one run still reads.
    assert_eq!(down.run(id(13)).map(|r| r.status), Ok(CheckStatus::Running));
    assert_eq!(faulty.calls(Op::Runs(RunsOp::Run)), 1);
    let reports = down.take_reports().unwrap();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].port, PortName::Runs);
}

#[test]
fn runs_failing_on_a_signed_out_person_is_never_no_runs() {
    let w = world().person("p1", "carol");
    let site = FakeSite::new(&w);
    let mut gone = site.runs(&Actor::Person(PersonKey::new("p1")), C).unwrap();
    w.sign_out(&PersonKey::new("p1"));
    ok(laws::runs::a_failure_is_never_no_runs(gone.as_mut()));
}

#[test]
fn a_run_op_is_a_read_of_the_runs_port() {
    for op in [Op::Runs(RunsOp::Recent), Op::Runs(RunsOp::Run)] {
        assert_eq!(op.port(), PortName::Runs);
        assert!(!op.is_write());
        assert_eq!(op.pool(), Pool::Calls);
    }
}

#[test]
fn runs_are_read_only_and_metered_as_runs() {
    let w = world();
    let site = FakeSite::new(&w);
    let mut h = site.runs(&full(), C).unwrap();
    h.recent(&RunFilter::default(), n(10)).unwrap();
    h.run(id(11)).unwrap();
    assert!(w.wrote().is_empty());
    let meter = site.meter();
    assert_eq!(meter.len(), 1, "{meter:?}");
    assert_eq!(meter[0].port, PortName::Runs);
    assert_eq!(meter[0].pool, Pool::Calls);
    assert_eq!(meter[0].calls, 2);
}

#[test]
fn a_run_given_again_takes_its_place() {
    let w = world().workflow_run(run(
        13,
        "ci",
        Some("feature"),
        'b',
        CheckStatus::Done(Conclusion::Cancelled),
    ));
    let site = FakeSite::new(&w);
    let mut h = site.runs(&full(), C).unwrap();
    let all = h.recent(&RunFilter::default(), n(10)).unwrap();
    assert_eq!(ids(&all), [15, 14, 13, 12, 11]);
    assert!(!all.more);
    assert_eq!(
        h.run(id(13)).unwrap().status,
        CheckStatus::Done(Conclusion::Cancelled)
    );
}

#[test]
fn who_may_read_runs() {
    let site = FakeSite::new(&world());
    for scope in [
        Scope::Full,
        Scope::Agent,
        Scope::Cycle,
        Scope::CycleMerge,
        Scope::Session,
        Scope::Read,
    ] {
        assert!(site.runs(&Actor::Ours(scope), C).is_ok(), "{scope:?}");
    }
    assert_eq!(
        site.runs(&Actor::Ours(Scope::Files), C).err(),
        Some(Outcome::Forbidden)
    );
    assert!(site.runs(&Actor::Operator, C).is_ok());
    assert!(site.runs(&Actor::Anonymous, C).is_ok());
}

#[test]
fn an_anonymous_read_of_a_private_project_finds_no_run() {
    let site = FakeSite::new(&world().private());
    let mut h = site.runs(&Actor::Anonymous, C).unwrap();
    assert_eq!(
        h.recent(&RunFilter::default(), n(10)),
        Err(Outcome::NotFound)
    );
    assert_eq!(h.run(id(11)), Err(Outcome::NotFound));
}

#[test]
fn a_site_without_the_code_host_refuses_runs() {
    let w = world();
    for realm in [Realm::Issues, Realm::Tickets] {
        let site = FakeSite::realm(&w, realm);
        assert_eq!(
            site.runs(&full(), C).err(),
            Some(Outcome::Refused(Refusal::Unsupported)),
            "{realm:?}"
        );
    }
    assert!(FakeSite::realm(&w, Realm::CodeHost)
        .runs(&full(), C)
        .is_ok());
}

#[test]
fn a_setup_asks_runs_of_the_code_hosts_site() {
    let w = world();
    let split = Setup::Split(Split {
        code_host: Arc::new(FakeSite::realm(&w, Realm::CodeHost)),
        issues: Arc::new(FakeSite::realm(&w, Realm::Issues)),
        tickets: Arc::new(FakeSite::realm(&w, Realm::Tickets)),
        links: Arc::new(w.clone()),
    });
    let mut h = split.runs(&full(), C).unwrap();
    assert_eq!(h.run(id(12)).unwrap().workflow, "release");
    let one = Setup::One(Arc::new(FakeSite::new(&w)));
    assert!(one.runs(&full(), C).is_ok());
}

#[test]
fn an_arc_of_a_site_forwards_runs() {
    let site: Arc<FakeSite> = Arc::new(FakeSite::new(&world()));
    let mut h = Site::runs(&site, &full(), C).unwrap();
    assert!(h.run(id(11)).is_ok());
}

/// A site written before the runs port: it names no `runs`.
struct Older;

impl Site for Older {
    fn realms(&self) -> &[Realm] {
        &[Realm::CodeHost]
    }
    fn tickets(&self, _: &Actor, _: Caller) -> Got<Box<dyn Tickets + Send>> {
        Err(Outcome::NotFound)
    }
    fn ticket_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        Err(Outcome::NotFound)
    }
    fn blueprints(&self, _: &Actor, _: Caller) -> Got<Box<dyn Blueprints + Send>> {
        Err(Outcome::NotFound)
    }
    fn blueprint_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        Err(Outcome::NotFound)
    }
    fn code_host(&self, _: &Actor, _: Caller) -> Got<Box<dyn CodeHost + Send>> {
        Err(Outcome::NotFound)
    }
    fn code_host_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        Err(Outcome::NotFound)
    }
    fn identity(&self, _: &Actor, _: Caller) -> Got<Box<dyn Identity + Send>> {
        Err(Outcome::NotFound)
    }
    fn board(&self, _: &Actor, _: Caller) -> Got<Box<dyn Board + Send>> {
        Err(Outcome::NotFound)
    }
    fn meter(&self) -> Vec<MeterRow> {
        Vec::new()
    }
    fn mark_name(&self, _: &Mark) -> String {
        String::new()
    }
    fn read_names(&self, _: &str) -> Got<Vec<Named>> {
        Ok(Vec::new())
    }
    fn read_page(&self, _: &SitePage) -> Got<Option<WebLink>> {
        Ok(None)
    }
    fn until(&self, _: At) -> Arc<dyn Site> {
        Arc::new(Older)
    }
}

#[test]
fn a_site_that_names_no_runs_refuses_them_unsupported() {
    let refused = Some(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(Older.runs(&full(), C).err(), refused);
    let arc: Arc<dyn Site> = Arc::new(Older);
    assert_eq!(arc.runs(&full(), C).err(), refused);
    assert_eq!(Setup::One(arc).runs(&full(), C).err(), refused);
}
