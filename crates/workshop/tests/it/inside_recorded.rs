//! What the Interface's program answers over this workshop, held to a
//! recording: a file in `tests/fixtures/program/` for each test, which says what
//! was asked and each answer to it. The recordings were made while the workshop
//! had a web server of its own for people, and each answer in them was seen to be
//! that server's too, but for what the program does otherwise on purpose.
//!
//! A call, a stream and a step of the sign-in stand there whole. What the
//! Interface draws does not, since each move of its pin may change that: of a page
//! and of a file there are the status and the headers of [`OF_WHAT_IS_DRAWN`], and
//! the panel of the token use has a mark in its place in the file of its page. Of a
//! piece of a page in a stream there are the words. The Interface holds the rest.
//!
//! What varies by the moment has a mark too ([`mark`]): how many seconds a thing is
//! old, a time of this run, and by which rights an answer was drawn. So has what is
//! made up for one sign-in (`marked` of `inside_routes.rs`).
//!
//! To write the recordings anew after a deliberate change, run the tests with
//! `PROGRAM_RECORD=<an empty folder>` and put its files in the place of those that
//! changed. Such a run is red, for it compares nothing. Before a new file is laid in,
//! somebody reads each line in which it differs from the old one: no test can say
//! which of the two is right.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use settings::view::annex::sha256sum_of;

use crate::inside_routes::Got;

const DRAWN: &str = "<drawn>";

/// Names the folder that the recordings are written to anew.
const ANEW: &str = "PROGRAM_RECORD";

/// The headers that are kept of a page and of a file.
const OF_WHAT_IS_DRAWN: [&str; 6] = [
    "allow",
    "cache-control",
    "content-type",
    "location",
    "set-cookie",
    "x-industry-other-person",
];

/// What was asked in one test, and what was answered.
#[derive(Default)]
pub(crate) struct Recorded {
    /// Each question with its answers, in the order they came.
    asked: BTreeMap<String, Vec<String>>,
    /// The answers, each by a piece of its hash.
    said: BTreeMap<String, Value>,
}

impl Recorded {
    /// Keeps `answer` as the next one to `question`.
    pub(crate) fn keep(&mut self, question: String, answer: Value) {
        let hash = hash_of(&answer);
        let kept = self.said.entry(hash.clone()).or_insert(answer.clone());
        assert_eq!(*kept, answer, "two answers have one hash");
        self.asked.entry(question).or_default().push(hash);
    }

    /// All that `more` has, after what is here.
    pub(crate) fn extend(&mut self, more: Recorded) {
        for (question, answers) in more.asked {
            self.asked.entry(question).or_default().extend(answers);
        }
        self.said.extend(more.said);
    }

    /// Everything that was asked was answered as `name` has it, and all that it has
    /// was asked.
    pub(crate) fn is(&self, name: &str) {
        assert!(!self.asked.is_empty(), "{name}: nothing was asked");
        let Some(was) = Recorded::read(name) else {
            let folder = std::env::var_os(ANEW).unwrap();
            let file = Path::new(&folder).join(format!("{name}.json"));
            std::fs::write(&file, self.text()).unwrap();
            panic!("written to {}, and compared with nothing", file.display());
        };
        let wrong = self.differs(&was);
        assert!(wrong.is_empty(), "not as {name} has it:\n{wrong}");
    }

    /// The recording `name`. None where the recordings are written anew.
    pub(crate) fn read(name: &str) -> Option<Recorded> {
        if std::env::var_os(ANEW).is_some() {
            return None;
        }
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/program");
        let text = std::fs::read_to_string(folder.join(format!("{name}.json")));
        let text = text.unwrap_or_else(|e| panic!("the recording {name}: {e}"));
        Some(Recorded::of(&text))
    }

    /// The first answer to `question`.
    pub(crate) fn first(&self, question: &str) -> Option<&Value> {
        let hash = self.asked.get(question)?.first()?;
        self.said.get(hash)
    }

    /// Each answer that is another than in `was`.
    fn differs(&self, was: &Recorded) -> String {
        let mut wrong = String::new();
        let none = Vec::new();
        let all: BTreeSet<&String> = self.asked.keys().chain(was.asked.keys()).collect();
        for question in all {
            let [is, recorded] = [self, was].map(|of| of.asked.get(question).unwrap_or(&none));
            for n in 0..is.len().max(recorded.len()) {
                if is.get(n) != recorded.get(n) {
                    let is = is.get(n).map(|hash| &self.said[hash]);
                    let recorded = recorded.get(n).map(|hash| &was.said[hash]);
                    let [is, recorded] =
                        [is, recorded].map(|v| v.map_or("nothing".to_owned(), Value::to_string));
                    let _ = writeln!(wrong, "{question}, answer {}:", n + 1);
                    let _ = writeln!(wrong, "  recorded {recorded}\n  is       {is}");
                }
            }
        }
        wrong
    }

    /// What the file `text` has.
    fn of(text: &str) -> Recorded {
        let all: Value = serde_json::from_str(text).unwrap();
        let [asked, said] = ["asked", "said"].map(|part| all[part].clone());
        Recorded {
            asked: serde_json::from_value(asked).unwrap(),
            said: serde_json::from_value(said).unwrap(),
        }
    }

