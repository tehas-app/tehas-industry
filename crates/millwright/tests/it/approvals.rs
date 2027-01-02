//! The approval digest: the pure rule, `approvals::read` on tehas's fake
//! site as the operator (I4 slice 16), and the verb's own failures, which
//! stop before GitHub is read or when it cannot be.

use crate::unreached;

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Output, Stdio};
use std::sync::Arc;

use millwright::Said;
use millwright::{
    ApprovalsKind, Digest, NEVER_EDITED, READ_MAX, SHOWN_MAX, Stop, Waiting, approvals_read,
    digest, parse_record, split, verb,
};
use serde_json::json;
use tehas_ports::fake::{BlueprintsOp, FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{Act, At, Mark, Pool, Site};
use testing::TestDir;

fn w(number: u64) -> Waiting {
    Waiting {
        number,
        title: format!("issue {number}"),
        url: format!("https://github.com/o/r/issues/{number}"),
        open: true,
        marks: Vec::new(),
        edited: NEVER_EDITED.to_owned(),
    }
}

fn shown(d: &Digest) -> Vec<(ApprovalsKind, u64)> {
    d.rows.iter().map(|r| (r.kind, r.number)).collect()
}

#[test]
fn ten_waiting_issues_give_one_digest_of_five_in_queue_order() {
    let order = [17, 3, 42, 8, 11, 5, 29, 30, 31, 2];
    let list: Vec<Waiting> = order.iter().map(|&n| w(n)).collect();
    let d = digest(&list, &[], &BTreeMap::new());
    assert_eq!(SHOWN_MAX, 5);
    assert_eq!(
        shown(&d),
        [17, 3, 42, 8, 11]
            .map(|n| (ApprovalsKind::Approve, n))
            .to_vec()
    );
    assert_eq!(d.waiting, 10);
    assert_eq!(
        d.lines(),
        vec![
            "approve #17 https://github.com/o/r/issues/17 issue 17",
            "approve #3 https://github.com/o/r/issues/3 issue 3",
            "approve #42 https://github.com/o/r/issues/42 issue 42",
            "approve #8 https://github.com/o/r/issues/8 issue 8",
            "approve #11 https://github.com/o/r/issues/11 issue 11",
            "waiting 10 shown 5",
        ]
    );
}

#[test]
fn an_issue_the_owner_approved_or_closed_is_not_asked_again() {
    let mut ready = w(3);
    ready.marks = vec![Mark::Act(Act::Approve)];
    let mut refine = w(4);
    refine.marks = vec![Mark::Act(Act::Refine)];
    let mut closed = w(5);
    closed.open = false;
    let asked = BTreeMap::from([(3, NEVER_EDITED.to_owned())]);
    let d = digest(&[w(1), ready, refine, closed, w(6)], &[], &asked);
    // A refine is no approval, so #4 is asked.
    assert_eq!(
        shown(&d),
        [1, 4, 6].map(|n| (ApprovalsKind::Approve, n)).to_vec()
    );
    assert_eq!(d.waiting, 3);
    // Approved, it leaves the record too.
    assert!(!d.record.contains_key(&3));
}

#[test]
fn a_body_changed_since_the_ask_gets_no_approval_wording() {
    let mut edited = w(2);
    edited.edited = "2026-11-06T10:00:00Z".into();
    let asked = BTreeMap::from([(1, NEVER_EDITED.to_owned()), (2, NEVER_EDITED.to_owned())]);
    let d = digest(&[w(1), edited.clone()], &[], &asked);
    assert_eq!(
        shown(&d),
        vec![(ApprovalsKind::Approve, 1), (ApprovalsKind::Changed, 2)]
    );
    assert_eq!(
        d.lines()[1],
        "changed #2 https://github.com/o/r/issues/2 issue 2"
    );
    // The record now holds the body it showed, so once read again the next
    // digest asks for it as it is.
    let next = digest(&[w(1), edited], &[], &d.record);
    assert_eq!(
        shown(&next),
        vec![(ApprovalsKind::Approve, 1), (ApprovalsKind::Approve, 2)]
    );
}

#[test]
fn an_issue_first_listed_is_asked_whatever_its_edits() {
    let mut edited = w(9);
    edited.edited = "2026-11-01T00:00:00Z".into();
    let d = digest(&[edited], &[], &BTreeMap::new());
    assert_eq!(shown(&d), vec![(ApprovalsKind::Approve, 9)]);
}

#[test]
fn an_issue_past_the_five_keeps_the_body_it_was_asked_with() {
    let asked = BTreeMap::from([(7, NEVER_EDITED.to_owned()), (40, NEVER_EDITED.to_owned())]);
    let mut seventh = w(7);
    seventh.edited = "2026-11-06T10:00:00Z".into();
    let list: Vec<Waiting> = vec![w(1), w(2), w(3), w(4), w(5), seventh.clone()];
    let d = digest(&list, &[40, 41], &asked);
    assert_eq!(d.rows.len(), 5);
    assert_eq!(d.waiting, 8);
    assert_eq!(d.record.get(&7).map(String::as_str), Some(NEVER_EDITED));
    assert_eq!(d.record.get(&40).map(String::as_str), Some(NEVER_EDITED));
    assert!(!d.record.contains_key(&41));
    // When it comes up, the edit made while it waited is seen.
    let later = digest(&[seventh], &[], &d.record);
    assert_eq!(shown(&later), vec![(ApprovalsKind::Changed, 7)]);
}

#[test]
fn nothing_waiting_is_an_empty_digest_with_its_count() {
    let d = digest(&[], &[], &BTreeMap::new());
    assert_eq!(d.lines(), vec!["waiting 0 shown 0"]);
    assert_eq!(d.record_text(), "");
}

#[test]
fn a_title_is_one_line() {
    let mut i = w(1);
    i.title = "two\nlines  here".into();
    let d = digest(&[i], &[], &BTreeMap::new());
    assert_eq!(
        d.lines()[0],
        "approve #1 https://github.com/o/r/issues/1 two lines here"
    );
}

#[test]
fn the_record_reads_back_what_it_wrote_and_refuses_a_bad_line() {
    let mut edited = w(2);
    edited.edited = "2026-11-06T10:00:00Z".into();
    let d = digest(&[w(1), edited], &[], &BTreeMap::new());
    assert_eq!(d.record_text(), "1 -\n2 2026-11-06T10:00:00Z\n");
    assert_eq!(parse_record(&d.record_text()).unwrap(), d.record);
    assert_eq!(parse_record("").unwrap(), BTreeMap::new());
    for bad in ["1", "x -", "0 -", "1 - extra", "1  -", "1 -\n1 -"] {
        assert!(parse_record(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn at_most_read_max_are_read_and_the_rest_are_counted() {
    let all: Vec<u64> = (1..=40).collect();
    let (read, rest) = split(&all);
    assert_eq!(read.len(), READ_MAX);
    assert_eq!(rest.len(), 40 - READ_MAX);
}

// `approvals::read` on tehas's fake site, as the operator.

// 2026-11-06T10:00:00Z
const EDITED: i64 = 1_793_959_200;

/// acme/web: #4 open, never edited; #3 closed and approved, its body
/// edited at [`EDITED`]; #6 open, with a `tehas:refine`.
fn world() -> World {
    let w = World::new()
        .named("acme/web")
        .ticket(4, |t| t.title("four"))
        .ticket(3, |t| {
            t.title("three")
                .mark(Mark::Act(Act::Approve))
                .closed(tehas_ports::CloseReason::Done)
        })
        .ticket(6, |t| t.title("six").mark(Mark::Act(Act::Refine)));
    w.set_now(At::new(EDITED));
    w.edit_elsewhere(&w.key(3), "A new body.", "alice");
    w
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

#[tokio::test(flavor = "current_thread")]
async fn read_is_in_queue_order_with_each_issue_as_it_is_now() {
    let got = approvals_read(&site(&world()), &Said::default(), &[4, 3, 6])
        .await
        .unwrap();
    assert_eq!(got.iter().map(|w| w.number).collect::<Vec<_>>(), [4, 3, 6]);
    assert_eq!(got[0].title, "four");
    assert!(got[0].open);
    assert_eq!(got[0].edited, NEVER_EDITED);
    assert!(got[0].marks.is_empty());
    assert!(got[0].url.ends_with("/4"), "{}", got[0].url);
    assert!(!got[1].open);
    assert_eq!(got[1].edited, "2026-11-06T10:00:00Z");
    assert_eq!(got[1].marks, [Mark::Act(Act::Approve)]);
    assert_eq!(got[2].marks, [Mark::Act(Act::Refine)]);
    // Closed and approved, #3 is not asked.
    let d = digest(&got, &[], &BTreeMap::new());
    assert_eq!(shown(&d), [4, 6].map(|n| (ApprovalsKind::Approve, n)));
}

#[tokio::test(flavor = "current_thread")]
async fn a_missing_issue_fails_the_read() {
    let got = approvals_read(&site(&world()), &Said::default(), &[4, 5]).await;
    assert!(got.unwrap_err().contains("5"));
}

/// A read the budget or the clock stopped fails closed: an issue left out
/// would move every issue after it up the digest on a guess.
#[tokio::test(flavor = "current_thread")]
async fn a_read_that_fails_fails_closed() {
    let w = world();
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(EDITED + 3_600),
    };
    for (op, fault) in [
        (Op::Blueprints(BlueprintsOp::Several), spent),
        (Op::Tickets(TicketsOp::Several), Fault::Timeout),
    ] {
        let s: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(op, fault));
        let got = approvals_read(&s, &Said::default(), &[4]).await;
        assert!(got.is_err(), "{op:?}: {got:?}");
    }
}

/// A take of the reports that fails is said, once for each port, and the
/// read beside it stands: what a pass did is never told as undone because
/// its log line could not be had.
#[tokio::test(flavor = "current_thread")]
async fn a_take_of_the_reports_that_fails_is_said_and_the_read_stands() {
    let s: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&world())).on_take_reports(Fault::Unreachable));
    let said = Said::default();
    let got = approvals_read(&s, &said, &[4]).await.unwrap();
    assert_eq!(got[0].title, "four");
    let lines = said.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("the blueprints: "), "{lines:?}");
    assert!(lines[1].starts_with("the tickets: "), "{lines:?}");
    assert!(lines.iter().all(|l| l.ends_with("(1 calls)")), "{lines:?}");
}

