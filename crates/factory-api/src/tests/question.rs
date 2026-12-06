//! `tehas question`: the arguments the handle runs, the question read from
//! tehas's vendored samples (`api/question.sample.json`,
//! `api/question.plan.json`) and its exits as outcomes.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use crate::factory::{
    Backend, Choice, Factory, Offered, Output, QuestionKind, QuestionOutcome, question_args,
};

const PARK: &str = include_str!("../../../../vendor/tehas/api/question.sample.json");
const PLAN: &str = include_str!("../../../../vendor/tehas/api/question.plan.json");
const SCHEMA: &str = include_str!("../../../../vendor/tehas/api/question.schema.json");

/// Records each command and answers with what it was given.
struct Fake {
    ran: Mutex<Vec<Vec<String>>>,
}

impl Backend for Fake {
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        assert_eq!(factory, "acme-web");
        self.ran.lock().unwrap().push(args.to_vec());
        async {
            Ok(Output {
                status: Some(0),
                stdout: PARK.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
            })
        }
    }
}

fn now<F: Future>(f: F) -> F::Output {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake answers at once"),
    }
}

fn out(status: Option<i32>, stdout: &str) -> Output {
    Output {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: "why".to_owned(),
        stderr_bytes: 0,
    }
}

fn read(stdout: &str) -> Result<QuestionOutcome, String> {
    QuestionOutcome::read(12, &out(Some(0), stdout))
}

/// The handle runs `question <n> --json`, and nothing for an issue number
/// tehas would refuse.
#[test]
fn the_handle_asks_for_the_issue_s_question() {
    let fake = Fake {
        ran: Mutex::new(Vec::new()),
    };
    let f = Factory::new(&fake, "acme-web");
    let printed = now(f.question(12).expect("an issue number").run()).unwrap();
    assert_eq!(
        fake.ran.lock().unwrap().as_slice(),
        [["question", "12", "--json"]]
    );
    assert!(matches!(
        QuestionOutcome::read(12, &printed),
        Ok(QuestionOutcome::Waits { .. })
    ));
    assert!(f.question(0).is_none());
    assert!(f.question(crate::ISSUE_MAX + 1).is_none());
    assert_eq!(fake.ran.lock().unwrap().len(), 1);
    assert_eq!(
        question_args(crate::ISSUE_MAX).unwrap(),
        ["question", "999999999", "--json"]
    );
}

/// Both samples read, each choice as the word `tehas answer` takes, in the
/// order tehas lists them.
#[test]
fn the_samples_read_with_their_choices_in_order() {
    let Ok(QuestionOutcome::Waits { question: q }) = read(PARK) else {
        panic!("the stop's sample reads");
    };
    assert_eq!((q.issue(), q.id(), q.kind()), (12, 2, QuestionKind::Park));
    assert_eq!(q.comment(), Some(4003), "the comment that asked it");
    assert_eq!(q.asked_at().to_rfc3339(), "2026-10-17T14:00:20+00:00");
    let offered = |q: &crate::factory::Question| -> Vec<(String, Choice)> {
        q.choices()
            .iter()
            .map(|c| (c.label().to_owned(), c.choice().clone()))
            .collect()
    };
    assert_eq!(
        offered(&q),
        [
            (
                "Retry with the issue and all its comments".to_owned(),
                Choice::Retry
            ),
            (
                "Retry with the issue text only".to_owned(),
                Choice::RetryText
            ),
            ("Leave it parked".to_owned(), Choice::Park),
        ]
    );
    let Ok(QuestionOutcome::Waits { question: p }) = read(PLAN) else {
        panic!("the planning question's sample reads");
    };
    assert_eq!((p.id(), p.kind()), (1, QuestionKind::Plan));
    assert_eq!(
        offered(&p),
        [
            ("Adopt all".to_owned(), Choice::Option(1)),
            ("Update this issue".to_owned(), Choice::Update),
            ("End this planning session".to_owned(), Choice::End),
        ]
    );
    // The schema requires what the type reads, and its choice pattern is
    // the words `Choice::from_word` takes.
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    assert_eq!(
        schema["required"],
        serde_json::json!(["api", "issue", "question"])
    );
    let question = &schema["properties"]["question"];
    assert_eq!(
        question["required"],
        serde_json::json!(["id", "kind", "askedAt", "choices"])
    );
    assert_eq!(
        question["properties"]["kind"]["enum"],
        serde_json::json!(["park", "plan"])
    );
    let item = &question["properties"]["choices"]["items"];
    assert_eq!(item["required"], serde_json::json!(["label", "choice"]));
    assert_eq!(
        item["properties"]["choice"]["pattern"],
        "^(retry|retry-text|park|update|end|option:([1-9]|1[0-9]|20))$"
    );
}

