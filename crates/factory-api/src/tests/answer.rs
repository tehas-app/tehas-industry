//! `tehas answer`: the arguments the handle runs, the answer read from
//! tehas's vendored samples (`api/answer.sample.json`, `api/answer.option.json`,
//! `api/answer.plugin.json`) and each exit status as a named outcome.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use crate::factory::{
    AnswerAsk, AnswerOutcome, Answered, Backend, Choice, ChoiceWord, Factory, LOGIN_MAX,
    OPTION_MAX, Output, QuestionKind, TEXT_MAX,
};

const SAMPLE: &str = include_str!("../../../../vendor/tehas/api/answer.sample.json");
const OPTION: &str = include_str!("../../../../vendor/tehas/api/answer.option.json");
const PLUGIN: &str = include_str!("../../../../vendor/tehas/api/answer.plugin.json");
const SCHEMA: &str = include_str!("../../../../vendor/tehas/api/answer.schema.json");
const API_MD: &str = include_str!("../../../../vendor/tehas/host/docs/api.md");

/// Records each command, with its standard input when it has one, and
/// answers with what it was given.
struct Fake {
    ran: Mutex<Vec<Vec<String>>>,
    inputs: Mutex<Vec<Option<Vec<u8>>>>,
    answer: Output,
}

impl Fake {
    fn answering(status: i32, stdout: &str) -> Fake {
        Fake {
            ran: Mutex::new(Vec::new()),
            inputs: Mutex::new(Vec::new()),
            answer: Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
            },
        }
    }
}

impl Backend for Fake {
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        assert_eq!(factory, "acme-web");
        self.ran.lock().unwrap().push(args.to_vec());
        self.inputs.lock().unwrap().push(None);
        let out = self.answer.clone();
        async move { Ok(out) }
    }

    fn run_input(
        &self,
        factory: &str,
        args: &[String],
        input: &[u8],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        assert_eq!(factory, "acme-web");
        self.ran.lock().unwrap().push(args.to_vec());
        self.inputs.lock().unwrap().push(Some(input.to_vec()));
        let out = self.answer.clone();
        async move { Ok(out) }
    }
}

fn now<F: Future>(f: F) -> F::Output {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake answers at once"),
    }
}

fn ask(issue: u64, choice: Choice) -> AnswerAsk {
    AnswerAsk::new(issue, choice, "alice").expect("an answer tehas takes")
}

/// The handle runs the verb with the choice as a word, or the file with
/// `--text`, `--by` and `--json` last.
#[test]
fn the_handle_runs_the_answer_asked() {
    let fake = Fake::answering(0, SAMPLE);
    let f = Factory::new(&fake, "acme-web");
    let cases = [
        (Choice::Retry, vec!["retry"]),
        (Choice::RetryText, vec!["retry-text"]),
        (Choice::Park, vec!["park"]),
        (Choice::Option(2), vec!["option:2"]),
        (Choice::Update, vec!["update"]),
        (Choice::End, vec!["end"]),
        (Choice::Text("Yes, both.".to_owned()), vec!["--text", "-"]),
    ];
    for (choice, words) in cases {
        let text = matches!(choice, Choice::Text(_));
        now(f.answer(&ask(12, choice)).run()).unwrap();
        let mut want = vec!["answer", "12"];
        want.extend(words);
        want.extend(["--by", "alice", "--json"]);
        assert_eq!(fake.ran.lock().unwrap().last().unwrap(), &want);
        // The words go on standard input alone, never in the arguments; every
        // other answer runs with none.
        let input = fake.inputs.lock().unwrap().last().unwrap().clone();
        assert_eq!(input, text.then(|| b"Yes, both.".to_vec()));
    }
    assert!(
        fake.ran
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .all(|a| !a.contains("Yes"))
    );
}

