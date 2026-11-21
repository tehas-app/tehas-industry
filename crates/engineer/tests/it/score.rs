//! Scoring a cycle with the two models as fakes, against the shipped
//! rubrics, into the store.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;

use engineer::decide::Pull;
use engineer::score::{self, Keep, Part, Record};
use engineer::store::Store;
use model_client::{Prompt, Reply};
use rubrics::{Rubric, RubricSet};
use serde_json::{Value, json};
use testing::TestDir;

const NOW: i64 = 1_800_000_000;
const FACTORY: &str = "acme-web";
const PR: u64 = 12;

/// A model that gives its answers in turn, each costing 100 tokens, and
/// keeps every question. An `Err` is a model that does not answer.
struct FakeModel {
    name: &'static str,
    answers: RefCell<VecDeque<Result<String, String>>>,
    asked: RefCell<Vec<(String, Value)>>,
}

impl FakeModel {
    fn new(name: &'static str, answers: &[Result<&str, &str>]) -> FakeModel {
        FakeModel {
            name,
            answers: RefCell::new(
                answers
                    .iter()
                    .map(|a| a.map(str::to_owned).map_err(str::to_owned))
                    .collect(),
            ),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<(String, Value)> {
        self.asked.borrow().clone()
    }
}

impl Prompt for FakeModel {
    fn name(&self) -> &str {
        self.name
    }

    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, String> {
        let schema = schema
            .expect("the engineer constrains every answer")
            .clone();
        self.asked.borrow_mut().push((ask.to_owned(), schema));
        let next = self
            .answers
            .borrow_mut()
            .pop_front()
            .expect("the model was asked more than the test gave");
        next.map(|text| Reply { text, tokens: 100 })
    }
}

fn rubrics() -> RubricSet {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/industrial-engineer/rubrics");
    RubricSet::from_files(testing::read_files(&dir, rubrics::is_rubric_file).unwrap()).unwrap()
}

fn verbosity(set: &RubricSet) -> &Rubric {
    &set.rubrics()
        .iter()
        .find(|(_, r)| r.name == "Verbosity")
        .unwrap()
        .1
}

fn record() -> Record {
    Record {
        parts: vec![
            Part {
                id: "pr.body".to_owned(),
                text: "Adds the export button. Tested by hand.".to_owned(),
            },
            Part {
                id: "step.3".to_owned(),
                text: "review: approved".to_owned(),
            },
            Part {
                id: "log.40".to_owned(),
                text: "cargo test: 12 passed".to_owned(),
            },
        ],
    }
}

fn keep() -> Keep {
    Keep {
        rubric_commit: "abc123".to_owned(),
        context: json!({"tehas": "v0.25.5", "traits_at_scoring": "lang=rust"}),
        run_seconds: Some(900),
        tokens: Some(40_000),
    }
}

/// A store holding one queued cycle.
fn store(dir: &TestDir) -> Store {
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    let pull = Pull {
        number: PR,
        url: format!("https://github.com/acme/web/pull/{PR}"),
        head: "tehas/issue-5".to_owned(),
        author: "tehas-bot[bot]".to_owned(),
        merged_at: NOW - 600,
    };
    s.record_read(FACTORY, &[(pull, 5)], NOW - 600, NOW - 500)
        .unwrap();
    s.queue(FACTORY, PR, "s-1").unwrap();
    s
}

const PROPORTIONATE: &str = r#"{"label": "proportionate", "evidence": [
    {"pointer": "pr.body", "sentence": "The body says what changed in two sentences."},
    {"pointer": "log.40", "sentence": "The tests it names passed."}]}"#;