/// The verb over the fake site: #7 first, as the queue's priority puts
/// it before the loose issues; #6 left out, as it can start; #5 left out,
/// as GitHub shows it carries tehas:ready by now. #7 is changed since the
/// record's ask, and the record is what to write, each issue as it is now.
#[test]
fn the_verb_lists_in_queue_order_and_keeps_its_record() {
    let w = world()
        .ticket(7, |t| t.title("seven"))
        .ticket(5, |t| t.title("five").mark(Mark::Act(Act::Approve)))
        .ticket(8, |t| t.title("eight"));
    w.edit_elsewhere(&w.key(7), "A newer body.", "alice");
    let item =
        |n: u64, state: &str| json!({"issue": n, "title": format!("issue {n}"), "state": state});
    let queue = json!({
        "order": {"priority": [{"issue": 7}], "epics": [], "loose": [5, 6, 7, 8]},
        "view": {"epics": {}, "loose": {
            "5": item(5, "NeedsApproval"), "6": item(6, "CanStart"),
            "7": item(7, "NeedsApproval"), "8": item(8, "NeedsApproval")}}
    })
    .to_string();
    let asked = std::cell::RefCell::new(Vec::new());
    let read = |numbers: &[u64]| {
        asked.borrow_mut().push(numbers.to_vec());
        let rt = millwright::site_runtime()?;
        rt.block_on(approvals_read(&site(&w), &Said::default(), numbers))
    };
    let done = verb("7 -\n", &queue, read).unwrap();
    assert_eq!(*asked.borrow(), [vec![7, 5, 8]], "one read, in queue order");
    let url = |n: u64| format!("https://fake.test/acme/web/b/{n}");
    assert_eq!(
        done.lines,
        [
            format!("changed #7 {} seven", url(7)),
            format!("approve #8 {} eight", url(8)),
            "waiting 2 shown 2".to_owned(),
        ]
    );
    assert_eq!(done.record, "7 2026-11-06T10:00:00Z\n8 -\n");
    // The same queue against that record: #7 is asked with its body now,
    // so it is an approval, and the record holds.
    let again = verb(&done.record, &queue, |numbers| {
        let rt = millwright::site_runtime()?;
        rt.block_on(approvals_read(&site(&w), &Said::default(), numbers))
    })
    .unwrap();
    assert_eq!(again.lines[0], format!("approve #7 {} seven", url(7)));
    assert_eq!(again.record, done.record);
    // A record that does not read stops it before anything is read.
    let got = verb("not a record\n", &queue, |_| panic!("read"));
    assert!(matches!(got, Err(Stop::Record(_))), "{got:?}");
}