/// The words' bound is the one tehas names, once, in its api.md: empty or
/// past it, nothing is built.
#[test]
fn the_words_are_bound_as_tehas_binds_them() {
    let section = API_MD
        .split("\n## tehas answer\n")
        .nth(1)
        .and_then(|t| t.split("\n## ").next())
        .expect("api.md has tehas answer");
    let line = section
        .lines()
        .find(|l| l.starts_with("| `--text -`"))
        .expect("api.md names --text -");
    assert!(line.contains("At most 1 MiB, as a file"), "{line}");
    assert!(line.contains("empty input or more stops with 64"), "{line}");
    assert_eq!(TEXT_MAX, 1024 * 1024);
    let words = |n: usize| AnswerAsk::new(12, Choice::Text("a".repeat(n)), "alice");
    assert!(words(0).is_none());
    assert!(words(1).is_some());
    assert!(words(TEXT_MAX).is_some());
    assert!(words(TEXT_MAX + 1).is_none());
    // Bytes, not characters: four-byte characters count four each.
    let wide = "\u{1F600}".repeat(TEXT_MAX / 4 + 1);
    assert!(AnswerAsk::new(12, Choice::Text(wide), "alice").is_none());
}

/// An answer tehas would refuse with 64 is never built.
#[test]
fn an_answer_tehas_would_refuse_is_not_built() {
    assert!(AnswerAsk::new(0, Choice::Retry, "alice").is_none());
    assert!(AnswerAsk::new(crate::ISSUE_MAX + 1, Choice::Retry, "alice").is_none());
    assert!(AnswerAsk::new(crate::ISSUE_MAX, Choice::Retry, "alice").is_some());
    assert!(AnswerAsk::new(12, Choice::Option(0), "alice").is_none());
    assert!(AnswerAsk::new(12, Choice::Option(OPTION_MAX + 1), "alice").is_none());
    assert!(AnswerAsk::new(12, Choice::Option(OPTION_MAX), "alice").is_some());
    for by in ["", "-alice", "al ice", "alice\n", "a;b", &"a".repeat(40)] {
        assert!(AnswerAsk::new(12, Choice::Retry, by).is_none(), "{by:?}");
    }
    assert!(AnswerAsk::new(12, Choice::Retry, &"a".repeat(39)).is_some());
    assert!(AnswerAsk::new(12, Choice::Text(String::new()), "alice").is_none());
}

#[test]
fn a_choice_reads_from_its_word_and_back() {
    for c in [
        Choice::Retry,
        Choice::RetryText,
        Choice::Park,
        Choice::Option(1),
        Choice::Option(OPTION_MAX),
        Choice::Update,
        Choice::End,
    ] {
        let word = c.word().unwrap();
        assert_eq!(Choice::from_word(&word), Some(c), "{word}");
    }
    assert_eq!(Choice::Text("words".to_owned()).word(), None);
    for word in [
        "",
        "Retry",
        "text",
        "option:",
        "option:0",
        "option:01",
        "option:21",
        "option:x",
        "option:-1",
        "option: 1",
        "retry ",
    ] {
        assert_eq!(Choice::from_word(word), None, "{word:?}");
    }
}

/// Both samples read into the type, with what the schema says of them.
#[test]
fn the_samples_read() {
    let a = Answered::parse(SAMPLE).unwrap();
    assert_eq!(a.issue, 12);
    assert_eq!((a.question.id, a.question.kind), (1, QuestionKind::Park));
    assert_eq!(a.answer.choice, ChoiceWord::Retry);
    assert_eq!(a.answer.option, None);
    assert_eq!(a.answer.by, "alice");
    assert!(!a.replaced);
    let o = Answered::parse(OPTION).unwrap();
    assert_eq!((o.question.id, o.question.kind), (1, QuestionKind::Plan));
    assert_eq!(o.answer.choice, ChoiceWord::Option);
    assert_eq!(o.answer.option, Some(2));
    assert!(o.replaced);
    // The schema names every choice word the type reads, and no other.
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    let words = &schema["properties"]["answer"]["properties"]["choice"]["enum"];
    let read: Vec<serde_json::Value> = words
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            serde_json::to_value(serde_json::from_value::<ChoiceWord>(w.clone()).unwrap()).unwrap()
        })
        .collect();
    assert_eq!(&serde_json::Value::Array(read), words);
    let required = &schema["required"];
    assert_eq!(
        required,
        &serde_json::json!(["api", "issue", "question", "answer", "replaced"])
    );
}

