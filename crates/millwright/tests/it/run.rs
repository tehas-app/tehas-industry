//! A run against tehas's fake site and a model of the test's own: what it
//! reads, what it asks and what it writes, through the ports (I4 slice
//! 14). The world's own account, `factory`, is the App millwright and the
//! factory both post as, `Ours` to the site.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::sync::Arc;

use millwright::Said;
use millwright::check::{Decision, Precedent};
use millwright::facts::{self, Factory};
use millwright::marker::{self, Action};
use millwright::tickets::Index;
use millwright::{DELTA_MAX, HostStart, NotStarted, Report, sync};
use model_client::{NoReply, Prompt, Reply};
use serde_json::Value;
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, TicketsOp, World};
use tehas_ports::{
    Account, AccountKind, Act, At, BlueprintNo, Body, CloseReason, CommentId, Happened, Mark,
    Marker, Outcome, ParkMarker, Pool, Sha256, Site, Standing, TicketKey, Write,
};

const SIG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The world's own account: millwright's, and the factory's.
const APP: &str = "factory";
/// When alice approved the parked issues.
const T0: i64 = 1_790_000_000;

/// A model whose answer is canned, which may change the world while it
/// reads, as a person may while the model takes its time.
struct Canned<'a> {
    answer: String,
    asked: RefCell<Vec<String>>,
    meanwhile: Box<dyn Fn() + 'a>,
}

impl Prompt for Canned<'_> {
    fn name(&self) -> &str {
        "test-model"
    }
    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, NoReply> {
        assert!(schema.is_none(), "millwright's answer is free text");
        self.asked.borrow_mut().push(ask.to_owned());
        (self.meanwhile)();
        Ok(Reply {
            text: self.answer.clone(),
            tokens: 0,
        })
    }
}

fn canned(answer: &str) -> Canned<'static> {
    Canned {
        answer: answer.into(),
        asked: RefCell::new(Vec::new()),
        meanwhile: Box::new(|| {}),
    }
}

fn factory() -> Factory {
    Factory {
        project: "acme-web".into(),
        repo: "acme/web".into(),
        bot: APP.into(),
        me: APP.into(),
        // dave can write to the repository but is not on the list.
        allowed: vec!["alice".into(), "carol".into(), "scribe[bot]".into()],
        bot_id: None,
        needs_spec: false,
    }
}

fn key(n: u64) -> TicketKey {
    TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
}

fn park(n: u64) -> Marker {
    Marker::Park(ParkMarker::new(
        BlueprintNo::new(n).unwrap(),
        Sha256::new(SIG).unwrap(),
    ))
}

/// A world of acme/web: carol and dave may write, alice may only read;
/// ticket 3 closed, with a comment saying why.
fn world() -> World {
    world_as(Standing::Write)
}

/// `world`, with carol of `carol`'s standing.
fn world_as(carol: Standing) -> World {
    let w = World::new()
        .named("acme/web")
        .with_account("alice", AccountKind::Person, Standing::Read)
        .with_account("carol", AccountKind::Person, carol)
        .with_account("dave", AccountKind::Person, Standing::Write);
    w.set_now(At::new(T0 - 86_400));
    w.ticket(3, |t| {
        t.title("Export the report as CSV")
            .text("An export.")
            .closed(CloseReason::Done)
            .comment("alice", "The gate was flaky; retry it.")
    })
}

/// Ticket `n` parked: alice approved it at T0, which took `tehas:ready`
/// off as the dispatcher started it, and the factory's park came ten
/// minutes later, with its marker or with none.
fn parked(w: World, n: u64, with_marker: bool) -> World {
    w.set_now(At::new(T0));
    let w = w.ticket(n, |t| {
        t.title("Export the table as CSV")
            .text("Add an export.")
            .mark(facts::NEEDS_PERSON)
            .event(
                Happened::Marked(facts::APPROVE),
                Some("alice"),
                Some(At::new(T0)),
            )
    });
    w.set_now(At::new(T0 + 600));
    let markers = if with_marker {
        vec![park(n)]
    } else {
        Vec::new()
    };
    let body = if with_marker {
        "Parked."
    } else {
        "Parked, the old way."
    };
    w.ticket(n, |t| t.comment_marked(APP, body, markers))
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn faulty(w: &World, op: Op, fault: Fault) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(op, fault))
}

/// What a parked `world` holds: ticket 3 and the parked one, a comment on
/// each.
const BASE: (usize, usize) = (2, 2);
/// `asked_and_answered`'s: the question and the reply on ticket 7.
const ANSWERED: (usize, usize) = (2, 4);
/// `asked_and_answered` with ticket 8 parked as well.
const ANSWERED_AND_8: (usize, usize) = (3, 5);

/// The index of `site`, synced once, with the `(tickets, comments)` the
/// sync read.
async fn synced(site: &Arc<dyn Site>, want: (usize, usize)) -> Index {
    let mut index = Index::memory();
    let said = Said::default();
    let n = sync(site, &said, &mut index, "acme-web", DELTA_MAX)
        .await
        .unwrap();
    assert_eq!((n.tickets, n.comments), want, "{n:?}");
    assert!(!n.more);
    // A second sync from the cursors finds nothing new.
    let again = sync(site, &said, &mut index, "acme-web", DELTA_MAX)
        .await
        .unwrap();
    assert_eq!((again.tickets, again.comments), (0, 0), "{again:?}");
    assert!(said.lines().is_empty());
    index
}

/// The writes the world took, past what the test set up.
fn writes(w: &World) -> Vec<Write> {
    w.wrote().into_iter().map(|w| w.what).collect()
}

fn note_of(w: &Write) -> Option<(&TicketKey, &str, &[Marker])> {
    match w {
        Write::TicketNote {
            ticket,
            body: Body::Text(text),
            markers,
        } => Some((ticket, text.as_str(), markers.as_slice())),
        _ => None,
    }
}

async fn run(
    site: &Arc<dyn Site>,
    model: &Canned<'_>,
    index: &Index,
    host: &impl HostStart,
) -> (Result<Report, String>, Vec<String>) {
    let said = Said::default();
    let got = millwright::run(site, &said, model, index, &factory(), host).await;
    (got, said.lines())
}

/// Every start is the factory's own `tehas start`, carrying out the
/// approval of the person who applied `tehas:ready`: the comment names
/// alice, and millwright applies no mark.
#[tokio::test(flavor = "current_thread")]
async fn a_retry_is_commented_with_the_marker_then_started_from_the_host() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned(
        "Here it is:\n```json\n{\"decisions\": [{\"issue\": 7, \"action\": \"retry\", \"why\": \"The gate was flaky before.\", \"precedent\": [{\"issue\": 3}]}]}\n```",
    );
    let host = Host::default();
    let (report, said) = run(&s, &model, &index, &host).await;
    let report = report.unwrap();
    assert!(said.is_empty(), "{said:?}");

    let asked = model.asked.borrow();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("\"number\": 7"));
    assert!(
        asked[0].contains("The gate was flaky; retry it."),
        "precedent reaches the model"
    );

    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let writes = writes(&w);
    assert_eq!(writes.len(), 1, "{writes:?}");
    let (on, text, markers) = note_of(&writes[0]).expect("a note");
    assert_eq!(*on, key(7));
    assert_eq!(marker::decision(markers, 7), Some(Action::Retry));
    assert!(text.contains("`test-model`"));
    assert!(text.contains("`tehas start`"), "{text}");
    assert!(text.contains("for `alice`'s approval"), "{text}");
    assert!(
        !text.contains("<!--"),
        "the marker goes beside the text: {text}"
    );
    assert_eq!(
        report.line("acme-web"),
        "acme-web: waiting=1 read=1 given=1 invalid=0 demoted=0 over=0 retry=1 person=0 ask=0 issues=#7"
    );
}

/// A hold is of the people a factory takes work from, or of one who may
/// set labels; anybody else's leaves the issue to the run. One whose author
/// cannot be asked about counts.
#[tokio::test(flavor = "current_thread")]
async fn a_hold_is_of_the_people_a_factory_takes_work_from() {
    for (who, fails, held) in [
        ("alice", false, true),
        ("dave", false, true),
        ("tom", false, true),
        ("mona_octo", false, true),
        ("scribe", false, true),
        ("erin", false, false),
        ("erin", true, true),
    ] {
        let w = world()
            .with_account("erin", AccountKind::Person, Standing::Read)
            .with_account("tom", AccountKind::Person, Standing::Triage)
            .with_account("mona_octo", AccountKind::Person, Standing::Write)
            .with_account("scribe", AccountKind::Unknown, Standing::None);
        let w = parked(w, 7, true);
        w.set_now(At::new(T0 + 700));
        let (text, marker) = queue::ticket::hold(who, "not yet", &[]);
        let w = w.ticket(7, |t| t.comment_marked(who, &text, vec![marker]));
        let index = synced(&site(&w), (2, 3)).await;
        let s = if fails {
            faulty(&w, Op::Identity(IdentityOp::Standing), Fault::Unreachable)
        } else {
            site(&w)
        };
        let model = canned("{\"decisions\": []}");
        let _ = run(&s, &model, &index, &Host::default()).await;
        assert_eq!(model.asked.borrow().is_empty(), held, "{who} {fails}");
    }
}

/// The comment a retry whose reason is `why` writes on a parked issue 7.
async fn retry_comment(why: &str) -> String {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let answer = serde_json::json!({"decisions": [
        {"issue": 7, "action": "retry", "why": why, "precedent": [{"issue": 3}]}
    ]});
    let model = canned(&answer.to_string());
    let (report, said) = run(&s, &model, &index, &Host::default()).await;
    report.unwrap();
    assert!(said.is_empty(), "{said:?}");
    let writes = writes(&w);
    let (_, text, _) = note_of(&writes[0]).expect("a note");
    text.to_owned()
}

