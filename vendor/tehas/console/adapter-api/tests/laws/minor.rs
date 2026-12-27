//! The world's minor 3.1.0 under the host. A component built for 3.0.0
//! (the probe of `Kind::Older`) instantiates and serves as it did, and is
//! sent nothing of what 3.1.0 added: the code host's `diff` and
//! `merge-ways`, its writes' `set-draft` and `merge-as`, and the runs
//! handle answer `refused` of `unsupported` before anything reaches the
//! site, the pin's question of the project's facts among it. A component
//! of 3.1.0 (the forwarding probe) loads beside it, and the host serves it
//! all 3.1.0 added: the code host's four through the host, and its runs, a
//! page of the newest runs and one run, held to what was asked, its
//! reports and its meter named as the runs'. Served on the cycle's socket
//! under the merge grant, a merge-as of the 3.0.0 component is refused so
//! before the host's own look at whose change it is: the site is asked
//! nothing. The change's own branch, named by a merge-as of the 3.1.0
//! component, reaches the write's receipt through all of it.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::probe::{self, HostGives, Kind, Lie, MEMORY};
use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::to;
use tehas_adapter_api::imports;
use tehas_adapter_api::serve::Served;
use tehas_adapter_api::shim::Adapter;
use tehas_adapter_api::site::AdapterSite;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, RunsOp, World, OPERATOR};
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.minor");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn unsupported<T>() -> Got<T> {
    Err(Outcome::Refused(Refusal::Unsupported))
}

/// The version of the world the probe of `kind` imports.
fn version(kind: Kind) -> Option<&'static str> {
    let (engine, component, _) = probe::probe(kind);
    imports::version_of(component, engine)
}

/// The adapter of `kind` over the fake of `w`, its writes pinned to the
/// world's own project: a write that asked the pin's question would send
/// a read of the project's facts.
fn pinned(w: &World, kind: Kind) -> Adapter<probe::Host> {
    let gives = HostGives {
        pin: Some(w.project_id()),
        ..HostGives::new(Arc::new(SameItem))
    };
    probe::made_linked(
        FakeSite::new(w),
        Lie::None,
        Arc::default(),
        MEMORY,
        kind,
        gives,
    )
    .expect("the component instantiates under this host")
}

/// The branch each change here merges into.
fn main() -> Branch {
    Branch::new("main").unwrap()
}

/// The adapter answers what 3.0.0 had.
fn serves_the_old(adapter: &Adapter<probe::Host>) {
    assert!(!adapter.realms().is_empty(), "the site answers its realms");
    let mut reads = adapter.code_host(&full(), C).expect("the code host opens");
    assert!(reads.facts().is_ok(), "a read of 3.0.0 is served");
}

/// The code host's reads 3.1.0 added, each refused as unsupported.
fn code_host_refuses(adapter: &Adapter<probe::Host>, no: ChangeNo) {
    let mut reads = adapter.code_host(&full(), C).expect("the code host opens");
    let mut sink = Vec::new();
    assert_eq!(reads.diff(no, 1000, &mut sink), unsupported());
    assert!(sink.is_empty(), "no byte of a diff was written");
    assert_eq!(reads.merge_ways(), unsupported());
}

/// The code host's writes 3.1.0 added, each refused as unsupported, the
/// merges that drop the head among them.
fn code_host_writes_refuse(adapter: &Adapter<probe::Host>, no: ChangeNo) {
    let mut writes = adapter
        .code_host_writes(&full(), C)
        .expect("the code host's writes open");
    assert_eq!(writes.set_draft(no, true), unsupported());
    let head = CommitId::new("a".repeat(40)).unwrap();
    for (subject, drop_head) in [(Some("subject"), true), (None, true), (None, false)] {
        assert_eq!(
            writes.merge_as(no, &head, &main(), MergeHow::Squash, subject, drop_head),
            unsupported(),
            "merge-as with subject {subject:?} and drop_head {drop_head}"
        );
    }
}

