use crate::github_reach;

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Output, Stdio};

use millwright::approvals::{
    Digest, Kind, NEVER_EDITED, READ_MAX, SHOWN_MAX, Waiting, digest, parse_record, query, split,
    waiting,
};
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::Fake;

fn w(number: u64) -> Waiting {
    Waiting {
        number,
        title: format!("issue {number}"),
        url: format!("https://github.com/o/r/issues/{number}"),
        open: true,
        labels: Vec::new(),
        edited: NEVER_EDITED.to_owned(),
    }
}

fn shown(d: &Digest) -> Vec<(Kind, u64)> {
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
        [17, 3, 42, 8, 11].map(|n| (Kind::Approve, n)).to_vec()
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
    ready.labels = vec!["tehas:ready".into()];
    let mut refine = w(4);
    refine.labels = vec!["tehas:refine".into()];
    let mut closed = w(5);
    closed.open = false;
    let asked = BTreeMap::from([(3, NEVER_EDITED.to_owned())]);
    let d = digest(&[w(1), ready, refine, closed, w(6)], &[], &asked);
    assert_eq!(shown(&d), vec![(Kind::Approve, 1), (Kind::Approve, 6)]);
    assert_eq!(d.waiting, 2);
    // Approved, it leaves the record too.
    assert!(!d.record.contains_key(&3));
}

#[test]
fn a_body_changed_since_the_ask_gets_no_approval_wording() {
    let mut edited = w(2);
    edited.edited = "2026-11-06T10:00:00Z".into();
    let asked = BTreeMap::from([(1, NEVER_EDITED.to_owned()), (2, NEVER_EDITED.to_owned())]);
    let d = digest(&[w(1), edited.clone()], &[], &asked);
    assert_eq!(shown(&d), vec![(Kind::Approve, 1), (Kind::Changed, 2)]);
    assert_eq!(
        d.lines()[1],
        "changed #2 https://github.com/o/r/issues/2 issue 2"
    );
    // The record now holds the body it showed, so once read again the next
    // digest asks for it as it is.
    let next = digest(&[w(1), edited], &[], &d.record);
    assert_eq!(shown(&next), vec![(Kind::Approve, 1), (Kind::Approve, 2)]);
}

#[test]
fn an_issue_first_listed_is_asked_whatever_its_edits() {
    let mut edited = w(9);
    edited.edited = "2026-11-01T00:00:00Z".into();
    let d = digest(&[edited], &[], &BTreeMap::new());
    assert_eq!(shown(&d), vec![(Kind::Approve, 9)]);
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
    assert_eq!(shown(&later), vec![(Kind::Changed, 7)]);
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
    let q = query(&[3, 4]);
    assert!(q.contains("i3: issue(number: 3)"));
    assert!(q.contains("i4: issue(number: 4)"));
    assert!(q.contains("lastEditedAt"));
}

#[test]
fn github_s_answer_reads_in_queue_order_and_a_missing_issue_is_an_error() {
    let answer = json!({"data": {"repository": {
        "i4": {"number": 4, "title": "four", "url": "https://github.com/o/r/issues/4",
               "state": "OPEN", "lastEditedAt": null, "labels": {"nodes": []}},
        "i3": {"number": 3, "title": "three", "url": "https://github.com/o/r/issues/3",
               "state": "CLOSED", "lastEditedAt": "2026-11-06T10:00:00Z",
               "labels": {"nodes": [{"name": "tehas:ready"}]}}
    }}});
    let got = waiting(&answer, &[4, 3]).unwrap();
    assert_eq!(got[0].number, 4);
    assert_eq!(got[0].edited, NEVER_EDITED);
    assert!(got[0].open);
    assert_eq!(got[1].edited, "2026-11-06T10:00:00Z");
    assert!(!got[1].open);
    assert_eq!(got[1].labels, vec!["tehas:ready"]);
    assert!(waiting(&answer, &[4, 5]).is_err());
    let no_labels =
        json!({"data": {"repository": {"i4": {"number": 4, "url": "u", "state": "OPEN"}}}});
    assert!(waiting(&no_labels, &[4]).is_err());
}

// The verb, against a fake GitHub that answers GraphQL from a value.

struct Stub {
    dir: TestDir,
    fake: Fake,
}

impl std::ops::Deref for Stub {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.dir
    }
}

fn stub(name: &str, answer: Option<&Value>) -> Stub {
    let answer = answer.cloned();
    Stub {
        dir: github_reach::dir(&format!("industry-millwright-approvals-{name}")),
        fake: github_reach::start(move |_| github_reach::graphql(answer.as_ref())),
    }
}

fn run(dir: &Stub, stdin: &str) -> Output {
    let mut child = github_reach::reach(
        &mut std::process::Command::new(env!("CARGO_BIN_EXE_industry-millwright")),
        &dir.dir,
        &dir.fake,
    )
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

fn item(n: u64, state: &str) -> Value {
    json!({"issue": n, "title": format!("issue {n}"), "state": state})
}

fn node(n: u64, labels: &[&str]) -> Value {
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    json!({"number": n, "title": format!("issue {n}"),
           "url": format!("https://github.com/o/r/issues/{n}"),
           "state": "OPEN", "lastEditedAt": null, "labels": {"nodes": labels}})
}

#[test]
fn the_verb_lists_in_queue_order_and_keeps_its_record() {
    let queue = json!({
        "order": {"priority": [{"issue": 7}], "epics": [], "loose": [5, 6, 7, 8]},
        "view": {"epics": {}, "loose": {
            "5": item(5, "NeedsApproval"), "6": item(6, "CanStart"),
            "7": item(7, "NeedsApproval"), "8": item(8, "NeedsApproval")}},
        "next": [], "paused": null, "generatedAt": null, "age": null
    });
    let answer = json!({"data": {"repository": {
        "i7": node(7, &[]), "i5": node(5, &["tehas:ready"]), "i8": node(8, &[])}}});
    let dir = stub("order", Some(&answer));
    let o = run(&dir, &queue.to_string());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "approve #7 https://github.com/o/r/issues/7 issue 7\n\
         approve #8 https://github.com/o/r/issues/8 issue 8\n\
         waiting 2 shown 2\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("mw/record")).unwrap(),
        "7 -\n8 -\n"
    );
}

#[test]
fn the_verb_fails_closed() {
    let queue = json!({
        "order": {"priority": [], "epics": [], "loose": [5]},
        "view": {"epics": {}, "loose": {"5": item(5, "NeedsApproval")}}
    });
    // GitHub not read: exit 2, nothing printed, no record written.
    let dir = stub("nogh", None);
    let o = run(&dir, &queue.to_string());
    assert_eq!(o.status.code(), Some(2));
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
