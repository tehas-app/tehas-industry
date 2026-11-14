//! A run against a GitHub and a model of the test's own: what it reads,
//! what it asks and what it writes.

use std::cell::RefCell;
use std::collections::BTreeMap;

use millwright::facts::{self, Comment, Event, EventKind, Factory, Issue, StartBy};
use millwright::github::GitHub;
use millwright::run;
use millwright::tickets::{Index, Ticket, TicketComment};
use model_client::{Prompt, Reply};
use serde_json::Value;

const SIG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
struct Hub {
    issues: RefCell<BTreeMap<u64, Issue>>,
    /// Issues that change after their first read.
    moving: Vec<u64>,
    reads: RefCell<BTreeMap<u64, u32>>,
    writes: RefCell<Vec<String>>,
    tickets: Vec<Ticket>,
    comments: Vec<TicketComment>,
}

impl GitHub for Hub {
    fn login(&self) -> Result<String, String> {
        Ok("acme-millwright".into())
    }
    fn parked(&self, _repo: &str) -> Result<Vec<u64>, String> {
        Ok(self.issues.borrow().keys().copied().collect())
    }
    fn issue(&self, _repo: &str, number: u64) -> Result<Issue, String> {
        let mut reads = self.reads.borrow_mut();
        let n = reads.entry(number).or_default();
        *n += 1;
        let mut i = self.issues.borrow()[&number].clone();
        if *n > 1 && self.moving.contains(&number) {
            i.labels.push("tehas:ready".into());
        }
        Ok(i)
    }
    fn can_write(&self, _repo: &str, login: &str) -> bool {
        login == "carol"
    }
    fn tickets(&self, _repo: &str, since: Option<&str>) -> Result<Vec<Ticket>, String> {
        Ok(self
            .tickets
            .iter()
            .filter(|t| since.is_none_or(|s| t.updated_at.as_str() >= s))
            .cloned()
            .collect())
    }
    fn comments(&self, _repo: &str, since: Option<&str>) -> Result<Vec<TicketComment>, String> {
        Ok(self
            .comments
            .iter()
            .filter(|c| since.is_none_or(|s| c.updated_at.as_str() >= s))
            .cloned()
            .collect())
    }
    fn comment(&self, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.writes
            .borrow_mut()
            .push(format!("comment {repo}#{number}\n{body}"));
        Ok(())
    }
    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        self.writes
            .borrow_mut()
            .push(format!("label {repo}#{number} {label}"));
        Ok(())
    }
    fn make_label(&self, repo: &str, label: &str, _color: &str, _description: &str) {
        self.writes
            .borrow_mut()
            .push(format!("make {repo} {label}"));
    }
}

struct Canned {
    answer: String,
    asked: RefCell<Vec<String>>,
}

impl Prompt for Canned {
    fn name(&self) -> &str {
        "test-model"
    }
    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, String> {
        assert!(schema.is_none(), "millwright's answer is free text");
        self.asked.borrow_mut().push(ask.to_owned());
        Ok(Reply {
            text: self.answer.clone(),
            tokens: 0,
        })
    }
}

fn canned(answer: &str) -> Canned {
    Canned {
        answer: answer.into(),
        asked: RefCell::new(Vec::new()),
    }
}

fn factory() -> Factory {
    Factory {
        project: "acme-web".into(),
        repo: "acme/web".into(),
        bot: "acme-bot".into(),
        me: "acme-millwright".into(),
        allowed: vec!["alice".into()],
        control: 1,
        max_starts: 2,
        gives_files: true,
        start_by: StartBy::Label,
    }
}