/// Exit 3 is nothing waiting; every other exit but 0 is an error, never a
/// question.
#[test]
fn each_exit_is_an_outcome_or_an_error() {
    assert_eq!(
        QuestionOutcome::read(12, &out(Some(3), "")),
        Ok(QuestionOutcome::NothingWaits)
    );
    for status in [Some(1), Some(2), Some(64), Some(78), Some(-1), None] {
        assert!(
            QuestionOutcome::read(12, &out(status, PARK)).is_err(),
            "{status:?}"
        );
    }
    assert!(QuestionOutcome::read(12, &out(Some(0), "")).is_err());
    assert!(QuestionOutcome::read(13, &out(Some(0), PARK)).is_err());
}

/// What does not fit the schema, or is not one question's, does not read;
/// a field tehas adds does.
#[test]
fn a_question_off_the_schema_does_not_read() {
    let sample: serde_json::Value = serde_json::from_str(PLAN).unwrap();
    let changed = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = sample.clone();
        f(&mut v);
        read(&v.to_string())
    };
    assert!(changed(&|v| v["later"] = serde_json::json!(1)).is_ok());
    assert!(changed(&|v| v["question"]["later"] = serde_json::json!(1)).is_ok());
    assert!(changed(&|v| v["question"]["choices"] = serde_json::json!([])).is_ok());
    for field in ["api", "issue", "question"] {
        let gone = changed(&|v| {
            v.as_object_mut().unwrap().remove(field);
        });
        assert!(gone.is_err(), "{field}");
    }
    for field in ["id", "kind", "askedAt", "choices"] {
        let gone = changed(&|v| {
            v["question"].as_object_mut().unwrap().remove(field);
        });
        assert!(gone.is_err(), "question.{field}");
    }
    for field in ["label", "choice"] {
        let gone = changed(&|v| {
            v["question"]["choices"][0]
                .as_object_mut()
                .unwrap()
                .remove(field);
        });
        assert!(gone.is_err(), "choices[].{field}");
    }
    for (path, value) in [
        ("/api", serde_json::json!(2)),
        ("/issue", serde_json::json!(13)),
        ("/question/id", serde_json::json!(0)),
        ("/question/kind", serde_json::json!(1)),
        ("/question/askedAt", serde_json::json!("yesterday")),
        ("/question/choices/0/label", serde_json::json!("")),
        ("/question/choices/0/choice", serde_json::json!("text")),
        ("/question/choices/0/choice", serde_json::json!("option:21")),
        ("/question/choices/0/choice", serde_json::json!("Adopt all")),
        // A stop's choice in a planning question, and a choice twice.
        ("/question/choices/0/choice", serde_json::json!("retry")),
        ("/question/choices/0/choice", serde_json::json!("end")),
    ] {
        assert!(
            changed(&|v| *v.pointer_mut(path).unwrap() = value.clone()).is_err(),
            "{path} = {value}"
        );
    }
}

