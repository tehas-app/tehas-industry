//! A run against a GitHub and a model of the test's own: what it reads,
//! what it asks and what it writes.

use std::cell::RefCell;
use std::collections::BTreeMap;

use millwright::check::{Decision, Precedent};
use millwright::comment;
use millwright::facts::{self, Comment, Event, EventKind, Factory, Issue};
use millwright::github::GitHub;
use millwright::marker::Action;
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
    /// Who approved every issue, as read after its first read.
    approver_later: Option<String>,
    reads: RefCell<BTreeMap<u64, u32>>,
    writes: RefCell<Vec<String>>,
    tickets: Vec<Ticket>,
    comments: Vec<TicketComment>,
    /// The logins whose write access was asked.
    asked_write: RefCell<Vec<String>>,
    /// What a permission read answers instead of a yes or no.
    write_check_fails: Option<String>,
    /// What making a label answers instead of making it.
    make_label_fails: Option<String>,
    /// What taking a label off answers instead of taking it off.
    remove_label_fails: Option<String>,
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
        if let Some(who) = self.approver_later.as_ref().filter(|_| *n > 1) {
            for e in &mut i.events {
                e.actor = who.clone();
            }
        }
        Ok(i)
    }
    fn can_write(&self, _repo: &str, login: &str) -> Result<bool, String> {
        self.asked_write.borrow_mut().push(login.to_owned());
        match &self.write_check_fails {
            Some(e) => Err(e.clone()),
            None => Ok(login == "carol" || login == "dave"),
        }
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
    fn remove_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        if let Some(e) = &self.remove_label_fails {
            return Err(e.clone());
        }
        self.writes
            .borrow_mut()
            .push(format!("remove {repo}#{number} {label}"));
        Ok(())
    }
    fn make_label(
        &self,
        repo: &str,
        label: &str,
        _color: &str,
        _description: &str,
    ) -> Result<(), String> {
        if let Some(e) = &self.make_label_fails {
            return Err(e.clone());
        }
        self.writes
            .borrow_mut()
            .push(format!("make {repo} {label}"));
        Ok(())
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
        // dave can write to the repository but is not on the list.
        allowed: vec!["alice".into(), "carol".into()],
        control: 1,
        max_starts: 2,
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

/// Every start is the factory's own `tehas start`, carrying out the
/// approval of the person who applied `tehas:ready`: the comment names
/// alice, and millwright applies no label.
#[tokio::test(flavor = "current_thread")]
async fn a_retry_is_commented_with_the_marker_then_started_from_the_host() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(
        "Here it is:\n```json\n{\"decisions\": [{\"issue\": 7, \"action\": \"retry\", \"why\": \"The gate was flaky before.\", \"precedent\": [{\"issue\": 3, \"comment\": 31}]}]}\n```",
    );
    let host = Host::default();
    let report = run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap();

    let asked = model.asked.borrow();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("\"number\": 7"));
    assert!(
        asked[0].contains("The gate was flaky; retry it."),
        "precedent reaches the model"
    );

    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let writes = h.writes.borrow();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(
        writes[0]
            .starts_with("comment acme/web#7\n<!-- tehas:millwright issue=7 action=retry -->\n")
    );
    assert!(writes[0].contains("`test-model`"));
    assert!(writes[0].contains("`tehas start`"), "{}", writes[0]);
    assert!(
        writes[0].contains("for `alice`'s approval"),
        "{}",
        writes[0]
    );
    assert!(!writes[0].contains("grant"), "{}", writes[0]);
    assert_eq!(
        report.line("acme-web"),
        "acme-web: waiting=1 read=1 given=1 invalid=0 demoted=0 over=0 retry=1 person=0 ask=0 issues=#7"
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
    let report = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    assert!(h.writes.borrow().is_empty());
    assert_eq!(report.changed, [7]);
}