/// What does not fit the schema does not read; a field tehas adds does.
#[test]
fn an_answer_off_the_schema_does_not_read() {
    let sample: serde_json::Value = serde_json::from_str(OPTION).unwrap();
    let changed = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = sample.clone();
        f(&mut v);
        Answered::parse(&v.to_string())
    };
    assert!(changed(&|v| v["later"] = serde_json::json!(1)).is_ok());
    assert!(changed(&|v| v["answer"]["later"] = serde_json::json!(1)).is_ok());
    for field in ["api", "issue", "question", "answer", "replaced"] {
        assert!(
            changed(&|v| {
                v.as_object_mut().unwrap().remove(field);
            })
            .is_err(),
            "{field}"
        );
    }
    for field in ["choice", "option", "by", "how", "at"] {
        assert!(
            changed(&|v| {
                v["answer"].as_object_mut().unwrap().remove(field);
            })
            .is_err(),
            "answer.{field}"
        );
    }
    for (path, value) in [
        ("/api", serde_json::json!(2)),
        ("/issue", serde_json::json!(0)),
        ("/question/id", serde_json::json!(0)),
        ("/question/kind", serde_json::json!(1)),
        ("/answer/choice", serde_json::json!(null)),
        ("/answer/option", serde_json::json!(21)),
        ("/answer/option", serde_json::json!(null)),
        ("/answer/by", serde_json::json!("")),
        ("/answer/at", serde_json::json!("yesterday")),
        ("/replaced", serde_json::json!("no")),
    ] {
        assert!(
            changed(&|v| *v.pointer_mut(path).unwrap() = value.clone()).is_err(),
            "{path} = {value}"
        );
    }
    // A retry names no option.
    let mut v: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    v["answer"]["option"] = serde_json::json!(1);
    assert!(Answered::parse(&v.to_string()).is_err());
}