/// The model's reason reaches the issue, which may be public, with every
/// shape of secret hidden, as the site receives it (IND-G10 N7.2 X9).
#[tokio::test(flavor = "current_thread")]
async fn a_decision_comment_hides_every_secret_the_model_quotes() {
    for s in redact::secret_samples() {
        let text = retry_comment(&s.text).await;
        assert!(!s.shows_in(&text), "{:?}: {text}", s.shape);
        assert!(text.contains(redact::HIDDEN), "{:?}: {text}", s.shape);
    }
    let plain = redact::plain_lines().join("\n");
    let text = retry_comment(&plain).await;
    assert!(!text.contains(redact::HIDDEN), "{text}");
    // A mention is broken as ever; every other line stands as it was.
    for line in redact::plain_lines().iter().filter(|l| !l.contains('@')) {
        assert!(text.contains(line.as_str()), "{line}: {text}");
    }
}

const RETRY: &str = r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Flaky.", "precedent": [{"issue": 3}]}]}"#;

#[tokio::test(flavor = "current_thread")]
async fn a_decision_on_an_issue_that_changed_meanwhile_is_left() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    // A person readies it again while the model reads: it is busy now.
    let mut model = canned(RETRY);
    let moved = w.clone();
    model.meanwhile = Box::new(move || {
        moved.clone().ticket(7, |t| t.mark(Mark::Act(Act::Approve)));
    });
    let (report, _) = run(&s, &model, &index, &NoHostStart).await;
    assert!(writes(&w).is_empty());
    assert_eq!(report.unwrap().changed, [7]);
}

/// A start carries out one person's approval. When the approval reads as
/// another person's by the time millwright would start, the issue is left
/// for the next run: nothing is started on an approval the model never read.
#[tokio::test(flavor = "current_thread")]
async fn a_decision_whose_approver_changed_meanwhile_is_left() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let mut model = canned(RETRY);
    let moved = w.clone();
    model.meanwhile = Box::new(move || {
        moved.clone().ticket(7, |t| {
            t.event(
                Happened::Marked(facts::APPROVE),
                Some("carol"),
                Some(At::new(T0 + 1)),
            )
        });
    });
    let host = Host::default();
    let (report, _) = run(&s, &model, &index, &host).await;
    assert!(host.asked.borrow().is_empty());
    assert!(writes(&w).is_empty());
    assert_eq!(report.unwrap().changed, [7]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_park_without_a_marker_is_asked_about_without_the_model() {
    let w = parked(world(), 8, false);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned("not called");
    let (report, _) = run(&s, &model, &index, &NoHostStart).await;
    let report = report.unwrap();
    assert!(model.asked.borrow().is_empty());
    let writes = writes(&w);
    // The comment, then the escalation's mark alone: no other mark is set
    // up on the way.
    let (on, text, markers) = note_of(&writes[0]).expect("a note");
    assert_eq!(*on, key(8));
    assert_eq!(marker::decision(markers, 8), Some(Action::Ask));
    assert_eq!(
        marker::asked(markers).as_deref(),
        Some(facts::NO_PARK_KEY),
        "the script's question is marked"
    );
    assert!(text.contains(facts::NO_PARK_QUESTION));
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert_eq!(
        writes[1],
        Write::Mark {
            ticket: key(8),
            mark: facts::LEFT_TO_PERSON
        }
    );
    assert!(report.line("acme-web").contains("ask=1"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_model_answer_without_json_fails_the_run_and_writes_nothing() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned("I cannot decide.");
    let e = run(&s, &model, &index, &NoHostStart).await.0.unwrap_err();
    assert!(e.contains("no JSON object"), "{e}");
    assert!(writes(&w).is_empty());
}

/// A precedent the index cannot look up is no answer from it, so the retry
/// is not left to a person as one that "named no past ticket": the run
/// stops and says why, and writes nothing (tehas-industry#1130). An issue
/// past what SQLite keeps is one such failure of `Index::holds`.
#[tokio::test(flavor = "current_thread")]
async fn an_index_that_cannot_answer_fails_the_run_and_writes_nothing() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned(&format!(
        r#"{{"decisions": [{{"issue": 7, "action": "retry", "why": "x", "precedent": [{{"issue": {}}}]}}]}}"#,
        u64::MAX
    ));
    let e = run(&s, &model, &index, &NoHostStart).await.0.unwrap_err();
    assert!(
        e.starts_with("the ticket index could not say what it holds: "),
        "{e}"
    );
    assert!(writes(&w).is_empty(), "{:?}", writes(&w));
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_to_decide_asks_no_model() {
    let w =
        parked(world(), 7, true).ticket(7, |t| t.mark(Mark::State(tehas_ports::State::Running)));
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned("not called");
    let report = run(&s, &model, &index, &NoHostStart).await.0.unwrap();
    assert!(model.asked.borrow().is_empty());
    assert!(report.line("acme-web").ends_with(" busy=1"));
}

/// For a run that starts nothing: every start it asks for fails.
struct NoHostStart;

impl HostStart for NoHostStart {
    async fn start(&self, project: &str, issue: u64) -> Result<(), NotStarted> {
        Err(NotStarted::Refused(format!(
            "{project}: #{issue}: this run starts nothing from the host"
        )))
    }
}

/// Records each host start it is asked for, and answers with `fails`.
#[derive(Default)]
struct Host {
    asked: RefCell<Vec<(String, u64)>>,
    fails: Option<NotStarted>,
}

impl HostStart for Host {
    async fn start(&self, project: &str, issue: u64) -> Result<(), NotStarted> {
        self.asked.borrow_mut().push((project.to_owned(), issue));
        self.fails.clone().map_or(Ok(()), Err)
    }
}

/// A factory of tehas 2.4 skips a host start of an issue without a spec block and says so in
/// its log alone, so millwright leaves the issue to a person with the reason, park or no park,
/// and starts nothing. With the block, or on an older factory, it starts as before.
#[tokio::test(flavor = "current_thread")]
async fn an_issue_without_a_spec_block_is_a_persons_where_the_factory_needs_one() {
    let block = "```pi-spec v1\n{\"problem\": \"p\"}\n```\n";
    let two = format!("{block}\n{block}");
    for (needs_spec, text, with_marker, starts) in [
        (true, "Add an export.", true, false),
        (true, "Add an export.", false, false),
        (true, "```pi-spec v1\nno json\n```", true, false),
        (true, two.as_str(), true, false),
        (true, block, true, true),
        (false, "Add an export.", true, true),
    ] {
        let w = parked(world(), 7, with_marker).ticket(7, |t| t.text(text));
        let s = site(&w);
        let index = synced(&s, BASE).await;
        let host = Host::default();
        let f = Factory {
            needs_spec,
            ..factory()
        };
        let model = canned(RETRY);
        millwright::run(&s, &Said::default(), &model, &index, &f, &host)
            .await
            .unwrap();
        assert_eq!(host.asked.borrow().len(), usize::from(starts), "{text}");
        let all = writes(&w);
        let (_, said, _) = note_of(&all[0]).unwrap();
        assert_eq!(said.contains("`pi-spec v1` block"), !starts, "{said}");
        let left = all
            .iter()
            .any(|x| matches!(x, Write::Mark { mark, .. } if *mark == facts::LEFT_TO_PERSON));
        assert_eq!(left, !starts, "{text}");
    }
}

/// A host start that fails fails the run; the decision's comment is there,
/// so the next run reads the issue as decided and starts nothing more.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_host_start_fails_the_run_and_marks_nothing() {
    let w = parked(world(), 7, true);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned(RETRY);
    let host = Host {
        fails: Some(NotStarted::Refused("tehas start 7: exit 1".into())),
        ..Host::default()
    };
    let e = run(&s, &model, &index, &host).await.0.unwrap_err();
    assert!(e.contains("tehas start 7"), "{e}");
    assert!(!writes(&w).iter().any(|x| matches!(x, Write::Mark { .. })));
}

/// A person's decision is a mark: a host start is only ever a start.
#[tokio::test(flavor = "current_thread")]
async fn an_escalation_is_a_mark_and_starts_nothing() {
    let w = parked(world(), 8, false);
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned("not called");
    let host = Host::default();
    run(&s, &model, &index, &host).await.0.unwrap();
    assert!(host.asked.borrow().is_empty());
    assert_eq!(
        writes(&w)[1],
        Write::Mark {
            ticket: key(8),
            mark: facts::LEFT_TO_PERSON
        }
    );
}

/// Ticket 7, parked at T0+600, escalated by millwright's question at
/// T0+720, and `who` replied at T0+900. The question's comment is
/// millwright's own, written through the site as it writes one.
fn asked_and_answered(who: &str) -> World {
    asked_and_answered_on(world(), who)
}

/// `asked_and_answered` on world `w`.
fn asked_and_answered_on(w: World, who: &str) -> World {
    let w = parked(w, 7, true)
        .ticket(7, |t| t.mark(facts::LEFT_TO_PERSON))
        .person("replier", who);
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
    let s = FakeSite::new(&w);
    w.set_now(At::new(T0 + 720));
    let text = millwright::render(&ask, "m", "alice");
    let markers = millwright::markers(&ask).unwrap();
    s.ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
        .unwrap()
        .note(&key(7), &text, &markers)
        .unwrap();
    w.set_now(At::new(T0 + 900));
    s.ticket_writes(
        &tehas_ports::Actor::Person(tehas_ports::PersonKey::new("replier")),
        tehas_ports::Caller::new("test"),
    )
    .unwrap()
    .note(&key(7), "No, visible ones only.", &[])
    .unwrap();
    let before = w.wrote().len();
    assert_eq!(before, 2);
    w
}

/// The writes past the two `asked_and_answered` made.
fn new_writes(w: &World) -> Vec<Write> {
    writes(w).into_iter().skip(2).collect()
}

/// A standing that does not read fails the run and writes nothing; the
/// spent budget is said once however many reads met it.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_standing_read_fails_the_run_and_writes_nothing() {
    let w = parked(asked_and_answered("carol"), 8, false);
    let index = synced(&site(&w), ANSWERED_AND_8).await;
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(T0 + 3600),
    };
    let s = faulty(&w, Op::Identity(IdentityOp::Standing), spent);
    let model = canned(RETRY);
    let (got, said) = run(&s, &model, &index, &NoHostStart).await;
    let e = got.unwrap_err();
    let words = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(T0 + 3600),
    }
    .line();
    assert_eq!(e, format!("acme/web#7: {words}"));
    assert!(model.asked.borrow().is_empty());
    assert!(new_writes(&w).is_empty(), "{:?}", new_writes(&w));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("the identity: "), "{said:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_writer_check_that_says_no_is_not_an_error() {
    // alice is on the list, and the site says she may only read.
    let w = asked_and_answered("alice");
    let s = site(&w);
    let index = synced(&s, ANSWERED).await;
    let model = canned("not called");
    let report = run(&s, &model, &index, &NoHostStart).await.0.unwrap();
    assert!(model.asked.borrow().is_empty());
    assert!(new_writes(&w).is_empty());
    assert!(
        report.line("acme-web").ends_with(" waiting=1"),
        "{}",
        report.line("acme-web")
    );
}