#[tokio::test(flavor = "current_thread")]
async fn a_checked_score_is_kept_with_its_evidence_and_models() {
    let dir = TestDir::new("engineer-score-checked");
    let mut s = store(&dir);
    let set = rubrics();
    let scorer = FakeModel::new("arex-2", &[Ok(PROPORTIONATE)]);
    let checker = FakeModel::new(
        "checker-1",
        &[Ok(r#"{"verdicts": ["supported", "not supported"]}"#)],
    );
    let n = score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap();
    assert_eq!(n, 1);

    let scores = s.scores(FACTORY, PR).unwrap();
    assert_eq!(scores.len(), 1);
    let sc = &scores[0];
    assert_eq!(sc.rubric, "Verbosity");
    assert_eq!(sc.rubric_commit, "abc123");
    assert_eq!(sc.label.as_deref(), Some("proportionate"));
    assert_eq!((sc.score, sc.passed), (Some(1.0), Some(true)));
    assert_eq!(sc.state, "checked");
    assert_eq!(
        sc.reason,
        "Verbosity: proportionate. The body says what changed in two sentences (pr.body)."
    );
    let evidence: Value = serde_json::from_str(&sc.evidence).unwrap();
    assert_eq!(evidence[0]["supported"], true);
    assert_eq!(evidence[1]["supported"], false);
    assert_eq!(sc.score_model.as_deref(), Some("arex-2"));
    assert_eq!(sc.check_model.as_deref(), Some("checker-1"));
    assert_eq!(s.cycle(FACTORY, PR).unwrap().unwrap().state, "scored");
    assert_eq!(s.spent(score::day(NOW)).unwrap(), 200);

    // The scorer's answer is held to the rubric's labels and the record's
    // parts.
    let (_, schema) = &scorer.asked()[0];
    assert_eq!(
        schema["properties"]["label"]["enum"],
        json!(["proportionate", "verbose", "terse"])
    );
    assert_eq!(
        schema["properties"]["evidence"]["items"]["properties"]["pointer"]["enum"],
        json!(["pr.body", "step.3", "log.40"])
    );
    // The checker sees each piece with the part it names, and nothing else
    // of the record or of the scorer's question.
    let (ask, schema) = &checker.asked()[0];
    assert!(ask.contains("Adds the export button."), "{ask}");
    assert!(ask.contains("cargo test: 12 passed"), "{ask}");
    assert!(!ask.contains("review: approved"), "{ask}");
    assert!(!ask.contains("Each part starts with its pointer"), "{ask}");
    assert_eq!(schema["properties"]["verdicts"]["maxItems"], 2);
}

#[tokio::test(flavor = "current_thread")]
async fn a_score_with_too_little_support_is_disputed() {
    let dir = TestDir::new("engineer-score-disputed");
    let mut s = store(&dir);
    let set = rubrics();
    let scorer = FakeModel::new("arex-2", &[Ok(PROPORTIONATE)]);
    let checker = FakeModel::new(
        "checker-1",
        &[Ok(r#"{"verdicts": ["not supported", "not supported"]}"#)],
    );
    score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap();
    let sc = &s.scores(FACTORY, PR).unwrap()[0];
    assert_eq!(sc.state, "disputed");
    assert_eq!(
        sc.reason,
        "Verbosity: proportionate, disputed: 0 of 2 pieces of evidence held up."
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_that_does_not_parse_is_asked_for_once_more() {
    let dir = TestDir::new("engineer-score-retry");
    let mut s = store(&dir);
    let set = rubrics();
    let scorer = FakeModel::new("arex-2", &[Ok("I think it was fine."), Ok(PROPORTIONATE)]);
    let checker = FakeModel::new(
        "checker-1",
        &[
            Ok(r#"{"verdicts": ["supported"]}"#),
            Ok(r#"{"verdicts": ["supported", "supported"]}"#),
        ],
    );
    score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap();
    let asked = scorer.asked();
    assert_eq!(asked.len(), 2);
    assert!(
        asked[1]
            .0
            .contains("could not be read: the answer holds no JSON object"),
        "{}",
        asked[1].0
    );
    assert!(checker.asked()[1].0.contains("1 verdicts for 2"));
    assert_eq!(s.scores(FACTORY, PR).unwrap()[0].state, "checked");
    assert_eq!(s.spent(score::day(NOW)).unwrap(), 400);
}

#[tokio::test(flavor = "current_thread")]
async fn two_bad_labels_are_unscored_no_label_and_the_checker_is_not_asked() {
    let dir = TestDir::new("engineer-score-nolabel");
    let mut s = store(&dir);
    let set = rubrics();
    let bad = r#"{"label": "great", "evidence": [{"pointer": "pr.body", "sentence": "s"}]}"#;
    let scorer = FakeModel::new("arex-2", &[Ok(bad), Ok(bad)]);
    let checker = FakeModel::new("checker-1", &[]);
    score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap();
    assert!(checker.asked().is_empty());
    let sc = &s.scores(FACTORY, PR).unwrap()[0];
    assert_eq!(
        (sc.state.as_str(), sc.reason.as_str()),
        ("unscored", "no label")
    );
    assert_eq!((sc.label.clone(), sc.score, sc.passed), (None, None, None));
    assert_eq!(sc.evidence, "[]");
    assert_eq!(s.cycle(FACTORY, PR).unwrap().unwrap().state, "scored");
}

#[tokio::test(flavor = "current_thread")]
async fn two_bad_checks_are_unscored_no_check() {
    let dir = TestDir::new("engineer-score-nocheck");
    let mut s = store(&dir);
    let set = rubrics();
    let scorer = FakeModel::new("arex-2", &[Ok(PROPORTIONATE)]);
    let checker = FakeModel::new("checker-1", &[Ok("yes"), Ok("yes")]);
    score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap();
    let sc = &s.scores(FACTORY, PR).unwrap()[0];
    assert_eq!(
        (sc.state.as_str(), sc.reason.as_str()),
        ("unscored", "no check")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_model_that_does_not_answer_writes_nothing_and_leaves_the_cycle_queued() {
    let dir = TestDir::new("engineer-score-down");
    let mut s = store(&dir);
    let set = rubrics();
    let all: Vec<&Rubric> = set.rubrics().iter().map(|(_, r)| r).collect();
    assert!(all.len() > 1);
    // The first rubric scores; the checker is down on the second.
    let first_label = &all[0].labels[0].value;
    let first = format!(
        r#"{{"label": "{first_label}", "evidence": [{{"pointer": "step.3", "sentence": "s"}}]}}"#
    );
    let second_label = &all[1].labels[0].value;
    let second = format!(
        r#"{{"label": "{second_label}", "evidence": [{{"pointer": "step.3", "sentence": "s"}}]}}"#
    );
    let scorer = FakeModel::new("arex-2", &[Ok(&first), Ok(&second)]);
    let checker = FakeModel::new(
        "checker-1",
        &[
            Ok(r#"{"verdicts": ["supported"]}"#),
            Err("the gateway answered 502 for checker-1"),
        ],
    );
    let err = score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &all,
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap_err();
    assert!(err.contains("502"), "{err}");
    assert!(err.contains(&all[1].name), "{err}");
    assert!(s.scores(FACTORY, PR).unwrap().is_empty());
    assert_eq!(s.cycle(FACTORY, PR).unwrap().unwrap().state, "queued");
    // What it spent still counts against the day.
    assert_eq!(s.spent(score::day(NOW)).unwrap(), 300);
}

#[tokio::test(flavor = "current_thread")]
async fn one_model_never_checks_its_own_scores() {
    let dir = TestDir::new("engineer-score-same");
    let mut s = store(&dir);
    let set = rubrics();
    let scorer = FakeModel::new("arex-2", &[]);
    let checker = FakeModel::new("arex-2", &[]);
    let err = score::score_cycle(
        &mut s,
        &scorer,
        &checker,
        FACTORY,
        PR,
        &[verbosity(&set)],
        &record(),
        &keep(),
        NOW,
    )
    .await
    .unwrap_err();
    assert!(err.contains("must differ"), "{err}");
    assert!(scorer.asked().is_empty());
    assert_eq!(s.cycle(FACTORY, PR).unwrap().unwrap().state, "queued");
}

#[tokio::test(flavor = "current_thread")]
async fn a_cycle_is_scored_once() {
    let dir = TestDir::new("engineer-score-once");
    let mut s = store(&dir);
    let set = rubrics();
    let run = async |s: &mut Store| {
        let scorer = FakeModel::new("arex-2", &[Ok(PROPORTIONATE)]);
        let checker = FakeModel::new(
            "checker-1",
            &[Ok(r#"{"verdicts": ["supported", "supported"]}"#)],
        );
        score::score_cycle(
            s,
            &scorer,
            &checker,
            FACTORY,
            PR,
            &[verbosity(&set)],
            &record(),
            &keep(),
            NOW,
        )
        .await
    };
    run(&mut s).await.unwrap();
    let err = run(&mut s).await.unwrap_err();
    assert!(err.contains("is not queued"), "{err}");
    assert_eq!(s.scores(FACTORY, PR).unwrap().len(), 1);
}