fn parked(number: u64, with_marker: bool) -> Issue {
    let body = if with_marker {
        format!(
            "Parked.\n<!-- tehas:park issue={number} step=gate kind=test provider=0 sig={SIG} -->"
        )
    } else {
        "Parked, the old way.".to_owned()
    };
    Issue {
        number,
        open: true,
        title: "Export the table as CSV".into(),
        body: "Add an export.".into(),
        labels: vec![facts::PARKED.into()],
        edited_at: None,
        events: vec![Event {
            kind: EventKind::Labeled(facts::READY.into()),
            actor: "alice".into(),
            at: "2026-10-20T10:00:00Z".into(),
        }],
        comments: vec![Comment {
            id: number * 10,
            author: "acme-bot".into(),
            at: "2026-10-20T10:10:00Z".into(),
            edited_at: None,
            editor: None,
            body,
        }],
    }
}

fn hub(issues: Vec<Issue>) -> Hub {
    let closed = Ticket {
        number: 3,
        pull: false,
        title: "Export the report as CSV".into(),
        body: "An export.".into(),
        state: "closed".into(),
        state_reason: Some("completed".into()),
        merged: false,
        labels: vec!["tehas:shipped".into()],
        created_at: "2026-10-01T00:00:00Z".into(),
        updated_at: "2026-10-02T00:00:00Z".into(),
        closed_at: Some("2026-10-02T00:00:00Z".into()),
    };
    Hub {
        issues: RefCell::new(issues.into_iter().map(|i| (i.number, i)).collect()),
        tickets: vec![closed],
        comments: vec![TicketComment {
            number: 3,
            id: 31,
            author: "alice".into(),
            created_at: "2026-10-01T12:00:00Z".into(),
            updated_at: "2026-10-01T12:00:00Z".into(),
            body: "The gate was flaky; retry it.".into(),
        }],
        ..Hub::default()
    }
}

fn synced(h: &Hub) -> Index {
    let mut index = Index::memory();
    let (t, c) = run::sync(h, &mut index, "acme-web", "acme/web").unwrap();
    assert_eq!((t, c), (1, 1));
    // A second sync from the cursor finds the same rows again, and writes
    // nothing new.
    run::sync(h, &mut index, "acme-web", "acme/web").unwrap();
    index
}