    /// The file, a line for each question and each answer.
    fn text(&self) -> String {
        fn lines<T: serde::Serialize>(all: &BTreeMap<String, T>) -> String {
            let line = |(key, value): (&String, &T)| {
                let value = serde_json::to_string(value).unwrap();
                format!("  {}: {value}", json!(key))
            };
            all.iter().map(line).collect::<Vec<_>>().join(",\n")
        }
        format!(
            "{{\n \"asked\": {{\n{}\n }},\n \"said\": {{\n{}\n }}\n}}\n",
            lines(&self.asked),
            lines(&self.said)
        )
    }
}

/// The piece of its hash that `answer` stands under.
fn hash_of(answer: &Value) -> String {
    sha256sum_of(answer.to_string().as_bytes())[..12].to_owned()
}

/// The answer `got` as a recording has it.
pub(crate) fn as_recorded(got: &Got) -> Value {
    let kind = got.header("content-type").unwrap_or_default();
    let whole = ["application/json", "application/problem+json", "text/plain"];
    let whole = kind.is_empty()
        || kind.starts_with("text/event-stream")
        || whole.iter().any(|of| kind.starts_with(of));
    let headers = got.headers.iter();
    let headers = headers.filter(|(name, _)| whole || OF_WHAT_IS_DRAWN.contains(&&**name));
    let headers: Vec<String> = headers.map(|(k, v)| format!("{k}: {v}")).collect();
    let body = match whole || got.body.is_empty() {
        true => said(&got.body),
        false => json!(DRAWN),
    };
    json!({"status": got.status, "headers": headers, "body": body})
}

/// `body` with the marks, as JSON where it is some. Of an event of a stream that is
/// its data.
pub(crate) fn said(body: &str) -> Value {
    if let Ok(mut all) = serde_json::from_str(body) {
        mark(&mut all, net::now());
        return all;
    }
    let lines = body.split('\n').map(|line| {
        let data = line.strip_prefix("data: ");
        let Some(mut data) = data.and_then(|data| serde_json::from_str(data).ok()) else {
            return line.to_owned();
        };
        words_alone(&mut data);
        mark(&mut data, net::now());
        format!("data: {data}")
    });
    json!(lines.collect::<Vec<_>>().join("\n"))
}