/// An answer to a question of a kind industry does not know, with a
/// choice word it does not know, reads (docs/contract.md, "Rules for
/// readers and writers"): the kind as `QuestionKind::Unknown`, the word as
/// `ChoiceWord::Unknown`, with an option number or without one. It is never
/// the answer industry asked for; the answer asked, recorded to a question
/// of an unknown kind, is said apart. An option out of range still does not
/// read.
#[test]
fn an_answer_of_a_kind_industry_does_not_know_reads() {
    let made_up = |option: serde_json::Value| {
        let mut v: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
        v["question"]["kind"] = serde_json::json!("survey");
        v["answer"]["choice"] = serde_json::json!("rate");
        v["answer"]["option"] = option;
        v.to_string()
    };
    let a = Answered::parse(&made_up(serde_json::json!(null))).unwrap();
    assert_eq!(a.question.kind, QuestionKind::Unknown);
    assert_eq!(a.answer.choice, ChoiceWord::Unknown);
    assert_eq!(a.answer.option, None);
    let numbered = Answered::parse(&made_up(serde_json::json!(3))).unwrap();
    assert_eq!(numbered.answer.option, Some(3));
    assert!(Answered::parse(&made_up(serde_json::json!(21))).is_err());
    assert!(Answered::parse(&made_up(serde_json::json!(0))).is_err());
    // The known kind with an unknown word, and the reverse, read too.
    let word = SAMPLE.replace(r#""choice": "retry""#, r#""choice": "rate""#);
    assert_eq!(
        Answered::parse(&word).unwrap().answer.choice,
        ChoiceWord::Unknown
    );
    let kind = SAMPLE.replace(r#""kind": "park""#, r#""kind": "survey""#);
    assert_eq!(
        Answered::parse(&kind).unwrap().question.kind,
        QuestionKind::Unknown
    );
    let out = |stdout: String| Output {
        status: Some(0),
        stdout: stdout.into_bytes(),
        stderr: String::new(),
        stderr_bytes: 0,
    };
    for printed in [made_up(serde_json::json!(null)), word] {
        let e = ask(12, Choice::Retry).outcome(&out(printed)).unwrap_err();
        assert!(e.contains("recorded another answer"), "{e}");
    }
    // The answer asked, recorded to a question of a kind industry does not
    // know: said apart, never taken as recorded, nor as another answer.
    assert_eq!(
        ask(12, Choice::Retry).outcome(&out(kind)),
        Err(
            "tehas answer: it recorded #12 retry to a question of a kind industry does not know"
                .to_owned()
        )
    );
}

/// Each exit tehas names is an outcome; any other, and an answer of
/// another question, is an error, never a recorded answer.
#[test]
fn each_exit_is_a_named_outcome() {
    let out = |status: Option<i32>, stdout: &str| Output {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: "why".to_owned(),
        stderr_bytes: 0,
    };
    let retry = ask(12, Choice::Retry);
    assert_eq!(
        retry.outcome(&out(Some(0), SAMPLE)),
        Ok(AnswerOutcome::Recorded { replaced: false })
    );
    let option = ask(12, Choice::Option(2));
    assert_eq!(
        option.outcome(&out(Some(0), OPTION)),
        Ok(AnswerOutcome::Recorded { replaced: true })
    );
    // Words, as tehas records them: the choice `text` with no option, to a
    // planning question.
    let words = OPTION
        .replace(r#""choice": "option""#, r#""choice": "text""#)
        .replace(r#""option": 2"#, r#""option": null"#);
    let said = ask(12, Choice::Text("Yes, both.".to_owned()));
    assert_eq!(
        said.outcome(&out(Some(0), &words)),
        Ok(AnswerOutcome::Recorded { replaced: true })
    );
    assert!(said.outcome(&out(Some(0), OPTION)).is_err());
    // A retry recorded to a planning question is not the answer asked.
    let planned = SAMPLE.replace(r#""kind": "park""#, r#""kind": "plan""#);
    assert!(retry.outcome(&out(Some(0), &planned)).is_err());
    for (code, want) in [
        (78, AnswerOutcome::NotAllowed),
        (3, AnswerOutcome::NothingWaits),
        (64, AnswerOutcome::BadArgument),
        (1, AnswerOutcome::StoreFailed),
    ] {
        assert_eq!(retry.outcome(&out(Some(code), "")), Ok(want), "{code}");
    }
    for status in [Some(2), Some(69), Some(77), Some(-1), None] {
        assert!(retry.outcome(&out(status, SAMPLE)).is_err(), "{status:?}");
    }
    // Exit 0 with no answer, or with one that is not the answer asked.
    assert!(retry.outcome(&out(Some(0), "")).is_err());
    assert!(retry.outcome(&out(Some(0), OPTION)).is_err());
    assert!(
        ask(13, Choice::Retry)
            .outcome(&out(Some(0), SAMPLE))
            .is_err()
    );
    assert!(
        ask(12, Choice::Park)
            .outcome(&out(Some(0), SAMPLE))
            .is_err()
    );
    assert!(
        ask(12, Choice::Option(3))
            .outcome(&out(Some(0), OPTION))
            .is_err()
    );
    let bob = AnswerAsk::new(12, Choice::Retry, "bob").unwrap();
    assert!(bob.outcome(&out(Some(0), SAMPLE)).is_err());
    let alice = AnswerAsk::new(12, Choice::Retry, "Alice").unwrap();
    assert!(
        alice.outcome(&out(Some(0), SAMPLE)).is_ok(),
        "GitHub's names ignore case"
    );
}

/// The outcome goes over the gate as JSON and reads back the same.
#[test]
fn an_outcome_reads_back_as_it_was_written() {
    for o in [
        AnswerOutcome::Recorded { replaced: true },
        AnswerOutcome::Recorded { replaced: false },
        AnswerOutcome::NotAllowed,
        AnswerOutcome::NothingWaits,
        AnswerOutcome::BadArgument,
        AnswerOutcome::StoreFailed,
    ] {
        let text = serde_json::to_string(&o).unwrap();
        assert_eq!(
            serde_json::from_str::<AnswerOutcome>(&text).unwrap(),
            o,
            "{text}"
        );
    }
    assert_eq!(
        serde_json::to_string(&AnswerOutcome::NothingWaits).unwrap(),
        r#"{"outcome":"nothing-waits"}"#
    );
    assert_eq!(
        serde_json::to_string(&AnswerOutcome::Recorded { replaced: true }).unwrap(),
        r#"{"outcome":"recorded","replaced":true}"#
    );
    assert!(serde_json::from_str::<AnswerOutcome>(r#"{"outcome":"later"}"#).is_err());
    assert!(serde_json::from_str::<AnswerOutcome>(r#"{"outcome":"recorded"}"#).is_err());
}

/// The bounds the ask is checked by are the schema's: an option's maximum
/// and the longest account name.
#[test]
fn the_bounds_are_the_schema_s() {
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    let answer = &schema["properties"]["answer"]["properties"];
    assert_eq!(answer["option"]["maximum"], u64::from(OPTION_MAX));
    assert_eq!(answer["option"]["minimum"], 1);
    assert_eq!(answer["by"]["maxLength"], LOGIN_MAX as u64);
    assert!(AnswerAsk::new(12, Choice::Retry, &"a".repeat(LOGIN_MAX)).is_some());
    assert!(AnswerAsk::new(12, Choice::Retry, &"a".repeat(LOGIN_MAX + 1)).is_none());
}

/// `answer` is a word industry reads where a factory has it, and tehas lists
/// it in the vendored `api/features.txt` and in what `tehas api --json`
/// printed. Every other word industry reads is in that list too.
#[test]
fn answer_is_a_needed_feature_word_of_the_vendored_list() {
    const FEATURES: &str = include_str!("../../../../vendor/tehas/api/features.txt");
    const API_SAMPLE: &str = include_str!("../../../../vendor/tehas/api/api.sample.json");
    let words: Vec<&str> = FEATURES
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .collect();
    assert!(words.contains(&crate::ANSWER));
    assert!(crate::NEEDED.contains(&crate::ANSWER));
    assert!(!crate::OPTIONAL.contains(&crate::ANSWER));
    for w in crate::NEEDED.iter().chain(&crate::OPTIONAL) {
        // The two plugin words of the fleet release (#1760) join NEEDED
        // before the factory ships them: tehas-app/tehas-factory#3313
        // and #4436 are on its main, no signed kit has the words yet.
        // The signed beta.1 re vendor brings them into the vendored list
        // and this skip goes away.
        if *w == crate::PLUGIN_FLEET || *w == crate::PLUGIN_LIST {
            continue;
        }
        assert!(words.contains(w), "{w} is not in the vendored features.txt");
    }
    let api = crate::Api::parse(API_SAMPLE).unwrap();
    assert!(api.has(crate::ANSWER));
}

/// A plugin's answer (tehas 2.1), tehas's own sample: `how` is `plugin`,
/// `by` the factory's bot, and a `plugin` field names it. It reads, its
/// `how` as one industry does not know and its `plugin` passed over: a
/// reader does not fail on it.
#[test]
fn an_answer_a_plugin_gave_reads() {
    let a = Answered::parse(PLUGIN).unwrap();
    assert_eq!((a.issue, a.answer.by.as_str()), (12, "tehas-bot"));
    assert_eq!(a.answer.choice, ChoiceWord::Retry);
}

/// tehas's plugin sample with `by` set to another login.
fn by_a_plugin(by: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(PLUGIN).unwrap();
    v["answer"]["by"] = serde_json::json!(by);
    v.to_string()
}

/// What a plugin answered is never a person's act: it is not the answer a
/// person asked `tehas answer` for, even when its `by` names that person.
#[test]
fn an_answer_a_plugin_gave_is_never_the_person_s() {
    let out = |stdout: String| Output {
        status: Some(0),
        stdout: stdout.into_bytes(),
        stderr: String::new(),
        stderr_bytes: 0,
    };
    let retry = ask(12, Choice::Retry);
    assert!(retry.outcome(&out(PLUGIN.to_owned())).is_err());
    assert!(retry.outcome(&out(by_a_plugin("alice"))).is_err());
    assert_eq!(
        retry.outcome(&out(SAMPLE.to_owned())),
        Ok(AnswerOutcome::Recorded { replaced: false })
    );
}