/// The code host's reads 3.1.0 added, answered through the component:
/// the diff a sink the host sends, the merge ways the project's.
fn code_host_answers(adapter: &Adapter<probe::Host>, w: &World, no: ChangeNo) {
    let mut reads = adapter.code_host(&full(), C).expect("the code host opens");
    let mut sink = Vec::new();
    reads.diff(no, 1000, &mut sink).expect("the diff is sent");
    let mut want = Vec::new();
    let mut direct = FakeSite::new(w).code_host(&full(), C).unwrap();
    direct.diff(no, 1000, &mut want).unwrap();
    assert_eq!(sink, want, "the diff is the site's, whole");
    assert!(!sink.is_empty(), "the change has a diff");
    let ways = reads.merge_ways().expect("the merge ways are read");
    assert_eq!(ways, direct.merge_ways().unwrap());
}

/// The code host's writes 3.1.0 added, made through the component: a
/// draft made and undone, and a merge that drops the head.
fn code_host_writes_answer(adapter: &Adapter<probe::Host>, w: &World, no: ChangeNo) {
    let mut writes = adapter
        .code_host_writes(&full(), C)
        .expect("the code host's writes open");
    writes.set_draft(no, true).expect("a draft is made");
    assert!(writes.change(no, ALL_MAX).unwrap().digest.draft);
    writes.set_draft(no, false).expect("and undone");
    let head = w.head("work").expect("the change's head");
    assert_eq!(
        writes.merge_as(
            no,
            &head,
            &main(),
            MergeHow::Squash,
            Some("Land the work"),
            true
        ),
        Ok(None)
    );
    assert_eq!(w.head("work"), None, "its head was dropped");
}

/// The runs handle 3.1.0 added, refused as unsupported, to a person too:
/// never opened to answer a page of none.
fn runs_refuse(adapter: &Adapter<probe::Host>) {
    for by in [full(), Actor::Person(PersonKey::new("pat"))] {
        assert_eq!(
            adapter.runs(&by, C).err(),
            Some(Outcome::Refused(Refusal::Unsupported)),
            "{by:?}"
        );
    }
}

#[test]
fn a_component_of_3_0_0_loads_and_refuses_what_3_1_0_added() {
    assert_eq!(version(Kind::Older), Some("3.0.0"));
    let w = World::same_item();
    let adapter = pinned(&w, Kind::Older);
    serves_the_old(&adapter);
    let no = ChangeNo::new(1).unwrap();
    let (sent, meter, wrote) = (w.sent(), adapter.meter(), w.wrote());
    code_host_refuses(&adapter, no);
    code_host_writes_refuse(&adapter, no);
    runs_refuse(&adapter);
    assert_eq!(w.sent(), sent, "no request reached the site");
    assert_eq!(adapter.meter(), meter, "the meter did not move");
    assert_eq!(w.wrote(), wrote, "nothing was written");
}

/// The probe of 3.0.0 writes its world into a folder of the TMPDIR and
/// takes it away again once the component is built: the tests' TMPDIR
/// holds nothing of it after them.
#[test]
fn the_older_probe_leaves_nothing_in_the_tmpdir() {
    assert_eq!(version(Kind::Older), Some("3.0.0"));
    let ours = format!("tehas-probe-older-{}", std::process::id());
    let left: Vec<_> = std::fs::read_dir(std::env::temp_dir())
        .expect("the TMPDIR reads")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| *n == ours || n.starts_with(&format!("{ours}-")))
        .collect();
    assert!(left.is_empty(), "the probe left {left:?} in the TMPDIR");
}

#[test]
fn a_component_of_3_1_0_answers_the_code_hosts_new_methods_through_the_host() {
    assert_eq!(version(Kind::Forward), Some(imports::VERSION));
    let w = World::same_item().change(50, "work", |c| c.title("work"));
    w.put_file("work", "notes.txt", b"the work");
    let adapter = pinned(&w, Kind::Forward);
    serves_the_old(&adapter);
    let no = ChangeNo::new(50).unwrap();
    code_host_answers(&adapter, &w, no);
    code_host_writes_answer(&adapter, &w, no);
}