/// A start carries out one person's approval. When the approval reads as
/// another person's by the time millwright would start, the issue is left
/// for the next run: nothing is started on an approval the model never read.
#[tokio::test(flavor = "current_thread")]
async fn a_decision_whose_approver_changed_meanwhile_is_left() {
    let mut h = hub(vec![parked(7, true)]);
    h.approver_later = Some("carol".into());
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host::default();
    let report = run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap();
    assert!(host.asked.borrow().is_empty());
    assert!(h.writes.borrow().is_empty());
    assert_eq!(report.changed, [7]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_park_without_a_marker_is_asked_about_without_the_model() {
    let h = hub(vec![parked(8, false)]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    assert!(model.asked.borrow().is_empty());
    let writes = h.writes.borrow();
    assert_eq!(writes[0], "make acme/web tehas:millwright-escalated");
    assert!(
        writes[1].starts_with("comment acme/web#8\n<!-- tehas:millwright issue=8 action=ask -->\n")
    );
    assert!(writes[1].contains(facts::NO_PARK_QUESTION));
    assert!(writes[1].ends_with("\n<!-- tehas:millwright asked=no-park -->"));
    assert_eq!(writes[2], "label acme/web#8 tehas:millwright-escalated");
    assert!(report.line("acme-web").contains("ask=1"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_model_answer_without_json_fails_the_run_and_writes_nothing() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned("I cannot decide.");
    let e = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap_err();
    assert!(e.contains("no JSON object"), "{e}");
    assert!(h.writes.borrow().is_empty());
}

/// A precedent the index cannot look up is no answer from it, so the retry
/// is not left to a person as one that "named no past ticket": the run
/// stops and says why, and writes nothing (tehas-industry#1130). An issue
/// past what SQLite keeps is one such failure of `Index::holds`.
#[tokio::test(flavor = "current_thread")]
async fn an_index_that_cannot_answer_fails_the_run_and_writes_nothing() {
    let h = hub(vec![parked(7, true)]);
    let index = synced(&h);
    let model = canned(&format!(
        r#"{{"decisions": [{{"issue": 7, "action": "retry", "why": "x", "precedent": [{{"issue": {}}}]}}]}}"#,
        u64::MAX
    ));
    let e = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap_err();
    assert!(
        e.starts_with("the ticket index could not say what it holds: "),
        "{e}"
    );
    assert!(h.writes.borrow().is_empty(), "{:?}", h.writes.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_to_decide_asks_no_model() {
    let mut i = parked(7, true);
    i.labels.push("tehas:running".into());
    let h = hub(vec![i]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    assert!(model.asked.borrow().is_empty());
    assert!(report.line("acme-web").ends_with(" busy=1"));
}

/// For a run that starts nothing: every start it asks for fails.
struct NoHostStart;

impl run::HostStart for NoHostStart {
    async fn start(&self, project: &str, issue: u64) -> Result<(), String> {
        Err(format!(
            "{project}: #{issue}: this run starts nothing from the host"
        ))
    }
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

const RETRY: &str = r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Flaky.", "precedent": [{"issue": 3, "comment": 31}]}]}"#;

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
    let e = run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap_err();
    assert!(e.contains("tehas start 7"), "{e}");
    assert!(!h.writes.borrow().iter().any(|w| w.starts_with("label ")));
}

/// A person's decision is a label: a host start is only ever a start.
#[tokio::test(flavor = "current_thread")]
async fn an_escalation_is_a_label_and_starts_nothing() {
    let h = hub(vec![parked(8, false)]);
    let index = synced(&h);
    let model = canned("not called");
    let host = Host::default();
    run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap();
    assert!(host.asked.borrow().is_empty());
    let writes = h.writes.borrow();
    assert_eq!(writes[2], "label acme/web#8 tehas:millwright-escalated");
}

/// Issue 7, parked at :10, escalated by millwright's question at :12, and
/// `who` replied at :15.
fn asked_and_answered(who: &str) -> Issue {
    let mut i = parked(7, true);
    i.labels.push(facts::ESCALATED.into());
    let ask = Decision {
        issue: 7,
        action: Action::Ask,
        why: "Unclear.".into(),
        note: None,
        question: "Should the export include hidden columns?".into(),
        options: vec!["Yes, all columns.".into(), "No, visible ones only.".into()],
        precedent: vec![Precedent {
            issue: 3,
            comment: None,
        }],
        demoted: None,
        asked: None,
    };
    let said = |id: u64, author: &str, at: &str, body: String| Comment {
        id,
        author: author.into(),
        at: at.into(),
        edited_at: None,
        editor: None,
        body,
    };
    i.comments.push(said(
        71,
        "acme-millwright",
        "2026-10-20T10:12:00Z",
        comment::render(&ask, "acme/web", "m", "alice"),
    ));
    i.comments.push(said(
        72,
        who,
        "2026-10-20T10:15:00Z",
        "No, visible ones only.".into(),
    ));
    i
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_permission_read_fails_the_run_and_writes_nothing() {
    let mut h = hub(vec![asked_and_answered("carol"), parked(8, false)]);
    h.write_check_fails = Some("GitHub answered 403 to GET /x: API rate limit exceeded".into());
    let index = synced(&h);
    let model = canned(RETRY);
    let e = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap_err();
    assert_eq!(
        e,
        "acme/web#7: GitHub answered 403 to GET /x: API rate limit exceeded"
    );
    assert!(model.asked.borrow().is_empty());
    assert!(h.writes.borrow().is_empty(), "{:?}", h.writes.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn a_writer_check_that_says_no_is_not_an_error() {
    // alice is on the list, and GitHub says she cannot write.
    let h = hub(vec![asked_and_answered("alice")]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    assert_eq!(*h.asked_write.borrow(), ["alice"]);
    assert!(model.asked.borrow().is_empty());
    assert!(h.writes.borrow().is_empty());
    assert!(
        report.line("acme-web").ends_with(" waiting=1"),
        "{}",
        report.line("acme-web")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_writer_not_on_the_allowlist_does_not_answer() {
    let h = hub(vec![asked_and_answered("dave")]);
    let index = synced(&h);
    let model = canned("not called");
    let report = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    assert!(
        h.asked_write.borrow().is_empty(),
        "nobody on the list replied, so nothing is asked of GitHub"
    );
    assert!(h.writes.borrow().is_empty());
    assert!(report.line("acme-web").ends_with(" waiting=1"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_label_that_cannot_be_made_fails_the_run_before_any_comment() {
    let mut h = hub(vec![parked(8, false)]);
    h.make_label_fails = Some(
        "the label tehas:millwright-escalated of acme/web: GitHub answered 403 to POST /repos/acme/web/labels".into(),
    );
    let index = synced(&h);
    let model = canned("not called");
    let e = run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap_err();
    assert!(e.contains("tehas:millwright-escalated"), "{e}");
    assert!(h.writes.borrow().is_empty(), "{:?}", h.writes.borrow());
}

/// The hand-back the question's comment promises: a writer on the list
/// answers, millwright starts the issue again and takes its label off, with
/// the label left on the issue until then.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_takes_the_escalation_label_off_after_the_start() {
    let h = hub(vec![asked_and_answered("carol")]);
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host::default();
    let report = run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap();
    assert!(model.asked.borrow()[0].contains("\"by\": \"carol\""));
    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let writes = h.writes.borrow();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(
        writes[0]
            .starts_with("comment acme/web#7\n<!-- tehas:millwright issue=7 action=retry -->\n")
    );
    // carol answered, and the start is still alice's approval.
    assert!(
        writes[0].contains("for `alice`'s approval"),
        "{}",
        writes[0]
    );
    assert_eq!(writes[1], "remove acme/web#7 tehas:millwright-escalated");
    assert_eq!(report.done, [(7, Action::Retry)]);
}

/// A removal that fails fails the run, and says the decision is posted, so a
/// person reading the error knows the comment and the start are on the issue.
#[tokio::test(flavor = "current_thread")]
async fn a_label_that_cannot_be_taken_off_fails_the_run_after_the_start() {
    let mut h = hub(vec![asked_and_answered("carol")]);
    h.remove_label_fails = Some("GitHub answered 403 to DELETE /x: no".into());
    let index = synced(&h);
    let model = canned(RETRY);
    let host = Host::default();
    let e = run::run(&h, &model, &index, &factory(), &host)
        .await
        .unwrap_err();
    assert_eq!(host.asked.borrow().len(), 1);
    assert!(e.starts_with("acme/web#7: the decision is posted, but tehas:millwright-escalated could not be taken off"), "{e}");
    assert!(e.ends_with("GitHub answered 403 to DELETE /x: no"), "{e}");
    let writes = h.writes.borrow();
    assert_eq!(writes.len(), 1, "{writes:?}");
}

/// A decision that leaves the issue to a person keeps the label, so the
/// issue waits: taking it off would read as a hand-back.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_that_leaves_it_to_a_person_keeps_the_label() {
    let h = hub(vec![asked_and_answered("carol")]);
    let index = synced(&h);
    let model =
        canned(r#"{"decisions": [{"issue": 7, "action": "person", "why": "They want to look."}]}"#);
    run::run(&h, &model, &index, &factory(), &NoHostStart)
        .await
        .unwrap();
    let writes = h.writes.borrow();
    assert!(
        !writes.iter().any(|w| w.starts_with("remove ")),
        "{writes:?}"
    );
    assert_eq!(
        writes.last().unwrap(),
        "label acme/web#7 tehas:millwright-escalated"
    );
}

/// The factory's App posts as `<slug>[bot]` in REST and is configured so,
/// while the issue read gives `<slug>` and GitHub picks the case: its parks
/// are still its parks, and its comments are no answer.
#[tokio::test(flavor = "current_thread")]
async fn the_bot_is_known_by_either_spelling() {
    let mut i = asked_and_answered("carol");
    i.comments[0].author = "Acme-Bot".into();
    i.comments.insert(
        2,
        Comment {
            id: 73,
            author: "ACME-BOT".into(),
            at: "2026-10-20T10:14:00Z".into(),
            edited_at: None,
            editor: None,
            body: "No, visible ones only.".into(),
        },
    );
    let h = hub(vec![i]);
    let index = synced(&h);
    let model = canned(RETRY);
    let f = Factory {
        bot: "acme-bot[bot]".into(),
        me: "Acme-Millwright".into(),
        // A bot on the list, as where the bot is a person's own account.
        allowed: vec!["alice".into(), "carol".into(), "acme-bot".into()],
        ..factory()
    };
    run::run(&h, &model, &index, &f, &Host::default())
        .await
        .unwrap();
    // Once as the issue is read and once more before the write.
    assert_eq!(*h.asked_write.borrow(), ["carol", "carol"]);
    let asked = model.asked.borrow();
    assert!(
        asked[0].contains("\"comment\": 72"),
        "the answer is carol's"
    );
    assert!(asked[0].contains(SIG), "the park is the bot's");
}