// The verb, which fails closed before GitHub is read, or exits 2 when it
// cannot be.

fn run(dir: &TestDir, stdin: &str) -> Output {
    let mut child = unreached::command(dir)
        .args(["approvals", "--repo", "o/r", "--record"])
        .arg(dir.join("mw/record"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The verb may exit before it reads stdin, as it does when it fails
    // closed, so a broken pipe here is not the test's failure.
    match child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => panic!("stdin: {e}"),
        _ => {}
    }
    child.wait_with_output().unwrap()
}

#[test]
fn the_verb_fails_closed() {
    let item = json!({"issue": 5, "title": "issue 5", "state": "NeedsApproval"});
    let queue = json!({
        "order": {"priority": [], "epics": [], "loose": [5]},
        "view": {"epics": {}, "loose": {"5": item}}
    });
    // GitHub not read: exit 2, nothing printed, no record written.
    let dir = unreached::dir("industry-millwright-approvals-unread");
    let o = run(&dir, &queue.to_string());
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(o.stdout.is_empty());
    assert!(!dir.join("mw/record").exists());
    // The queue before the workshop's first read: exit 3.
    let o = run(
        &dir,
        r#"{"order": {"priority": [], "epics": [], "loose": []}, "view": null}"#,
    );
    assert_eq!(o.status.code(), Some(3));
    let o = run(&dir, "");
    assert_eq!(o.status.code(), Some(3));
    // A record that does not read: exit 78 before anything is read.
    std::fs::create_dir_all(dir.join("mw")).unwrap();
    std::fs::write(dir.join("mw/record"), "not a record\n").unwrap();
    let o = run(&dir, &queue.to_string());
    assert_eq!(o.status.code(), Some(78));
    assert!(o.stdout.is_empty());
}

/// Nothing waits: the digest is empty and GitHub is never asked, so it
/// is written even with no GitHub to reach.
#[test]
fn nothing_waiting_reads_nothing_and_keeps_an_empty_record() {
    let queue = json!({
        "order": {"priority": [], "epics": [], "loose": [6]},
        "view": {"epics": {}, "loose": {"6": {"issue": 6, "title": "six", "state": "CanStart"}}}
    });
    let dir = unreached::dir("industry-millwright-approvals-none");
    let o = run(&dir, &queue.to_string());
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "waiting 0 shown 0\n");
    assert_eq!(std::fs::read_to_string(dir.join("mw/record")).unwrap(), "");
}