#[track_caller]
fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn id(n: u64) -> RunId {
    RunId::new(n).unwrap()
}

fn first(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn run(n: u64, branch: Option<&str>, at: char) -> Run {
    let mut r = Run::new(
        id(n),
        CheckStatus::Done(Conclusion::Passed),
        CommitId::new(at.to_string().repeat(40)).unwrap(),
    );
    r.branch = branch.map(|b| Branch::new(b).unwrap());
    r.workflow = "ci".to_string();
    r
}

/// Four runs, oldest first: two of `main`, one of a feature, one of no
/// branch.
fn runs_world() -> World {
    World::same_item()
        .workflow_run(run(11, Some("main"), 'a'))
        .workflow_run(run(12, None, 'a'))
        .workflow_run(run(13, Some("feature"), 'b'))
        .workflow_run(run(14, Some("main"), 'c'))
}

fn on(branch: &str) -> RunFilter {
    RunFilter {
        branch: Some(Branch::new(branch).unwrap()),
        ..RunFilter::default()
    }
}

/// The forwarding probe over `site`, the host answering in its place
/// where it lies.
fn forward(site: impl Site + 'static, lie: Lie) -> Adapter<probe::Host> {
    probe::made(site, lie, Arc::default(), MEMORY, Kind::Forward)
        .expect("the component instantiates under this host")
}

/// The ports' laws of the runs hold through a component of 3.1.0, and its
/// pages are the fake's own: newest first, no more than asked, `more`
/// exactly when the fake holds more. Nothing is written.
#[test]
fn a_component_of_3_1_0_serves_the_runs_through_the_host() {
    let w = runs_world();
    let adapter = forward(FakeSite::new(&w), Lie::None);
    let mut h = adapter.runs(&full(), C).expect("the runs open");
    for (filter, want) in [
        (RunFilter::default(), vec![id(14), id(13), id(12), id(11)]),
        (on("main"), vec![id(14), id(11)]),
        (on("gone"), Vec::new()),
    ] {
        ok(laws::runs::a_list_keeps_its_filter(
            h.as_mut(),
            &filter,
            &want,
        ));
    }
    ok(laws::runs::a_listed_run_reads_back_the_same(
        h.as_mut(),
        &RunFilter::default(),
    ));
    ok(laws::runs::an_unknown_run_is_not_found(h.as_mut(), id(99)));
    let fake = FakeSite::new(&w);
    let mut direct = fake.runs(&full(), C).expect("the runs open");
    for n in 1..=5 {
        let page = h.recent(&RunFilter::default(), first(n));
        assert_eq!(page, direct.recent(&RunFilter::default(), first(n)), "{n}");
        let page = page.expect("the page reads");
        assert!(page.items.len() <= n as usize, "{n}");
        assert_eq!(page.more, n < 4, "{n}");
    }
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// The runs' calls enter the host as the runs' port methods, the port
/// word and the world's method with underscores.
#[test]
fn the_runs_enter_as_their_port_methods() {
    let entered = probe::Entered::default();
    let adapter = probe::adapter_entered(FakeSite::new(&runs_world()), Lie::None, entered.clone());
    let mut h = adapter.runs(&full(), C).expect("the runs open");
    h.recent(&on("main"), first(1)).expect("the page reads");
    h.run(id(13)).expect("the run reads");
    let names: Vec<String> = entered
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(m, _)| m.clone())
        .collect();
    assert_eq!(names, ["runs.recent", "runs.run"]);
}

/// A page no site could have given is never a page: more runs than were
/// asked is cut, a run the filter does not take and a run twice are
/// inconsistent, and a run numbered zero does not read.
#[test]
fn a_page_a_component_lies_about_is_refused() {
    let w = runs_world();
    let lying = |runs: Vec<Run>| {
        let adapter = forward(
            FakeSite::new(&w),
            Lie::Runs(runs.iter().map(to::run).collect()),
        );
        adapter.runs(&full(), C).expect("the runs open")
    };
    let three = vec![
        run(14, Some("main"), 'c'),
        run(13, Some("main"), 'b'),
        run(11, Some("main"), 'a'),
    ];
    assert_eq!(
        lying(three.clone()).recent(&on("main"), first(2)),
        Err(Outcome::Unread(Unread::Cut))
    );
    assert!(
        lying(three).recent(&on("main"), first(3)).is_ok(),
        "the page of three reads"
    );
    let stray = vec![run(14, Some("main"), 'c'), run(13, Some("feature"), 'b')];
    assert_eq!(
        lying(stray).recent(&on("main"), first(5)),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    let twice = vec![run(14, Some("main"), 'c'), run(14, Some("main"), 'c')];
    assert_eq!(
        lying(twice).recent(&RunFilter::default(), first(5)),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    let mut zero = to::run(&run(14, Some("main"), 'c'));
    zero.id = "0".to_string();
    let adapter = forward(FakeSite::new(&w), Lie::Runs(vec![zero]));
    let mut h = adapter.runs(&full(), C).expect("the runs open");
    assert_eq!(
        h.recent(&RunFilter::default(), first(5)),
        Err(Outcome::Unread(Unread::Malformed))
    );
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// A component's meter and reports cannot name the runs, which the
/// world's `port-name` does not hold: the host reads them back as the
/// runs', by the handle that made them, so the runs' calls charge the
/// runs and no unknown port.
#[test]
fn the_runs_calls_are_metered_and_reported_as_the_runs() {
    let w = runs_world();
    let adapter = forward(FakeSite::new(&w), Lie::None);
    let mut h = adapter.runs(&full(), C).expect("the runs open");
    h.recent(&on("main"), first(1)).expect("the page reads");
    let rows = adapter.meter();
    assert!(
        rows.iter()
            .any(|r| (r.caller, r.port, r.pool, r.calls) == (C, PortName::Runs, Pool::Calls, 1)),
        "{rows:?}"
    );
    assert!(rows.iter().all(|r| r.port != PortName::Unknown), "{rows:?}");
    // The world's crossing still names no runs: the host names them.
    assert_eq!(to::port_name(PortName::Runs), w::PortName::Unknown);
    let down = Faulty::new(FakeSite::new(&w)).on(Op::Runs(RunsOp::Recent), Fault::Timeout);
    let adapter = forward(down, Lie::None);
    let mut h = adapter.runs(&full(), C).expect("the runs open");
    assert!(h.recent(&RunFilter::default(), first(1)).is_err());
    let reports = h.take_reports().expect("the reports are taken");
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].port, PortName::Runs, "{reports:?}");
}

/// A folder of its own for one served site, 0700 as the host wants it.
fn sock_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "minor-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&dir)
        .expect("the laws may make a temporary directory");
    dir
}

/// The calls each adapter the host made has metered, all rows of all.
fn metered(made: &Mutex<Vec<Arc<Adapter<probe::Host>>>>) -> u32 {
    let made = made.lock().unwrap();
    made.iter()
        .flat_map(|adapter| adapter.meter())
        .map(|row| row.calls)
        .sum()
}

#[test]
fn a_merge_as_under_the_merge_grant_sends_a_component_of_3_0_0_nothing() {
    // The cycle's own change and another's: the merge grant's look at
    // whose change it is would read either one, and must read neither
    // where the component has no merge-as to ask.
    let w = World::same_item()
        .change(50, "work", |c| c.title("work"))
        .change(51, "theirs", |c| c.title("theirs").author("alice"));
    let made: Arc<Mutex<Vec<Arc<Adapter<probe::Host>>>>> = Arc::default();
    // The probe compiles once per process: here, not inside the connection's
    // make, where the realm question waits only the quiet limit.
    let _ = probe::probe(Kind::Older);
    let dir = sock_dir();
    let served = Served::start_with(&dir, {
        let (w, made) = (w.clone(), made.clone());
        move |_| {
            let adapter = Arc::new(pinned(&w, Kind::Older));
            made.lock().unwrap().push(adapter.clone());
            adapter
        }
    })
    .expect("the sockets bind");
    let site =
        AdapterSite::connect(served.dir(), Socket::Cycle, Ok(None)).expect("the cycle connects");
    let mut writes = site
        .code_host_writes(&Actor::Ours(Scope::CycleMerge), C)
        .expect("the code host's writes open under the merge grant");
    for (n, branch) in [(50, "work"), (51, "theirs")] {
        let no = ChangeNo::new(n).unwrap();
        let head = w.head(branch).expect("the change's head");
        for (subject, drop_head) in [(Some("subject"), true), (None, true), (None, false)] {
            let (sent, meter, wrote) = (w.sent(), metered(&made), w.wrote());
            assert_eq!(
                writes.merge_as(no, &head, &main(), MergeHow::Squash, subject, drop_head),
                unsupported(),
                "merge-as of {n} with subject {subject:?} and drop_head {drop_head}"
            );
            assert_eq!(w.sent(), sent, "no request of {n} reached the site");
            assert_eq!(metered(&made), meter, "the meter of {n} did not move");
            assert_eq!(w.wrote(), wrote, "nothing of {n} was written");
        }
    }
    drop(writes);
    drop(served);
    let _ = std::fs::remove_dir_all(dir);
}

/// The change's own branch, named by the component, crosses the shim, the
/// server and the caller's site whole, to the write's receipt: the merge
/// is done, on the first ask and on the next. Any other name is unread
/// there too, never a refusal.
#[test]
fn the_changes_branch_the_component_names_reaches_the_receipt_through_the_served_host() {
    let _ = probe::probe(Kind::Forward);
    let work = Branch::new("work").unwrap();
    for (lie, want) in [
        (Lie::None, Ok(Receipt::Merged(Some(work)))),
        (
            Lie::Left("main".into()),
            Err(Outcome::Unread(Unread::Inconsistent)),
        ),
        (
            Lie::Left("a branch".into()),
            Err(Outcome::Unread(Unread::Malformed)),
        ),
    ] {
        let w = World::same_item().change(50, "work", |c| c.title("work"));
        // An open change into `work`: the site keeps the branch.
        w.push("above", "above", OPERATOR);
        let new = NewChange {
            head: Branch::new("above").unwrap(),
            base: Branch::new("work").unwrap(),
            title: "above".into(),
            body: Body::Text("over the work".into()),
            draft: false,
            closes: vec![],
        };
        FakeSite::new(&w)
            .code_host_writes(&full(), C)
            .unwrap()
            .open_change(&new)
            .unwrap();
        let dir = sock_dir();
        let served = Served::start_with(&dir, {
            let w = w.clone();
            move |_| {
                Arc::new(
                    probe::made_linked(
                        FakeSite::new(&w),
                        lie.clone(),
                        Arc::default(),
                        MEMORY,
                        Kind::Forward,
                        HostGives::new(Arc::new(SameItem)),
                    )
                    .expect("the component instantiates"),
                )
            }
        })
        .expect("the sockets bind");
        let site = AdapterSite::connect(served.dir(), Socket::Cycle, Ok(None))
            .expect("the cycle connects");
        let by = Actor::Ours(Scope::CycleMerge);
        let mut writer = Writer {
            tickets: site.ticket_writes(&by, C).expect("the tickets open"),
            blueprints: site.blueprint_writes(&by, C).expect("the blueprints open"),
            code_host: site.code_host_writes(&by, C).expect("the code host opens"),
        };
        let write = Write::MergeAs {
            no: ChangeNo::new(50).unwrap(),
            head: w.head("work").unwrap(),
            base: main(),
            how: MergeHow::Squash,
            subject: None,
            drop_head: true,
        };
        assert_eq!(writer.send(&write, &NoBlobs), want);
        if want.is_ok() {
            assert_eq!(writer.send(&write, &NoBlobs), want, "asked again");
        }
        drop(writer);
        drop(served);
        let _ = std::fs::remove_dir_all(dir);
    }
}