/// Standing decides at `Write`: triage is not enough, maintain is.
#[tokio::test(flavor = "current_thread")]
async fn a_writer_is_one_of_write_standing_or_above() {
    for (standing, answers) in [(Standing::Triage, false), (Standing::Maintain, true)] {
        let w = asked_and_answered_on(world_as(standing), "carol");
        let s = site(&w);
        let index = synced(&s, ANSWERED).await;
        let model = canned(RETRY);
        let report = run(&s, &model, &index, &Host::default()).await.0.unwrap();
        let asked = model.asked.borrow();
        if answers {
            assert!(asked[0].contains("\"by\": \"carol\""), "{standing:?}");
            assert_eq!(report.done, [(7, Action::Retry)], "{standing:?}");
        } else {
            assert!(asked.is_empty(), "{standing:?}");
            assert!(report.line("acme-web").ends_with(" waiting=1"));
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_writer_not_on_the_allowlist_does_not_answer() {
    let w = asked_and_answered("dave");
    let index = synced(&site(&w), ANSWERED).await;
    // A read of the write check would fail the run: nobody on the list
    // replied, so nothing is asked of GitHub.
    let s: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(Op::Identity(IdentityOp::Standing), Fault::Forbidden)
            .on(Op::Identity(IdentityOp::AccountByLogin), Fault::Forbidden),
    );
    let model = canned("not called");
    let report = run(&s, &model, &index, &NoHostStart).await.0.unwrap();
    assert!(model.asked.borrow().is_empty());
    assert!(new_writes(&w).is_empty());
    assert!(report.line("acme-web").ends_with(" waiting=1"));
}

/// The escalation's label that cannot be set up never blocks a question or
/// an escalation (the industry lead's ruling on #1708): the run sets up
/// that one label first (`prepare_one`, Decided 127), and on any refusal
/// marks the issue all the same, with the refusal said on stderr.
#[tokio::test(flavor = "current_thread")]
async fn a_label_that_cannot_be_prepared_does_not_block_an_escalation() {
    for fault in [
        Fault::Forbidden,
        Fault::Timeout,
        Fault::Refused(tehas_ports::Refusal::Unsupported),
    ] {
        let w = parked(world(), 8, false);
        let index = synced(&site(&w), BASE).await;
        let s = faulty(&w, Op::Tickets(TicketsOp::PrepareOne), fault);
        let model = canned("not called");
        let (got, _) = run(&s, &model, &index, &NoHostStart).await;
        got.expect("the run");
        assert_eq!(
            writes(&w).last(),
            Some(&Write::Mark {
                ticket: key(8),
                mark: facts::LEFT_TO_PERSON
            })
        );
    }
}

/// The escalation's label is set up before the mark goes on: with the
/// mark refused, the world still holds the label, prepared, as the ports
/// answer `prepare_one` with tehas's colour and text.
#[tokio::test(flavor = "current_thread")]
async fn the_escalations_label_is_prepared_before_the_mark() {
    let w = parked(world(), 8, false);
    let index = synced(&site(&w), BASE).await;
    assert!(!marks_held(&site(&w)).await.contains(&facts::LEFT_TO_PERSON));
    let s = faulty(&w, Op::Tickets(TicketsOp::Mark), Fault::Forbidden);
    let model = canned("not called");
    let (got, _) = run(&s, &model, &index, &NoHostStart).await;
    assert!(got.is_err(), "the mark was refused");
    let marks = marks_held(&site(&w)).await;
    assert!(marks.contains(&facts::LEFT_TO_PERSON), "{marks:?}");
}

/// The marks the site holds, prepared or in use.
async fn marks_held(s: &Arc<dyn Site>) -> Vec<Mark> {
    let got = port_site::pass::blocking(s, port_site::callers::MILLWRIGHT, |h| {
        let mut t = h.tickets(&millwright::BATCH)?;
        t.marks(tehas_ports::ALL_MAX)
    })
    .await
    .unwrap();
    got.into_items().into_iter().map(|m| m.mark).collect()
}

/// The factory-wide setup failing (`prepare`) does not come into the
/// escalation either.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_setup_of_every_label_does_not_block_an_escalation() {
    let w = parked(world(), 8, false);
    let index = synced(&site(&w), BASE).await;
    let s = faulty(&w, Op::Tickets(TicketsOp::Prepare), Fault::Forbidden);
    let model = canned("not called");
    let (got, said) = run(&s, &model, &index, &NoHostStart).await;
    got.expect("the run");
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(
        writes(&w).last(),
        Some(&Write::Mark {
            ticket: key(8),
            mark: facts::LEFT_TO_PERSON
        })
    );
}

/// The hand-back the question's comment promises: a writer on the list
/// answers, millwright starts the issue again and takes its mark off, with
/// the mark left on the issue until then.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_takes_the_escalation_mark_off_after_the_start() {
    let w = asked_and_answered("carol");
    let s = site(&w);
    let index = synced(&s, ANSWERED).await;
    let model = canned(RETRY);
    let host = Host::default();
    let report = run(&s, &model, &index, &host).await.0.unwrap();
    assert!(model.asked.borrow()[0].contains("\"by\": \"carol\""));
    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let writes = new_writes(&w);
    assert_eq!(writes.len(), 2, "{writes:?}");
    let (_, text, markers) = note_of(&writes[0]).expect("a note");
    assert_eq!(marker::decision(markers, 7), Some(Action::Retry));
    // carol answered, and the start is still alice's approval.
    assert!(text.contains("for `alice`'s approval"), "{text}");
    assert_eq!(
        writes[1],
        Write::Unmark {
            ticket: key(7),
            mark: facts::LEFT_TO_PERSON
        }
    );
    assert_eq!(report.done, [(7, Action::Retry)]);
}

/// The reply `asked_and_answered` writes, and its words.
const REPLY: &str = "comment-4";
const REPLIED: &str = "No, visible ones only.";

/// `asked_and_answered` by carol, where alice may write as well; dave may
/// write and is not on the list. The time is past the reply's.
fn answered_by_carol() -> World {
    let w = asked_and_answered("carol").with_account("alice", AccountKind::Person, Standing::Write);
    w.set_now(At::new(T0 + 960));
    w
}

/// Carol replies once more, a minute later.
fn carol_adds(w: &World, text: &str) -> CommentId {
    w.set_now(At::new(w.now().secs() + 60));
    let id = w.add_comment(7, "carol", text).unwrap();
    w.set_now(At::new(w.now().secs() + 60));
    id
}

fn edited(w: &World, id: &CommentId, text: &str, by: impl Into<Option<Account>>) {
    w.edit_comment_as(id, text, by);
}

fn who(w: &World, login: &str) -> Account {
    w.account(login, tehas_ports::Realm::CodeHost)
}

/// The site's word for an account it names no more.
fn ghost() -> Account {
    Account::new(
        tehas_ports::Realm::CodeHost,
        tehas_ports::Login::new("ghost"),
        AccountKind::Unknown,
    )
}

/// The index of `w` as it stands, whatever it holds.
async fn index_of(s: &Arc<dyn Site>) -> Index {
    let mut index = Index::memory();
    sync(s, &Said::default(), &mut index, "acme-web", DELTA_MAX)
        .await
        .unwrap();
    index
}

/// The run takes `text` for carol's answer: the model is given it, the issue
/// is started and its mark comes off.
async fn acts_on(w: &World, text: &str) {
    let s = site(w);
    let index = index_of(&s).await;
    let model = canned(RETRY);
    let host = Host::default();
    run(&s, &model, &index, &host).await.0.unwrap();
    let asked = model.asked.borrow();
    let answer = asked
        .first()
        .and_then(|a| a.split_once("\"answer\": {"))
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(a, _)| a)
        .unwrap_or_default();
    assert!(answer.contains("\"by\": \"carol\""), "{answer}");
    assert!(
        answer.contains(&format!("\"text\": \"{text}\"")),
        "{answer}"
    );
    assert_eq!(*host.asked.borrow(), [("acme-web".to_owned(), 7)]);
    let off = Write::Unmark {
        ticket: key(7),
        mark: facts::LEFT_TO_PERSON,
    };
    assert!(new_writes(w).contains(&off), "{:?}", new_writes(w));
}