/// A question of a kind industry does not know, as tehas would print one
/// with a made-up kind and its own words, reads whole (docs/contract.md,
/// "Rules for readers and writers"): its kind as `QuestionKind::Unknown`,
/// its issue, id, comment and time as given, and no choice, so nothing is
/// pressed for it. It goes over the gate as `unknown` and reads back the
/// same. Its other fields keep their checks.
#[test]
fn a_question_of_a_kind_industry_does_not_know_reads_with_no_choice() {
    let mut v: serde_json::Value = serde_json::from_str(PARK).unwrap();
    v["question"]["kind"] = serde_json::json!("survey");
    *v.pointer_mut("/question/choices").unwrap() = serde_json::json!([
        {"label": "Five stars", "choice": "rate:5"},
        {"label": "Leave it parked", "choice": "park"},
        {"label": "", "choice": "rate:5"},
        // Not in version 1's shape at all: passed over all the same.
        {"stars": 5},
        "rate:5",
        [1, 2],
        null,
    ]);
    let Ok(QuestionOutcome::Waits { question: q }) = read(&v.to_string()) else {
        panic!("a question of a made-up kind reads");
    };
    assert_eq!(
        (q.issue(), q.id(), q.kind()),
        (12, 2, QuestionKind::Unknown)
    );
    assert_eq!(q.comment(), Some(4003), "the comment whose text is drawn");
    assert!(q.choices().is_empty());
    // The gate's copy: written as `unknown`, read back the same, and a
    // choice put into it there is passed over too.
    let o = QuestionOutcome::Waits { question: q };
    let text = serde_json::to_string(&o).unwrap();
    assert!(text.contains(r#""kind":"unknown""#), "{text}");
    assert_eq!(serde_json::from_str::<QuestionOutcome>(&text).unwrap(), o);
    let mut back: serde_json::Value = serde_json::from_str(&text).unwrap();
    back["question"]["kind"] = serde_json::json!("survey");
    *back.pointer_mut("/question/choices").unwrap() =
        serde_json::json!([{"label": "Five stars", "choice": "rate:5"}]);
    assert_eq!(serde_json::from_value::<QuestionOutcome>(back).unwrap(), o);
    for (path, value) in [
        ("/issue", serde_json::json!(13)),
        ("/question/id", serde_json::json!(0)),
        ("/question/comment", serde_json::json!(0)),
        ("/question/askedAt", serde_json::json!("yesterday")),
        // The choices stay a list, whatever its items.
        ("/question/choices", serde_json::json!({"rate": 5})),
    ] {
        let mut w = v.clone();
        *w.pointer_mut(path).unwrap() = value.clone();
        assert!(read(&w.to_string()).is_err(), "{path} = {value}");
    }
    // And every field the schema requires of a question, its choices among
    // them, stays required.
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    let required = schema["properties"]["question"]["required"]
        .as_array()
        .unwrap();
    assert_eq!(required.len(), 4);
    for field in required {
        let mut w = v.clone();
        w["question"]
            .as_object_mut()
            .unwrap()
            .remove(field.as_str().unwrap());
        assert!(read(&w.to_string()).is_err(), "no {field}");
    }
    // A known kind takes no item out of version 1's shape.
    for item in [
        serde_json::json!({"stars": 5}),
        serde_json::json!("park"),
        serde_json::json!(null),
    ] {
        let mut w: serde_json::Value = serde_json::from_str(PARK).unwrap();
        w.pointer_mut("/question/choices")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(item.clone());
        assert!(read(&w.to_string()).is_err(), "{item}");
    }
}

/// The outcome goes over the gate as JSON and reads back the same; a choice
/// that is not a word does not.
#[test]
fn an_outcome_reads_back_as_it_was_written() {
    let waits = read(PLAN).unwrap();
    for o in [waits, QuestionOutcome::NothingWaits] {
        let text = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<QuestionOutcome>(&text).unwrap(), o);
    }
    assert_eq!(
        serde_json::to_string(&QuestionOutcome::NothingWaits).unwrap(),
        r#"{"outcome":"nothing-waits"}"#
    );
    let text = serde_json::to_string(&read(PARK).unwrap()).unwrap();
    assert!(
        text.starts_with(r#"{"outcome":"waits","question":{"issue":12,"#),
        "{text}"
    );
    assert!(text.contains(r#""choice":"retry-text""#), "{text}");
    let bad = text.replace(r#""choice":"park""#, r#""choice":"tick""#);
    assert!(serde_json::from_str::<QuestionOutcome>(&bad).is_err());
    // A question read back from the gate passes the same checks as one
    // read from tehas: none is made that skips them.
    let back = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        f(&mut v);
        serde_json::from_value::<QuestionOutcome>(v)
    };
    assert!(back(&|_| {}).is_ok());
    for (path, value) in [
        ("/question/issue", serde_json::json!(0)),
        ("/question/id", serde_json::json!(0)),
        ("/question/kind", serde_json::json!("plan")),
        ("/question/choices/0/label", serde_json::json!("")),
        ("/question/choices/1/choice", serde_json::json!("retry")),
    ] {
        assert!(
            back(&|v| *v.pointer_mut(path).unwrap() = value.clone()).is_err(),
            "{path} = {value}"
        );
    }
    let offered: Offered =
        serde_json::from_str(r#"{"label": "Leave it parked", "choice": "park"}"#).unwrap();
    assert_eq!(
        (offered.label(), offered.choice()),
        ("Leave it parked", &Choice::Park)
    );
}

/// `question` is a word industry reads where a factory has it, and tehas
/// lists it in the vendored `api/features.txt` and in what `tehas api
/// --json` printed.
#[test]
fn question_is_a_needed_feature_word_of_the_vendored_list() {
    const FEATURES: &str = include_str!("../../../../vendor/tehas/api/features.txt");
    const API_SAMPLE: &str = include_str!("../../../../vendor/tehas/api/api.sample.json");
    assert!(FEATURES.lines().any(|l| l == crate::QUESTION));
    assert!(crate::NEEDED.contains(&crate::QUESTION));
    assert!(!crate::OPTIONAL.contains(&crate::QUESTION));
    let api = crate::Api::parse(API_SAMPLE).unwrap();
    assert!(api.has(crate::QUESTION));
}