/// Leaves of each piece of a page in the event `data` its words, without the elements
/// they stand in.
fn words_alone(data: &mut Value) {
    match data {
        Value::String(drawn) if drawn.starts_with('<') => {
            let mut words = String::new();
            for (n, part) in drawn.split('<').enumerate() {
                let text = part.split_once('>').map_or("", |(_, text)| text);
                words += if n == 0 { part } else { " " };
                words += text;
            }
            *drawn = words.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        Value::Object(all) => all.values_mut().for_each(words_alone),
        _ => {}
    }
}

/// Puts the marks into `all`, which was answered at `now`.
fn mark(all: &mut Value, now: i64) {
    match all {
        Value::Array(all) => all.iter_mut().for_each(|v| mark(v, now)),
        Value::Object(all) => {
            for (name, v) in all {
                match name.as_str() {
                    "age" | "waiting" if v.is_u64() => *v = json!("<seconds>"),
                    "at" | "generatedAt" | "time" if is_of_this_run(v, now) => *v = json!("<now>"),
                    "panel" if v.is_string() => *v = json!(DRAWN),
                    "seen" => {
                        // Whole or waiting is a rule, and by which rights is not told.
                        let word = v.as_str().and_then(|v| v.split_once(' '));
                        let word = word.map(|(word, _)| format!("{word} <rights>"));
                        *v = word.map_or(v.take(), Value::String);
                    }
                    _ => mark(v, now),
                }
            }
        }
        _ => {}
    }
}

/// Whether `v` is a moment of the last minutes, in seconds or written out. Every
/// other time in an answer is one that a test chose.
fn is_of_this_run(v: &Value, now: i64) -> bool {
    let written = v
        .as_str()
        .and_then(|v| v.parse::<chrono::DateTime<chrono::Utc>>().ok());
    let at = v.as_i64().or(written.map(|at| at.timestamp()));
    at.is_some_and(|at| (now - 600..=now + 1).contains(&at))
}

/// What the marks hide, and what they do not.
#[test]
fn a_mark_hides_what_varies_and_nothing_beside_it() {
    let waits = |n: &str| said(&format!(r#"[{{"issue":7,"waiting":{n}}}]"#));
    assert_eq!(waits("3"), waits("400"));
    assert_ne!(waits("3"), waits("null"));
    assert_ne!(waits("3"), waits("-3"));
    assert_ne!(waits("3"), said(r#"[{"issue":7}]"#));
    assert_ne!(waits("3"), said(r#"[{"issue":8,"waiting":3}]"#));
    let used = |age: &str, panel: &str, seen: &str| {
        said(&format!(
            r#"{{"age_seconds":{age},"panel":"{panel}","seen":"{seen}"}}"#
        ))
    };
    let was = used("20", "a", "whole 1f");
    assert_eq!(was, used("20", "b", "whole 2f"));
    assert_ne!(was, used("21", "a", "whole 1f"));
    assert_ne!(was, used("20", "a", "waiting 1f"));
    let at = |at: i64| said(&json!({"at": at}).to_string());
    assert_eq!(at(net::now()), at(net::now() - 60));
    assert_ne!(at(net::now()), at(net::now() - 3600));
    let line = |at: i64| {
        said(&format!(
            "event: line\ndata: {}",
            json!({"line": {"at": at}})
        ))
    };
    assert_eq!(line(net::now()), line(net::now() - 60));
    assert_ne!(line(net::now()), line(1));
    let event = |name: &str, data: Value| said(&format!("event: {name}\ndata: {data}"));
    let one = event("head", json!("<b class=\"a\">one</b> two"));
    assert_eq!(one, event("head", json!("<i>one</i><p>two</p>")));
    assert_ne!(one, event("head", json!("<b class=\"a\">one</b> three")));
    assert_ne!(one, event("seen", json!("<b class=\"a\">one</b> two")));
    let two = event("second", json!({"html": "<b>1</b>"}));
    assert_ne!(two, event("second", json!({"html": "<b>2</b>"})));
}

/// A test ends red where one answer is another than recorded, where one is missing,
/// and where one was not asked for before.
#[test]
fn a_test_is_red_where_an_answer_is_not_as_recorded() {
    let name = "each_read_of_the_socket";
    let Some(mut same) = Recorded::read(name) else {
        return;
    };
    let red = |of: &Recorded| {
        let red = std::panic::catch_unwind(|| of.is(name)).err();
        red.map(|why| *why.downcast::<String>().unwrap())
    };
    assert_eq!(red(&same), None);
    let question = same.asked.keys().next().unwrap().clone();
    let told = Some(format!("not as {name} has it:\n{question}, answer 1:"));
    let begins = |of: &Recorded| {
        let why = red(of).unwrap_or_default();
        let lines: Vec<&str> = why.lines().take(2).collect();
        Some(lines.join("\n"))
    };
    let was = same.asked.remove(&question).unwrap();
    assert_eq!(begins(&same), told);
    same.keep(question.clone(), json!({"status": 200}));
    assert_eq!(begins(&same), told);
    same.asked.insert(question, was);
    same.keep("GET /new".to_owned(), json!({"status": 200}));
    let new = Some(format!("not as {name} has it:\nGET /new, answer 1:"));
    assert_eq!(begins(&same), new);
}

/// Each recording is read by a test, and each answer in it is one to a question and
/// stands under its own hash: nothing is left of a test that went, and nothing is
/// changed by hand.
#[test]
fn every_recording_is_read_and_whole() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let files = |of: &str| {
        let all = std::fs::read_dir(tests.join(of)).unwrap();
        let mut all: Vec<_> = all.map(|f| f.unwrap().path()).collect();
        all.retain(|f| f.is_file());
        all
    };
    let mut sources = files("it");
    sources.retain(|f| !f.ends_with("inside_recorded.rs"));
    let sources = sources.iter().map(|f| std::fs::read_to_string(f).unwrap());
    let sources: String = sources.collect();
    let recordings = files("fixtures/program");
    assert!(!recordings.is_empty());
    for file in recordings {
        let name = file.file_stem().unwrap().to_str().unwrap();
        assert!(sources.contains(&format!("\"{name}\"")), "{name}: no test");
        let all = Recorded::of(&std::fs::read_to_string(&file).unwrap());
        let asked: BTreeSet<&String> = all.asked.values().flatten().collect();
        assert_eq!(asked, all.said.keys().collect(), "{name}");
        for (hash, answer) in &all.said {
            assert_eq!(*hash, hash_of(answer), "{name}");
        }
    }
}

/// A question that is not answered as it was is told, and so are one that is new
/// and one that is gone.
#[test]
fn a_recording_tells_each_difference() {
    let of = |all: &[(&str, u16)]| {
        let mut one = Recorded::default();
        for (question, status) in all {
            one.keep((*question).to_owned(), json!({"status": status}));
        }
        one
    };
    let was = of(&[("GET /a", 200), ("GET /a", 304), ("GET /b", 200)]);
    let same = of(&[("GET /b", 200), ("GET /a", 200), ("GET /a", 304)]);
    assert_eq!(same.differs(&was), "");
    for (other, told) in [
        (
            &[("GET /a", 200), ("GET /a", 200), ("GET /b", 200)][..],
            "GET /a, answer 2",
        ),
        (
            &[("GET /a", 304), ("GET /a", 200), ("GET /b", 200)],
            "GET /a, answer 1",
        ),
        (&[("GET /a", 200), ("GET /a", 304)], "GET /b, answer 1"),
        (&[("GET /a", 200), ("GET /b", 200)], "GET /a, answer 2"),
    ] {
        let other = of(other);
        assert!(other.differs(&was).contains(told), "{told}");
        assert!(was.differs(&other).contains(told), "{told}");
    }
    let read = Recorded::of(&was.text());
    assert_eq!(read.differs(&was), "");
}