#[tokio::test(flavor = "current_thread")]
async fn a_retry_is_commented_with_the_marker_then_labelled() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(
        "Here it is:\n```json\n{\"decisions\": [{\"issue\": 7, \"action\": \"retry\", \"why\": \"The gate was flaky before.\", \"precedent\": [{\"issue\": 3, \"comment\": 31}]}]}\n```",
    );
    let report = run::run(&h, &model, &index, &factory(), &run::NoHostStart)
        .await
        .unwrap();

    let asked = model.asked.borrow();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("\"number\": 7"));
    assert!(
        asked[0].contains("The gate was flaky; retry it."),
        "precedent reaches the model"
    );

    let writes = h.writes.borrow();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(
        writes[0]
            .starts_with("comment acme/web#7\n<!-- tehas:millwright issue=7 action=retry -->\n")
    );
    assert!(writes[0].contains("`test-model`"));
    assert_eq!(writes[1], "label acme/web#7 tehas:ready");
    assert_eq!(
        report.line("acme-web"),
        "acme-web: waiting=1 read=1 given=1 invalid=0 demoted=0 over=0 retry=1 change=0 person=0 ask=0 issues=#7"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_decision_on_an_issue_that_changed_meanwhile_is_left() {
    let mut h = hub(vec![parked(7, true)]);
    h.moving = vec![7];
    let index = synced(&h);
    let model = canned(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "x", "precedent": [{"issue": 3}]}]}"#,
    );
    let report = run::run(&h, &model, &index, &factory(), &run::NoHostStart)
        .await
        .unwrap();
    assert!(h.writes.borrow().is_empty());
    assert_eq!(report.changed, [7]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_park_without_a_marker_is_asked_about_without_the_model() {
    let h = hub(vec![parked(8, false)]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &run::NoHostStart)
        .await
        .unwrap();
    assert!(model.asked.borrow().is_empty());
    let writes = h.writes.borrow();
    assert_eq!(writes[0], "make acme/web tehas:millwright-escalated");
    assert!(
        writes[1].starts_with("comment acme/web#8\n<!-- tehas:millwright issue=8 action=ask -->\n")
    );
    assert!(writes[1].contains(facts::NO_PARK_QUESTION));
    assert_eq!(writes[2], "label acme/web#8 tehas:millwright-escalated");
    assert!(report.line("acme-web").contains("ask=1"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_model_answer_without_json_fails_the_run_and_writes_nothing() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned("I cannot decide.");
    let e = run::run(&h, &model, &index, &factory(), &run::NoHostStart)
        .await
        .unwrap_err();
    assert!(e.contains("no JSON object"), "{e}");
    assert!(h.writes.borrow().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_to_decide_asks_no_model() {
    let mut i = parked(7, true);
    i.labels.push("tehas:running".into());
    let h = hub(vec![i]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &run::NoHostStart)
        .await
        .unwrap();
    assert!(model.asked.borrow().is_empty());
    assert!(report.line("acme-web").ends_with(" busy=1"));
}

/// Records each host start it is asked for, and answers with `fails`.
#[derive(Default)]
struct Host {
    asked: RefCell<Vec<(String, u64)>>,
    fails: Option<String>,
}

impl run::HostStart for Host {
    async fn start(&self, project: &str, issue: u64) -> Result<(), String> {
        self.asked.borrow_mut().push((project.to_owned(), issue));
        self.fails.clone().map_or(Ok(()), Err)
    }
}

fn by_host() -> Factory {
    Factory {
        start_by: StartBy::Host,
        ..factory()
    }
}

const RETRY: &str = r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Flaky.", "precedent": [{"issue": 3, "comment": 31}]}]}"#;

/// Where the factory has `host-start`, the retry is the factory's own
/// `tehas start`, and millwright applies no label.
#[tokio::test(flavor = "current_thread")]
async fn a_retry_at_a_factory_with_host_start_is_started_from_the_host() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host::default();
    let report = run::run(&h, &model, &index, &by_host(), &host)
        .await
        .unwrap();

    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let writes = h.writes.borrow();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(
        writes[0]
            .starts_with("comment acme/web#7\n<!-- tehas:millwright issue=7 action=retry -->\n")
    );
    assert!(writes[0].contains("`tehas start`"), "{}", writes[0]);
    assert!(!writes[0].contains("grant"), "{}", writes[0]);
    assert!(report.line("acme-web").contains("retry=1"));
}

/// A host start that fails fails the run; the decision's comment is there,
/// so the next run reads the issue as decided and starts nothing more.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_host_start_fails_the_run_and_labels_nothing() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host {
        fails: Some("tehas start 7: exit 1".into()),
        ..Host::default()
    };
    let e = run::run(&h, &model, &index, &by_host(), &host)
        .await
        .unwrap_err();
    assert!(e.contains("tehas start 7"), "{e}");
    assert!(!h.writes.borrow().iter().any(|w| w.starts_with("label ")));
}

/// A person's decision is a label at either kind of factory: a host start
/// is only ever a start.
#[tokio::test(flavor = "current_thread")]
async fn an_escalation_at_a_factory_with_host_start_is_a_label() {
    let h = hub(vec![parked(8, false)]);
    let index = synced(&h);
    let model = canned("not called");
    let host = Host::default();
    run::run(&h, &model, &index, &by_host(), &host)
        .await
        .unwrap();
    assert!(host.asked.borrow().is_empty());
    let writes = h.writes.borrow();
    assert_eq!(writes[2], "label acme/web#8 tehas:millwright-escalated");
}

/// A run with no host start at a factory that starts on a label asks the
/// host nothing.
#[tokio::test(flavor = "current_thread")]
async fn a_retry_at_a_factory_without_host_start_asks_no_host() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host::default();
    run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap();
    assert!(host.asked.borrow().is_empty());
    assert_eq!(h.writes.borrow()[1], "label acme/web#7 tehas:ready");
}