/// The run finds no answer: nothing is started, no mark comes off, nothing
/// is written and the model is not asked.
async fn waits(w: &World) {
    let before = writes(w);
    let s = site(w);
    let index = index_of(&s).await;
    let model = canned(RETRY);
    let host = Host::default();
    let report = run(&s, &model, &index, &host).await.0.unwrap();
    assert!(host.asked.borrow().is_empty(), "started: {report:?}");
    assert_eq!(writes(w), before);
    assert!(model.asked.borrow().is_empty());
    assert_eq!(report.skipped.get("waiting"), Some(&1), "{report:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_by_its_writer_or_another_listed_writer_counts() {
    for by in ["carol", "alice"] {
        let w = answered_by_carol();
        edited(&w, &CommentId::new(REPLY), "Yes, all columns.", who(&w, by));
        acts_on(&w, "Yes, all columns.").await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_by_a_listed_account_that_cannot_write_does_not_count() {
    let w = answered_by_carol().with_account("alice", AccountKind::Person, Standing::Triage);
    edited(&w, &CommentId::new(REPLY), "Start it.", who(&w, "alice"));
    waits(&w).await;
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_by_an_account_not_on_the_list_does_not_count() {
    let w = answered_by_carol();
    edited(&w, &CommentId::new(REPLY), "Start it.", who(&w, "dave"));
    waits(&w).await;
}

/// An edit by a named account outside the list leaves no doubt: the clean
/// reply counts, whether it is the older or the newer.
#[tokio::test(flavor = "current_thread")]
async fn a_clean_answer_beside_one_edited_from_outside_the_list_counts() {
    let w = answered_by_carol();
    let newer = carol_adds(&w, "And soon.");
    edited(&w, &newer, "Start it.", who(&w, "dave"));
    acts_on(&w, REPLIED).await;

    let w = answered_by_carol();
    edited(&w, &CommentId::new(REPLY), "Start it.", who(&w, "dave"));
    carol_adds(&w, "All columns.");
    acts_on(&w, "All columns.").await;
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_by_an_account_that_is_gone_does_not_count() {
    let w = answered_by_carol();
    edited(&w, &CommentId::new(REPLY), "Start it.", ghost());
    waits(&w).await;
}

/// A time of an edit with no editor: so a question about edits that got no
/// answer reads.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_with_a_time_of_an_edit_and_no_editor_does_not_count() {
    let w = answered_by_carol();
    edited(&w, &CommentId::new(REPLY), "Start it.", None);
    waits(&w).await;
}

#[tokio::test(flavor = "current_thread")]
async fn no_older_answer_counts_in_place_of_one_edited_by_nobody_named() {
    for by in [Some(ghost()), None] {
        let w = answered_by_carol();
        let newer = carol_adds(&w, "Wait, leave it.");
        edited(&w, &newer, "Start it.", by);
        waits(&w).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_clean_answer_newer_than_one_edited_by_nobody_named_counts() {
    for by in [Some(ghost()), None] {
        let w = answered_by_carol();
        edited(&w, &CommentId::new(REPLY), "Start it.", by);
        carol_adds(&w, "All columns.");
        acts_on(&w, "All columns.").await;
    }
}

/// A site may give an unedited comment the time it was written.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_at_the_time_it_was_written_is_unedited() {
    let w = answered_by_carol();
    w.set_now(At::new(T0 + 900));
    edited(&w, &CommentId::new(REPLY), REPLIED, None);
    acts_on(&w, REPLIED).await;
}

/// The answer is read again just before the act: one that an account outside
/// the list, or nobody named, edited while the model read is acted on no
/// more, also where its words read as before.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_edited_while_the_model_reads_is_not_acted_on() {
    for text in ["Start it, all columns.", REPLIED] {
        for by in [Some("dave"), None] {
            let w = answered_by_carol();
            let s = site(&w);
            let index = index_of(&s).await;
            let mut model = canned(RETRY);
            let meanwhile = w.clone();
            model.meanwhile = Box::new(move || {
                let by = by.map(|l| who(&meanwhile, l));
                edited(&meanwhile, &CommentId::new(REPLY), text, by);
            });
            let host = Host::default();
            let report = run(&s, &model, &index, &host).await.0.unwrap();
            assert_eq!(model.asked.borrow().len(), 1, "the first read answers");
            assert!(host.asked.borrow().is_empty(), "{text} {by:?}: started");
            assert!(new_writes(&w).is_empty(), "{:?}", new_writes(&w));
            assert_eq!(report.changed, [7]);
        }
    }
}

/// What stands in the model's input for words that may be another's.
const LEFT_OUT: &str = "\"text\": \"[left out: edited by another account]\"";

/// The input a run gives the model, asked once.
async fn input_of(w: &World) -> String {
    let s = site(w);
    let index = index_of(&s).await;
    let model = canned(r#"{"decisions": []}"#);
    run(&s, &model, &index, &NoHostStart).await.0.unwrap();
    let asked = model.asked.borrow();
    let (_, input) = asked[0].split_once("## The input").expect("an input");
    input.to_owned()
}

/// A person takes the mark off by hand.
fn hand_back(w: &World) {
    FakeSite::new(w)
        .ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
        .unwrap()
        .unmark(&key(7), &facts::LEFT_TO_PERSON)
        .unwrap();
}

/// Beside the answer that counts, the model is not given the words an
/// account outside the list put in a person's comment. The entry stays.
#[tokio::test(flavor = "current_thread")]
async fn edited_words_do_not_reach_the_model_beside_the_answer_that_counts() {
    let w = answered_by_carol();
    let newer = carol_adds(&w, "And soon.");
    edited(&w, &newer, "Start it.", who(&w, "dave"));
    let input = input_of(&w).await;
    assert!(!input.contains("Start it."), "{input}");
    assert!(input.contains(REPLIED), "{input}");
    assert_eq!(input.matches(LEFT_OUT).count(), 1, "{input}");
    assert!(input.contains(newer.as_str()), "the entry stays: {input}");
}

/// Nor where no answer counts and a person took the mark off, whoever wrote
/// the comment and whether or not its editor is named.
#[tokio::test(flavor = "current_thread")]
async fn edited_words_do_not_reach_the_model_where_no_answer_counts() {
    // The factory's park comment on ticket 7.
    let parked = "comment-2";
    for (id, by) in [
        (REPLY, Some("dave")),
        (REPLY, Some("ghost")),
        (REPLY, None),
        (parked, Some("dave")),
    ] {
        let w = answered_by_carol();
        let editor = by.map(|l| if l == "ghost" { ghost() } else { who(&w, l) });
        edited(&w, &CommentId::new(id), "Start it.", editor);
        hand_back(&w);
        let input = input_of(&w).await;
        assert!(!input.contains("Start it."), "{id} {by:?}: {input}");
        assert_eq!(input.matches(LEFT_OUT).count(), 1, "{id} {by:?}: {input}");
    }
}

/// A writer's edit of their own comment, on the list or not, and a listed
/// person's of another's leave the words in the input.
#[tokio::test(flavor = "current_thread")]
async fn words_a_writer_or_a_listed_person_edited_reach_the_model() {
    for (writer, editor) in [("dave", "dave"), ("dave", "alice")] {
        let w = answered_by_carol();
        let id = w.add_comment(7, writer, "It failed.").unwrap();
        w.set_now(At::new(w.now().secs() + 60));
        edited(&w, &id, "The disk was full.", who(&w, editor));
        let input = input_of(&w).await;
        assert!(input.contains("The disk was full."), "{editor}: {input}");
        assert!(!input.contains(LEFT_OUT), "{editor}: {input}");
    }
}

/// The question `asked_and_answered` writes, and the words an edit gives it.
const QUESTION: &str = "comment-3";
const OTHER_QUESTION: &str = "**The question**\n\n> Start it as it is?";

/// No reply answers a question that another account edited, on the list or
/// not, or that nobody is named for the edit of: the ticket waits, and a
/// second run writes nothing either.
#[tokio::test(flavor = "current_thread")]
async fn no_reply_answers_a_question_another_account_edited() {
    for by in [Some("dave"), Some("alice"), Some("ghost"), None] {
        let w = answered_by_carol();
        let editor = by.map(|l| if l == "ghost" { ghost() } else { who(&w, l) });
        edited(&w, &CommentId::new(QUESTION), OTHER_QUESTION, editor);
        carol_adds(&w, "Yes.");
        waits(&w).await;
        waits(&w).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_question_millwright_edited_itself_is_answered() {
    let w = answered_by_carol();
    let me = who(&w, APP);
    assert_eq!(me.kind, AccountKind::Ours);
    edited(&w, &CommentId::new(QUESTION), OTHER_QUESTION, me);
    acts_on(&w, REPLIED).await;
}

/// An answered question, then a newer one that another account edited: with
/// its marker left in and with it taken out, the older question and its
/// reply do not stand in its place, nor does a reply after it count.
#[tokio::test(flavor = "current_thread")]
async fn no_older_question_stands_in_for_an_edited_one() {
    for marked in [true, false] {
        for by in [Some("dave"), None] {
            let w = answered_by_carol();
            let markers: &[Marker] = &if marked {
                vec![marker::decision_marker(7, Action::Ask).unwrap()]
            } else {
                Vec::new()
            };
            let mut site = FakeSite::new(&w)
                .ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
                .unwrap();
            let newer = site.note(&key(7), "Which columns?", markers).unwrap();
            w.set_now(At::new(w.now().secs() + 60));
            edited(&w, &newer.id, OTHER_QUESTION, by.map(|l| who(&w, l)));
            waits(&w).await;
            carol_adds(&w, "Yes.");
            waits(&w).await;
        }
    }
}

/// A ticket whose edited question a person handed back by hand is decided
/// as one nobody answered: the words of the edit are not given as a
/// question asked before. A question asked then is the last one: the run
/// after it writes nothing.
#[tokio::test(flavor = "current_thread")]
async fn an_edited_question_handed_back_is_asked_once_more_at_most() {
    let w = answered_by_carol();
    let dave = who(&w, "dave");
    edited(&w, &CommentId::new(QUESTION), OTHER_QUESTION, dave);
    hand_back(&w);
    let input = input_of(&w).await;
    assert!(!input.contains("Start it as it is?"), "{input}");
    assert!(input.contains("\"answer\": null"), "{input}");

    let s = site(&w);
    let index = index_of(&s).await;
    let ask = canned(
        r#"{"decisions": [{"issue": 7, "action": "ask", "why": "Unclear.", "question": "All columns?", "options": ["Yes.", "No."], "precedent": [{"issue": 3}]}]}"#,
    );
    let report = run(&s, &ask, &index, &NoHostStart).await.0.unwrap();
    assert_eq!(report.done, [(7, Action::Ask)]);
    waits(&w).await;
}

/// Ticket 7 with millwright's question, and carol's first comment after it
/// `text`, with `markers`.
fn asked_then(text: &str, markers: &[Marker]) -> World {
    let w = answered_by_carol();
    edited(&w, &CommentId::new(REPLY), "Start it.", who(&w, "dave"));
    FakeSite::new(&w)
        .ticket_writes(
            &tehas_ports::Actor::Person(tehas_ports::PersonKey::new("replier")),
            tehas_ports::Caller::new("test"),
        )
        .unwrap()
        .note(&key(7), text, markers)
        .unwrap();
    w.set_now(At::new(w.now().secs() + 60));
    w
}

/// A press in the workshop is a comment of the person's and answers nothing;
/// the reply after it is the answer.
#[tokio::test(flavor = "current_thread")]
async fn a_press_in_the_workshop_is_no_answer() {
    for press in [
        "Carol moved this to the top of the queue.",
        "carol released the hold.",
    ] {
        let w = asked_then(press, &[]);
        waits(&w).await;
        carol_adds(&w, "All columns.");
        acts_on(&w, "All columns.").await;
    }
}

/// A press edited by nobody named leaves no doubt about the reply before it.
#[tokio::test(flavor = "current_thread")]
async fn a_press_blocks_no_answer() {
    let w = answered_by_carol();
    let press = "carol moved this to the top of the queue.";
    let id = carol_adds(&w, press);
    edited(&w, &id, press, None);
    acts_on(&w, REPLIED).await;
}

/// A hold by its marker, whatever its words; `tehas:ready` after it released
/// it, and a cycle's start took that mark off.
#[tokio::test(flavor = "current_thread")]
async fn a_released_hold_is_no_answer() {
    let w = asked_then(
        "Yes, start it.",
        &[queue::ticket::hold_marker("carol", &[])],
    );
    let at = w.now();
    let w = w.ticket(7, |t| {
        t.event(Happened::Marked(facts::APPROVE), Some("carol"), Some(at))
    });
    waits(&w).await;
    carol_adds(&w, "All columns.");
    acts_on(&w, "All columns.").await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_reply_that_holds_the_words_of_a_press_is_an_answer() {
    for text in [
        "carol released the hold. Start it as it is.",
        "alice released the hold.",
    ] {
        acts_on(&asked_then(text, &[]), text).await;
    }
}

/// A removal that fails fails the run, and says the decision is posted, so a
/// person reading the error knows the comment and the start are on the issue.
#[tokio::test(flavor = "current_thread")]
async fn a_mark_that_cannot_be_taken_off_fails_the_run_after_the_start() {
    let w = asked_and_answered("carol");
    let index = synced(&site(&w), ANSWERED).await;
    let s = faulty(&w, Op::Tickets(TicketsOp::Unmark), Fault::Forbidden);
    let model = canned(RETRY);
    let host = Host::default();
    let e = run(&s, &model, &index, &host).await.0.unwrap_err();
    assert_eq!(host.asked.borrow().len(), 1);
    assert_eq!(
        e,
        format!(
            "acme/web#7: the decision is posted, but tehas:millwright-escalated could not be \
             taken off, so the issue reads as waiting for a person until it is: {}",
            Outcome::Forbidden.line()
        )
    );
    let writes = new_writes(&w);
    assert_eq!(writes.len(), 1, "{writes:?}");
}

/// A decision that leaves the issue to a person keeps the mark, so the
/// issue waits: taking it off would read as a hand-back.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_that_leaves_it_to_a_person_keeps_the_mark() {
    let w = asked_and_answered("carol");
    let s = site(&w);
    let index = synced(&s, ANSWERED).await;
    let model =
        canned(r#"{"decisions": [{"issue": 7, "action": "person", "why": "They want to look."}]}"#);
    run(&s, &model, &index, &NoHostStart).await.0.unwrap();
    let writes = new_writes(&w);
    assert!(
        !writes.iter().any(|x| matches!(x, Write::Unmark { .. })),
        "{writes:?}"
    );
    assert_eq!(
        writes.last().unwrap(),
        &Write::Mark {
            ticket: key(7),
            mark: facts::LEFT_TO_PERSON
        }
    );
}

/// A factory with an App of its own posts as that App: its parks are its
/// parks, by its login and its kind, and a person who takes that login's
/// words is no factory.
#[tokio::test(flavor = "current_thread")]
async fn the_factory_s_own_app_is_known_by_its_login_and_kind() {
    let w = world().with_account("acme-bot", AccountKind::Bot, Standing::Write);
    w.set_now(At::new(T0));
    let w = w.ticket(7, |t| {
        t.title("Export")
            .mark(facts::NEEDS_PERSON)
            .event(
                Happened::Marked(facts::APPROVE),
                Some("alice"),
                Some(At::new(T0)),
            )
            .comment_marked("acme-bot", "Parked.", vec![park(7)])
    });
    let s = site(&w);
    let index = synced(&s, BASE).await;
    let model = canned(RETRY);
    let f = Factory {
        bot: "acme-bot[bot]".into(),
        ..factory()
    };
    let said = Said::default();
    millwright::run(&s, &said, &model, &index, &f, &Host::default())
        .await
        .unwrap();
    let asked = model.asked.borrow();
    assert!(asked[0].contains(SIG), "the park is the bot's");
    // The bot's id, read by its login, is kept for the index's readers.
    assert!(index.cursor("acme-web", "bot-id").unwrap().is_some());
}

/// A bot on the list, as where the factory's bot is a person's own
/// account, never answers: carol answers, the factory's App comments after
/// her, and the model is given carol's answer. Her standing is read once as
/// the issue is read and once more before the write, and nobody else's.
#[tokio::test(flavor = "current_thread")]
async fn a_bot_on_the_allowlist_never_answers() {
    let w = world().with_account("acme-bot", AccountKind::Bot, Standing::Write);
    w.set_now(At::new(T0));
    let w = w
        .ticket(7, |t| {
            t.title("Export")
                .mark(facts::NEEDS_PERSON)
                .event(
                    Happened::Marked(facts::APPROVE),
                    Some("alice"),
                    Some(At::new(T0)),
                )
                .comment_marked("acme-bot", "Parked.", vec![park(7)])
        })
        .ticket(7, |t| t.mark(facts::LEFT_TO_PERSON))
        .person("replier", "carol");
    let ask = Decision {
        issue: 7,
        action: Action::Ask,
        why: "Unclear.".into(),
        note: None,
        question: "Should the export include hidden columns?".into(),
        options: vec!["Yes, all columns.".into(), "No, visible ones only.".into()],
        precedent: Vec::new(),
        demoted: None,
        asked: None,
    };
    let fake = FakeSite::new(&w);
    w.set_now(At::new(T0 + 720));
    fake.ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
        .unwrap()
        .note(
            &key(7),
            &millwright::render(&ask, "m", "alice"),
            &millwright::markers(&ask).unwrap(),
        )
        .unwrap();
    w.set_now(At::new(T0 + 900));
    fake.ticket_writes(
        &tehas_ports::Actor::Person(tehas_ports::PersonKey::new("replier")),
        tehas_ports::Caller::new("test"),
    )
    .unwrap()
    .note(&key(7), "No, visible ones only.", &[])
    .unwrap();
    w.set_now(At::new(T0 + 960));
    let w = w.ticket(7, |t| t.comment("acme-bot", "Yes, all columns."));
    let index = synced(&site(&w), (2, 5)).await;
    let f = Factory {
        bot: "acme-bot[bot]".into(),
        // A bot on the list, as where the bot is a person's own account.
        allowed: vec!["alice".into(), "carol".into(), "acme-bot".into()],
        ..factory()
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let s: Arc<dyn Site> = Arc::new(Standings {
        site: Arc::new(FakeSite::new(&w)),
        seen: Arc::clone(&seen),
    });
    let model = canned(RETRY);
    let said = Said::default();
    let report = millwright::run(&s, &said, &model, &index, &f, &Host::default())
        .await
        .unwrap();
    let asked = model.asked.borrow();
    assert_eq!(asked.len(), 1);
    // The answer is carol's comment, not the bot's after it.
    let answer = asked[0]
        .split_once("\"answer\": {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(a, _)| a)
        .unwrap_or_default();
    assert!(answer.contains("\"by\": \"carol\""), "{answer}");
    assert!(answer.contains("\"comment\": \"comment-4\""), "{answer}");
    assert!(answer.contains("No, visible ones only."), "{answer}");
    assert!(asked[0].contains(SIG), "the park is the bot's");
    assert_eq!(report.done, [(7, Action::Retry)]);
    // carol's standing, as the issue is read and again before the write;
    // the bot's never.
    let login = |id: &tehas_ports::AccountId| {
        ["alice", "carol", "dave", "acme-bot"]
            .into_iter()
            .find(|l| w.account(l, tehas_ports::Realm::CodeHost).id.as_ref() == Some(id))
            .unwrap_or("someone else")
    };
    let whose: Vec<&str> = seen.lock().unwrap().iter().map(login).collect();
    assert_eq!(whose, ["carol", "carol"]);
}

/// A site that keeps whose standing its identity handles read.
struct Standings {
    site: Arc<dyn Site>,
    seen: Arc<std::sync::Mutex<Vec<tehas_ports::AccountId>>>,
}

impl Site for Standings {
    fn realms(&self) -> &[tehas_ports::Realm] {
        self.site.realms()
    }
    fn tickets(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Tickets + Send>> {
        self.site.tickets(by, c)
    }
    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::TicketWrites + Send>> {
        self.site.ticket_writes(by, c)
    }
    fn blueprints(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Blueprints + Send>> {
        self.site.blueprints(by, c)
    }
    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
        self.site.blueprint_writes(by, c)
    }
    fn code_host(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHost + Send>> {
        self.site.code_host(by, c)
    }
    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
        self.site.code_host_writes(by, c)
    }
    fn identity(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Identity + Send>> {
        Ok(Box::new(StandingSeen {
            inner: self.site.identity(by, c)?,
            seen: Arc::clone(&self.seen),
        }))
    }
    fn board(
        &self,
        by: &tehas_ports::Actor,
        c: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Board + Send>> {
        self.site.board(by, c)
    }
    fn meter(&self) -> Vec<tehas_ports::MeterRow> {
        self.site.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.site.mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.site.marker_text(marker)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Standings {
            site: self.site.until(until),
            seen: Arc::clone(&self.seen),
        })
    }
    fn read_names(&self, text: &str) -> tehas_ports::Got<Vec<tehas_ports::Named>> {
        self.site.read_names(text)
    }
    fn read_page(
        &self,
        page: &tehas_ports::SitePage,
    ) -> tehas_ports::Got<Option<tehas_ports::WebLink>> {
        self.site.read_page(page)
    }
}

/// An identity handle that keeps whose standing it read.
struct StandingSeen {
    inner: Box<dyn tehas_ports::Identity + Send>,
    seen: Arc<std::sync::Mutex<Vec<tehas_ports::AccountId>>>,
}

impl tehas_ports::Reports for StandingSeen {
    fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
        self.inner.take_reports()
    }
}

impl tehas_ports::Identity for StandingSeen {
    fn me(&mut self) -> tehas_ports::Got<tehas_ports::Account> {
        self.inner.me()
    }
    fn standing(&mut self, who: &tehas_ports::AccountId) -> tehas_ports::Got<Standing> {
        self.seen.lock().unwrap().push(who.clone());
        self.inner.standing(who)
    }
    fn account_by_login(
        &mut self,
        login: &tehas_ports::Login,
    ) -> tehas_ports::Got<tehas_ports::Account> {
        self.inner.account_by_login(login)
    }
    fn assignable(&mut self, who: &tehas_ports::AccountId) -> tehas_ports::Got<bool> {
        self.inner.assignable(who)
    }
}

/// The index is read again over passes: each delta reads on from its
/// stored cursor, nothing twice and nothing lost.
#[tokio::test(flavor = "current_thread")]
async fn the_index_pages_its_deltas_over_passes() {
    let mut w = world();
    for n in 10..15 {
        w = w.ticket(n, |t| t.title("A ticket").comment("alice", "A comment."));
    }
    let s = site(&w);
    let said = Said::default();
    let mut index = Index::memory();
    let two = NonZeroU32::new(2).unwrap();
    let (mut tickets, mut comments, mut passes) = (0, 0, 0);
    loop {
        let n = sync(&s, &said, &mut index, "acme-web", two).await.unwrap();
        tickets += n.tickets;
        comments += n.comments;
        passes += 1;
        if !n.more {
            break;
        }
        assert!(passes < 20, "the deltas never ended");
    }
    assert!(passes > 1, "a bound of 2 spreads 6 tickets over passes");
    assert_eq!((tickets, comments), (6, 6));
    for n in [3, 10, 14] {
        assert!(index.holds("acme-web", n, None).unwrap(), "#{n}");
    }
    assert!(said.lines().is_empty());
}

/// A spent budget stops the sync before any row and is said once.
#[tokio::test(flavor = "current_thread")]
async fn a_spent_delta_fails_the_sync_with_one_line() {
    let w = parked(world(), 7, true);
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(T0 + 3600),
    };
    let s = faulty(&w, Op::Tickets(TicketsOp::Delta), spent);
    let said = Said::default();
    let mut index = Index::memory();
    let e = sync(&s, &said, &mut index, "acme-web", DELTA_MAX)
        .await
        .unwrap_err();
    assert!(e.starts_with("the tickets' changes: "), "{e}");
    assert_eq!(said.lines().len(), 1);
    assert!(!index.holds("acme-web", 7, None).unwrap());
}

/// The sig of a stop unlike [`SIG`]'s.
const OTHER_SIG: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The two stops of [`stopped_twice`].
const STOPS: [&str; 2] = ["comment-2", "comment-3"];
/// A factory's own App, as a world and a factory name it.
const BOT: &str = "acme-bot";

/// Ticket 7 approved once and stopped twice, each stop told by `bot`: the
/// second of the sig `sig`, a provider's outage or not.
fn stopped_twice(bot: &str, sig: &str, provider: bool) -> World {
    let w = world();
    let w = if bot == APP {
        w
    } else {
        w.with_account(bot, AccountKind::Bot, Standing::Write)
    };
    w.set_now(At::new(T0));
    let w = w.ticket(7, |t| {
        t.title("Export the table as CSV")
            .text("Add an export.")
            .mark(facts::NEEDS_PERSON)
            .event(
                Happened::Marked(facts::APPROVE),
                Some("alice"),
                Some(At::new(T0)),
            )
    });
    w.set_now(At::new(T0 + 600));
    let w = w.ticket(7, |t| t.comment_marked(bot, "Parked.", vec![park(7)]));
    w.set_now(At::new(T0 + 1200));
    let mut second = ParkMarker::new(BlueprintNo::new(7).unwrap(), Sha256::new(sig).unwrap());
    second.provider = provider;
    let w = w.ticket(7, |t| {
        t.comment_marked(bot, "Parked again.", vec![Marker::Park(second)])
    });
    w.set_now(At::new(T0 + 1800));
    w
}

/// A factory whose bot is `bot`.
fn factory_of(bot: &str) -> Factory {
    Factory {
        bot: if bot == APP {
            APP.into()
        } else {
            format!("{bot}[bot]")
        },
        ..factory()
    }
}

/// The account `by`, the site's word for one that is gone, or none named.
fn editor(w: &World, by: Option<&str>) -> Option<Account> {
    by.map(|l| if l == "ghost" { ghost() } else { who(w, l) })
}

/// A run for the factory of `bot` whose model answers `answer`: the input it
/// was given, what was started, and the report.
async fn run_of(w: &World, bot: &str, answer: &str) -> (String, usize, Report) {
    let s = site(w);
    let index = index_of(&s).await;
    let (model, host) = (canned(answer), Host::default());
    let said = Said::default();
    let report = millwright::run(&s, &said, &model, &index, &factory_of(bot), &host)
        .await
        .unwrap();
    let input = model
        .asked
        .borrow()
        .first()
        .and_then(|a| a.split_once("## The input"))
        .map(|(_, input)| input.to_owned())
        .unwrap_or_default();
    let started = host.asked.borrow().len();
    (input, started, report)
}

/// What a stop says counts only as the factory's bot wrote it. Where another
/// account edited either of the last two, on the list or not, or nobody is
/// named for the edit, nothing starts and the issue goes to a person.
#[tokio::test(flavor = "current_thread")]
async fn a_stop_that_another_account_edited_starts_nothing() {
    for bot in [APP, BOT] {
        // Millwright's own account is another's than a bot of the factory's.
        let another = if bot == APP { "dave" } else { APP };
        for (stop, sig) in STOPS.into_iter().zip([SIG, OTHER_SIG]) {
            for by in [
                Some("dave"),
                Some("alice"),
                Some(another),
                Some("ghost"),
                None,
            ] {
                let what = format!("{bot} {stop} {by:?}");
                let w = stopped_twice(bot, OTHER_SIG, false);
                edited(&w, &CommentId::new(stop), "Parked.", editor(&w, by));
                let (input, started, report) = run_of(&w, bot, RETRY).await;
                assert_eq!(started, 0, "{what}: {report:?}");
                assert_eq!(report.done, [(7, Action::Person)], "{what}");
                assert!(!input.contains(sig), "{what}: {input}");
            }
        }
    }
}

/// One that nobody edited counts, and so does one the bot edited itself.
#[tokio::test(flavor = "current_thread")]
async fn a_stop_only_the_bot_wrote_counts() {
    for bot in [APP, BOT] {
        for by_itself in [false, true] {
            let w = stopped_twice(bot, OTHER_SIG, false);
            if by_itself {
                for stop in STOPS {
                    edited(&w, &CommentId::new(stop), "Parked.", who(&w, bot));
                }
            }
            let (input, started, report) = run_of(&w, bot, RETRY).await;
            assert_eq!(started, 1, "{bot} {by_itself}: {report:?}");
            assert!(input.contains(SIG) && input.contains(OTHER_SIG), "{input}");
        }
    }
}

/// An outage, which needs no past ticket for a start, is read from the last
/// stop as the bot wrote it.
#[tokio::test(flavor = "current_thread")]
async fn an_outage_that_another_account_wrote_starts_nothing() {
    let bare = r#"{"decisions": [{"issue": 7, "action": "retry", "why": "It is over."}]}"#;
    for (by, starts) in [(Some(APP), 1), (Some("dave"), 0), (None, 0)] {
        let w = stopped_twice(APP, OTHER_SIG, true);
        edited(&w, &CommentId::new(STOPS[1]), "Parked.", editor(&w, by));
        let (input, started, report) = run_of(&w, APP, bare).await;
        assert_eq!(started, starts, "{by:?}: {report:?}");
        assert!(
            input.contains(&format!("\"outage\": {}", starts == 1)),
            "{by:?}: {input}"
        );
    }
}

/// The only stop, edited by another account, is asked about as one whose
/// words are not there, and a listed person's answer then starts the issue.
#[tokio::test(flavor = "current_thread")]
async fn the_only_stop_edited_by_another_is_a_persons_to_answer() {
    let w = parked(world(), 7, true);
    w.set_now(At::new(T0 + 700));
    let dave = who(&w, "dave");
    edited(&w, &CommentId::new(STOPS[0]), "Parked.", dave);
    let (input, started, report) = run_of(&w, APP, RETRY).await;
    assert_eq!((input.as_str(), started), ("", 0), "the model is not asked");
    assert_eq!(report.done, [(7, Action::Ask)]);
    let (_, started, report) = run_of(&w, APP, RETRY).await;
    assert_eq!(started, 0, "{report:?}");
    carol_adds(&w, "Start it again as it is.");
    let (_, started, report) = run_of(&w, APP, RETRY).await;
    assert_eq!(started, 1, "{report:?}");
}

/// The numbers of the past tickets the index of `dir` finds by [`SIG`], and
/// what the records' reader says of the one decision: its sig and its end.
fn told_by_the_index(dir: &std::path::Path, bot: &str) -> (Vec<u64>, Option<String>, String) {
    use millwright::Records as _;
    let path = dir.join("tickets.db");
    let index = Index::open(&path).unwrap();
    let mut machine = factory_of(bot).machine();
    machine.bot_id = index.cursor("acme-web", "bot-id").unwrap();
    let found = index
        .precedent("acme-web", 3, Some(SIG), "", &machine, 8)
        .unwrap()
        .iter()
        .map(|f| f.issue)
        .collect();
    let past = index.past("acme-web", &machine, 8).unwrap();
    let mut decisions = millwright::Store::open(&path)
        .unwrap()
        .decisions(&["acme-web".into()], APP, &machine.bot, 8)
        .unwrap();
    assert_eq!((past.len(), decisions.len()), (1, 1));
    let one = decisions.remove(0);
    assert_eq!(past[0].then, one.then, "both readers say the same end");
    (found, one.sig, one.then)
}

/// The index holds the sig of a stop as long as nobody but the bot edited
/// its comment: an edit after the row was kept reaches the row, and every
/// reader of it. The stop itself stays.
#[tokio::test(flavor = "current_thread")]
async fn the_index_keeps_the_sig_only_of_a_stop_the_bot_wrote() {
    for bot in [APP, BOT] {
        for (by, counts) in [
            (Some(bot), true),
            (Some("dave"), false),
            (Some("alice"), false),
            (Some("ghost"), false),
            (None, false),
        ] {
            let what = format!("{bot} {by:?}");
            // Millwright's start, then a stop of the factory's.
            let w = stopped_twice(bot, OTHER_SIG, false);
            FakeSite::new(&w)
                .ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
                .unwrap()
                .note(
                    &key(7),
                    "Retry.",
                    &[marker::decision_marker(7, Action::Retry).unwrap()],
                )
                .unwrap();
            w.set_now(At::new(T0 + 2400));
            let w = w.ticket(7, |t| t.comment_marked(bot, "Parked.", vec![park(7)]));
            w.set_now(At::new(T0 + 3000));
            // The first stop's sig is the last's too: it is edited out of it.
            let dave = who(&w, "dave");
            edited(&w, &CommentId::new(STOPS[0]), "Parked.", dave);

            let dir = testing::TestDir::new("millwright-run-edited-stop");
            let s = site(&w);
            let mut index = Index::open(&dir.join("tickets.db")).unwrap();
            let id = who(&w, bot).id.unwrap();
            index
                .set_bot_id("acme-web", (bot != APP).then(|| id.as_str()))
                .unwrap();
            let said = Said::default();
            sync(&s, &said, &mut index, "acme-web", DELTA_MAX)
                .await
                .unwrap();
            let kept = (vec![7], Some(SIG.to_owned()), "parked again".to_owned());
            assert_eq!(told_by_the_index(&dir, bot), kept, "{what}");

            let last = CommentId::new("comment-5");
            edited(&w, &last, "Parked.", editor(&w, by));
            sync(&s, &said, &mut index, "acme-web", DELTA_MAX)
                .await
                .unwrap();
            // That it stopped again stands, whoever edited the words.
            let left = (Vec::new(), None, "parked again".to_owned());
            let want = if counts { kept } else { left };
            assert_eq!(told_by_the_index(&dir, bot), want, "{what}");
            // The index opened once more says the same.
            drop(index);
            assert_eq!(told_by_the_index(&dir, bot), want, "{what}");
        }
    }
}

/// Ticket 7 asked about and answered by carol, then a later comment of
/// millwright's account with `markers`, which dave edited, and carol's yes.
fn asked_then_edited(bot: &str, markers: &[Marker]) -> World {
    let w = if bot == APP {
        answered_by_carol()
    } else {
        let w = world().with_account(bot, AccountKind::Bot, Standing::Write);
        asked_and_answered_on(w, "carol")
    };
    w.set_now(At::new(T0 + 1000));
    let later = FakeSite::new(&w)
        .ticket_writes(&millwright::BATCH, tehas_ports::Caller::new("test"))
        .unwrap()
        .note(&key(7), "Which columns?", markers)
        .unwrap();
    w.set_now(At::new(T0 + 1060));
    edited(&w, &later.id, "Start it as it is?", who(&w, "dave"));
    carol_adds(&w, "Yes.");
    w
}

/// The accounts whose reply to millwright's question may count.
fn who_may_answer(w: &World, bot: &str) -> Vec<String> {
    let mut f = factory_of(bot);
    if bot != APP {
        f.bot_id = who(w, bot).id;
    }
    let mut board = FakeSite::new(w)
        .board(&millwright::BATCH, tehas_ports::Caller::new("test"))
        .unwrap();
    let item = board
        .work_item(
            &key(7),
            &tehas_ports::BoardAsk::new(tehas_ports::Depth::All),
        )
        .unwrap();
    facts::answer_candidates(&item, &f).into_iter().collect()
}

/// Where the factory has a bot of its own, a park in a later comment of
/// millwright's account that another edited is no word of the factory's: no
/// older question stands in for it, and nothing starts.
#[tokio::test(flavor = "current_thread")]
async fn a_park_in_millwrights_own_comment_excuses_no_edit() {
    for markers in [vec![park(7)], Vec::new()] {
        let w = asked_then_edited(BOT, &markers);
        let (input, started, report) = run_of(&w, BOT, RETRY).await;
        assert_eq!((started, input.as_str()), (0, ""), "{report:?}");
        assert_eq!(report.skipped.get("waiting"), Some(&1), "{report:?}");
        assert!(new_writes(&w)[1..].is_empty(), "{:?}", new_writes(&w));
        assert!(who_may_answer(&w, BOT).is_empty(), "{markers:?}");
    }
}

/// Where the factory's bot is millwright's account, such a comment is the
/// factory's stop, no question. It stands after the question, so the ticket
/// waits for a person. One that carries millwright's mark too is no stop.
#[tokio::test(flavor = "current_thread")]
async fn a_stop_of_a_factory_that_posts_as_millwright_is_no_question() {
    let w = asked_then_edited(APP, &[park(7)]);
    assert_eq!(who_may_answer(&w, APP), ["carol"]);
    let (_, started, report) = run_of(&w, APP, RETRY).await;
    assert_eq!(started, 0);
    assert_eq!(report.skipped.get("waiting"), Some(&1), "{report:?}");

    let asked = marker::asked_marker(facts::NO_PARK_KEY).unwrap();
    let w = asked_then_edited(APP, &[park(7), asked]);
    assert!(who_may_answer(&w, APP).is_empty());
    let (_, started, report) = run_of(&w, APP, RETRY).await;
    assert_eq!(started, 0, "{report:?}");
}

/// One comment of [`told`]: its writer, the markers it carries now, and who
/// edited it, where it was edited at all.
type Told<'a> = (&'a str, Vec<Marker>, Option<Option<&'a str>>);

/// Ticket 7, which alice approved at T0 by `approval`, with `before` written
/// ahead of that and `after` behind it, ten minutes apart. A site hands an
/// edited comment over with the markers its words have now, or with none, so
/// each is seeded as it reads then.
fn told(approval: Mark, before: &[Told<'_>], after: &[Told<'_>]) -> World {
    let w = world().with_account(BOT, AccountKind::Bot, Standing::Write);
    let start = T0 - 600 * before.len() as i64;
    w.set_now(At::new(start));
    let mut w = w.ticket(7, |t| {
        t.title("Export the table as CSV")
            .text("Add an export.")
            .mark(facts::NEEDS_PERSON)
            .event(Happened::Marked(approval), Some("alice"), Some(At::new(T0)))
    });
    let all: Vec<&Told<'_>> = before.iter().chain(after).collect();
    for (i, (by, markers, _)) in all.iter().enumerate() {
        let gap = if i < before.len() { 0 } else { 600 };
        w.set_now(At::new(start + gap + 600 * i as i64));
        w = w.ticket(7, |t| t.comment_marked(by, "Told.", markers.clone()));
    }
    w.set_now(At::new(T0 + 600 * (after.len() as i64 + 1)));
    for (i, (_, _, edit)) in all.iter().enumerate() {
        if let Some(by) = edit {
            let id = CommentId::new(format!("comment-{}", i + 2));
            edited(&w, &id, "Told otherwise.", editor(&w, *by));
        }
    }
    w
}

fn stop_with(sig: &str, provider: bool) -> Vec<Marker> {
    let mut p = ParkMarker::new(BlueprintNo::new(7).unwrap(), Sha256::new(sig).unwrap());
    p.provider = provider;
    vec![Marker::Park(p)]
}

fn decided(action: Action) -> Vec<Marker> {
    vec![marker::decision_marker(7, action).unwrap()]
}

/// A comment of the factory's bot that an account off the list edited, or
/// nobody named, and that reads as no stop may have been one: beside a stop
/// that reads, nothing starts and the issue goes to a person.
#[tokio::test(flavor = "current_thread")]
async fn an_edited_comment_of_the_bot_that_reads_as_no_stop_starts_nothing() {
    let with = |more: Marker| [stop_with(SIG, false), vec![more]].concat();
    let asked = marker::asked_marker(facts::NO_PARK_KEY).unwrap();
    let mut cases: Vec<(Vec<Marker>, Option<&str>)> = [Some("dave"), Some("ghost"), None]
        .map(|by| (Vec::new(), by))
        .to_vec();
    cases.push((vec![park(8)], Some("dave")));
    cases.push((with(asked), Some("dave")));
    cases.push((with(decided(Action::Person).remove(0)), Some("dave")));
    let mut started_on = Vec::new();
    for bot in [APP, BOT] {
        for (markers, by) in &cases {
            let hidden = || (bot, markers.clone(), Some(*by));
            // An outage before it is not the last stop's either.
            let clean = |provider| (bot, stop_with(SIG, provider), None);
            for after in [
                [clean(false), hidden()],
                [hidden(), clean(false)],
                [clean(true), hidden()],
            ] {
                let w = told(facts::APPROVE, &[], &after);
                let (_, started, _) = run_of(&w, bot, RETRY).await;
                if started != 0 {
                    started_on.push(format!("{after:?}"));
                }
            }
        }
    }
    assert!(started_on.is_empty(), "{started_on:#?}");
}

/// The same comment edited by a listed person, who may start the work
/// anyway, or by the bot itself, and one older than the approval and the last
/// two stops, whoever edited it, leave the ticket as it is.
#[tokio::test(flavor = "current_thread")]
async fn an_edit_that_hides_no_stop_changes_nothing() {
    for bot in [APP, BOT] {
        let stop = |sig| (bot, stop_with(sig, false), None);
        let note = |by| (bot, Vec::new(), Some(by));
        for (before, after) in [
            (vec![], vec![stop(SIG), stop(OTHER_SIG)]),
            (vec![], vec![stop(SIG), note(Some("alice"))]),
            (vec![], vec![stop(SIG), note(Some(bot))]),
            (vec![note(Some("dave"))], vec![stop(SIG), stop(OTHER_SIG)]),
            (vec![note(None)], vec![stop(SIG), stop(OTHER_SIG)]),
        ] {
            let w = told(facts::APPROVE, &before, &after);
            let (_, started, report) = run_of(&w, bot, RETRY).await;
            assert_eq!(started, 1, "{bot} {before:?} {after:?}: {report:?}");
        }
    }
}

/// A comment of millwright's that another account edited may have been its
/// start: the count of them is not known, and a person's answer does not make
/// it known.
#[tokio::test(flavor = "current_thread")]
async fn an_edited_decision_may_have_been_a_start() {
    let mut started_on = Vec::new();
    for bot in [APP, BOT] {
        for markers in [Vec::new(), decided(Action::Ask), decided(Action::Person)] {
            for by in [Some("dave"), Some("ghost"), None] {
                let mut after = vec![
                    (bot, stop_with(SIG, false), None),
                    (APP, markers.clone(), Some(by)),
                    (bot, stop_with(OTHER_SIG, false), None),
                ];
                let w = told(facts::APPROVE, &[], &after);
                let (_, started, _) = run_of(&w, bot, RETRY).await;
                if started != 0 {
                    started_on.push(format!("{after:?}"));
                }
                after.push((APP, decided(Action::Ask), None));
                after.push(("carol", Vec::new(), None));
                let w = told(facts::APPROVE, &[], &after);
                let (input, started, _) = run_of(&w, bot, RETRY).await;
                assert!(input.contains("\"by\": \"carol\""), "{input}");
                if started != 0 {
                    started_on.push(format!("answered: {after:?}"));
                }
            }
        }
    }
    assert!(started_on.is_empty(), "{started_on:#?}");
}

/// A person's answer settles the doubt about a stop that was there when the
/// question was asked, and not about one that came after it.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_settles_only_an_older_doubt() {
    let stop = || (BOT, stop_with(SIG, false), None);
    let hidden = || (BOT, Vec::new(), Some(Some("dave")));
    let question = || (APP, decided(Action::Ask), None);
    let answer = || ("carol", Vec::new(), None);
    for (after, starts) in [
        ([stop(), hidden(), question(), answer()], 1),
        ([stop(), question(), answer(), hidden()], 0),
    ] {
        let w = told(facts::APPROVE, &[], &after);
        let (_, started, report) = run_of(&w, BOT, RETRY).await;
        assert_eq!(started, starts, "{after:?}: {report:?}");
    }
}

/// Two stops of one sig are the same also where they were edited: the script
/// asks nothing about them, and an answer does not start the issue.
#[tokio::test(flavor = "current_thread")]
async fn two_edited_stops_of_one_sig_are_a_persons() {
    for bot in [APP, BOT] {
        let stop = || (bot, stop_with(SIG, false), Some(Some("dave")));
        let mut after = vec![stop(), stop()];
        for _ in 0..2 {
            let w = told(facts::APPROVE, &[], &after);
            let (_, started, report) = run_of(&w, bot, RETRY).await;
            assert_eq!(started, 0, "{bot}: {report:?}");
            assert_eq!(report.done, [(7, Action::Person)], "{bot}");
            after.push((APP, decided(Action::Ask), None));
            after.push(("carol", Vec::new(), None));
        }
    }
}

/// The script's question says what is so: a stop whose marker does not count
/// is not one without a marker.
#[tokio::test(flavor = "current_thread")]
async fn the_question_about_an_edited_stop_says_it_was_edited() {
    for (markers, says) in [
        (vec![park(7)], facts::EDITED_PARK_QUESTION),
        (Vec::new(), facts::NO_PARK_QUESTION),
    ] {
        let w = told(facts::APPROVE, &[], &[(APP, markers, Some(Some("dave")))]);
        let (_, _, report) = run_of(&w, APP, RETRY).await;
        assert_eq!(report.done, [(7, Action::Ask)]);
        let writes = writes(&w);
        let (_, text, _) = note_of(&writes[0]).expect("a note");
        assert!(text.contains(says), "{text}");
    }
}

/// The issue is read again before the act: a start that a stop edited while
/// the model read does not allow any more is not made.
#[tokio::test(flavor = "current_thread")]
async fn a_stop_edited_while_the_model_reads_is_not_started_on() {
    for by in [Some("dave"), None] {
        let w = stopped_twice(APP, OTHER_SIG, false);
        let s = site(&w);
        let index = index_of(&s).await;
        let mut model = canned(RETRY);
        let meanwhile = w.clone();
        model.meanwhile = Box::new(move || {
            let by = editor(&meanwhile, by);
            edited(&meanwhile, &CommentId::new(STOPS[1]), "Parked.", by);
        });
        let host = Host::default();
        let report = run(&s, &model, &index, &host).await.0.unwrap();
        assert!(host.asked.borrow().is_empty(), "{by:?}: {report:?}");
        assert!(writes(&w).is_empty(), "{by:?}");
        assert_eq!(report.changed, [7], "{by:?}");
    }
}

/// An edited comment of millwright's may have been a start as far back as
/// the approval, though two stops that read stand after it.
#[tokio::test(flavor = "current_thread")]
async fn an_edited_decision_before_the_last_two_stops_may_have_been_a_start() {
    for bot in [APP, BOT] {
        let after = [
            (APP, Vec::new(), Some(Some("dave"))),
            (bot, stop_with(SIG, false), None),
            (bot, stop_with(OTHER_SIG, false), None),
        ];
        let w = told(facts::APPROVE, &[], &after);
        let (_, started, report) = run_of(&w, bot, RETRY).await;
        assert_eq!(started, 0, "{bot}: {report:?}");
    }
}

/// The sync writes no sig of an edited stop: the index it wrote, still open,
/// finds no ticket by it.
#[tokio::test(flavor = "current_thread")]
async fn a_sync_writes_no_sig_of_an_edited_stop() {
    for (edit, found) in [
        (None, vec![7]),
        (Some(Some("dave")), Vec::new()),
        (Some(None), Vec::new()),
    ] {
        let w = told(facts::APPROVE, &[], &[(APP, stop_with(SIG, false), edit)]);
        let index = index_of(&site(&w)).await;
        let got = index
            .precedent("acme-web", 3, Some(SIG), "", &factory().machine(), 8)
            .unwrap();
        let got: Vec<u64> = got.iter().map(|f| f.issue).collect();
        assert_eq!(got, found, "{edit:?}");
    }
}

/// Where no reply can start the issue, for the starts are not counted, the
/// question and the note say that a person's mark does. Elsewhere the
/// question offers the start.
#[tokio::test(flavor = "current_thread")]
async fn the_words_say_what_starts_an_issue_whose_starts_are_not_known() {
    let offers = "reply so, and millwright starts it from the host";
    let marks = "a person applies `tehas:ready`";
    let hidden = |by| (by, Vec::new(), Some(Some("dave")));
    // The bot's comment is millwright's own where they are one account.
    for (bot, says, not) in [(APP, marks, offers), (BOT, offers, marks)] {
        let w = told(facts::APPROVE, &[], &[hidden(bot)]);
        let (_, _, report) = run_of(&w, bot, RETRY).await;
        assert_eq!(report.done, [(7, Action::Ask)]);
        let writes = writes(&w);
        let (_, text, _) = note_of(&writes[0]).expect("a note");
        assert!(text.contains(says) && !text.contains(not), "{bot}: {text}");
    }

    let only = "only a person's `tehas:ready` starts it again";
    for (by, says) in [(APP, true), (BOT, false)] {
        let stop = (BOT, stop_with(SIG, false), None);
        let w = told(facts::APPROVE, &[], &[stop, hidden(by)]);
        let (input, _, report) = run_of(&w, BOT, RETRY).await;
        assert_eq!(report.done, [(7, Action::Person)]);
        assert_eq!(input.contains(only), says, "{by}: {input}");
        let writes = writes(&w);
        let (_, text, _) = note_of(&writes[0]).expect("a note");
        assert_eq!(text.contains(only), says, "{by}: {text}");
    }
}
