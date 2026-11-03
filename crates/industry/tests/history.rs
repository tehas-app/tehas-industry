//! The gate's `factory history <project>`: what the read asks the factory,
//! what it keeps in the archive, and what it prints when the factory has no
//! history to give. The read is driven by a fake backend that answers
//! `tehas api --json` and `tehas history --json`, so no machine is touched and
//! the window is judged against a clock the test holds.

use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::{TimeZone, Utc};
use industry::backend::{Backend, Output};
use industry::history::{
    self, Answer, KEEP, Kept, LINES, LINES_CURSOR, Read, answer_of, lines_cursor_path, lines_path,
};
use serde_json::{Value, json};

/// The factory's day, and the read's, held still so the 8 days are exact.
fn at(seconds: i64) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).single().unwrap()
}

/// Why the history of `acme-web` did not answer, for the reason the gate logs.
fn why(kept: &Kept) -> String {
    match kept {
        Kept::None(why) => why.clone(),
        Kept::Lines(lines) => panic!("{lines:?} were lines, not a refusal"),
    }
}

/// An hour count for a line `days` before `now`, as tehas prints `ended`.
fn ended_days_before(now: chrono::DateTime<Utc>, days: i64) -> String {
    (now - chrono::Duration::days(days)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// A factory's `tehas api --json`, with or without the `history` feature.
fn api(features: &[&str]) -> Output {
    out(
        0,
        &json!({"api": 1, "tehas": "v0.14.0", "repo": "acme/web", "features": features})
            .to_string(),
        "",
    )
}

/// The answer of `tehas history --json --after <cursor>`: the lines under
/// `cycles`, oldest first, and the `next` tehas names for the following read.
fn history_answer(lines: Vec<Value>, next: Option<&str>) -> Output {
    let mut v = json!({"api": 1, "cycles": lines});
    if let Some(next) = next {
        v["next"] = json!(next);
    }
    out(0, &v.to_string(), "")
}

/// One finished cycle, as tehas prints it: the keys the achievements card
/// reads, and nothing else.
fn cycle(issue: u64, ended: &str) -> Value {
    json!({"kind": "work", "issue": issue, "started": ended, "ended": ended,
           "outcome": "parked", "parkReason": "merge"})
}

/// Answers by the whole command line, so `tehas api` and `tehas history` are
/// answered apart. Answers registered for one line are given in turn, the last
/// one again once the rest are used.
#[derive(Default)]
struct Fake {
    answers: Mutex<BTreeMap<String, Vec<Vec<Output>>>>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn answer(&self, starts: &str, outs: Vec<Output>) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .insert(starts.to_owned(), vec![outs]);
        self
    }

    fn reply(&self, line: String) -> Output {
        self.calls.lock().unwrap().push(line.clone());
        let mut answers = self.answers.lock().unwrap();
        let key = answers
            .iter()
            .filter(|(k, _)| line.contains(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(k, _)| k.clone());
        let Some(key) = key else {
            return out(1, "", "nothing answered");
        };
        let pages = answers.get_mut(&key).unwrap();
        match pages.last_mut() {
            // Several answers for one command are given in turn, the last one
            // again once the rest are used.
            Some(page) if page.len() > 1 => page.remove(0),
            Some(page) => page.first().cloned().unwrap_or_default(),
            None => out(1, "", "nothing answered"),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// The history command the read asked for, of the run recorded so far.
    fn asked(&self) -> String {
        self.calls()
            .into_iter()
            .find(|c| c.contains("history"))
            .unwrap_or_default()
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("tehas@{factory} {}", args.join(" "))))
    }
}

/// A directory of its own, removed when the test is done.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-history-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A read of `acme-web` into `dir`, at a clock `now`.
async fn read(f: &Fake, dir: &Path, now: chrono::DateTime<Utc>) -> Result<Kept, String> {
    industry::history::read(f, "acme-web", dir, now)
        .await
        .map_err(|e| e.to_string())
}

/// The lines the archive holds for `acme-web`, as the file has them.
fn lines_of(dir: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(lines_path(dir, "acme-web")).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The lines a read returned, as the gate prints them: the panel reads the same
/// objects, so a test that asks what was kept asks the answer.
fn printed(kept: &Kept) -> Vec<u64> {
    kept.print().parse::<Value>().unwrap()["lines"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|l| l["issue"].as_u64().unwrap())
        .collect()
}

/// The cursor the archive holds, or None when it has no file.
fn cursor_of(dir: &Path) -> Option<String> {
    match std::fs::read_to_string(lines_cursor_path(dir, "acme-web")) {
        Ok(text) => Some(text.lines().next().unwrap_or_default().trim().to_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => panic!("{}: {e}", lines_cursor_path(dir, "acme-web").display()),
    }
}

/// What a test wants the cursor file to say before a run.
fn put_cursor(dir: &Path, text: &str) {
    let path = lines_cursor_path(dir, "acme-web");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{text}\n")).unwrap();
}

/// The answers of a factory whose history speaks: the feature named, and one
/// read that gave `lines` and named `next`.
fn speaks(lines: Vec<Value>, next: Option<&str>) -> Fake {
    let f = Fake::default();
    f.answer(
        "tehas@acme-web api --json",
        vec![api(&["status", "history"])],
    );
    f.answer(
        "tehas@acme-web history --json --after",
        vec![history_answer(lines, next)],
    );
    f
}

// --- the layout ------------------------------------------------------------

#[test]
fn the_lines_and_their_cursor_have_one_owner() {
    let d = dir();
    assert_eq!(
        lines_path(&d.0, "acme-web"),
        d.0.join("history/acme-web/lines.jsonl")
    );
    assert_eq!(
        lines_cursor_path(&d.0, "acme-web"),
        d.0.join("history/acme-web/lines.cursor")
    );
    // The names themselves, since the archive's reader takes them from here.
    assert_eq!(LINES, "lines.jsonl");
    assert_eq!(LINES_CURSOR, "lines.cursor");
    // The window is the 7 days of the panel and the day of slack the spec
    // gives a close that lands just outside it.
    assert_eq!(KEEP.num_days(), 8);
}

#[test]
fn a_name_that_is_not_a_factory_name_keeps_the_lines_inside_the_archive() {
    let d = dir();
    // The gate refuses such a name before it gets here; the path still
    // composes nothing outside the archive, as `archive::history_dir` does.
    assert_eq!(
        lines_path(&d.0, "../evil"),
        d.0.join("history/-/lines.jsonl")
    );
}

// --- what the read asks ----------------------------------------------------

#[tokio::test]
async fn the_first_read_starts_at_the_export_start() {
    let d = dir();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(kept.len(), 1);
    assert!(
        f.asked()
            .contains(&format!("--after {}", industry::archive::FIRST_CURSOR)),
        "the whole history once: {}",
        f.asked()
    );
}

#[tokio::test]
async fn a_second_read_asks_from_the_cursor_the_last_one_kept() {
    let d = dir();
    put_cursor(&d.0, "1731-4-9");
    let f = speaks(vec![], Some("1731-5-1"));
    read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(
        f.asked().contains("--after 1731-4-9"),
        "the read started where the last one ended: {}",
        f.asked()
    );
    assert_eq!(cursor_of(&d.0).as_deref(), Some("1731-5-1"));
}

#[tokio::test]
async fn a_cursor_that_is_not_a_cursor_stops_the_read_before_the_factory() {
    let d = dir();
    put_cursor(&d.0, "$(rm -rf /)");
    let f = speaks(vec![cycle(1, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    let e = read(&f, &d.0, at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("is not a cursor"), "{e}");
    assert!(
        !f.calls().iter().any(|c| c.contains("history")),
        "nothing is asked of the factory: {:?}",
        f.calls()
    );
    assert_eq!(cursor_of(&d.0).as_deref(), Some("$(rm -rf /)"));
}

#[tokio::test]
async fn a_cursor_file_with_nothing_on_its_line_is_refused() {
    let d = dir();
    put_cursor(&d.0, "");
    let f = speaks(vec![], Some("1-1-1"));
    let e = read(&f, &d.0, at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("no cursor on its first line"), "{e}");
    assert_eq!(cursor_of(&d.0).as_deref(), Some(""));
}

// --- what the read keeps ---------------------------------------------------

#[tokio::test]
async fn the_lines_are_appended_and_the_cursor_moves_only_after_them() {
    let d = dir();
    put_cursor(&d.0, "1-1-1");
    let f = speaks(
        vec![
            cycle(12, "2026-11-01T10:00:00Z"),
            cycle(13, "2026-11-01T11:00:00Z"),
        ],
        Some("2-1-1"),
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(lines_of(&d.0).len(), 2, "both lines are on disk");
    assert_eq!(cursor_of(&d.0).as_deref(), Some("2-1-1"));
    // One JSON object a line, so the panel reads the file the same way it
    // reads what was printed.
    let text = std::fs::read_to_string(lines_path(&d.0, "acme-web")).unwrap();
    assert!(text.ends_with('\n') && !text.ends_with("\n\n"), "{text}");
}

#[tokio::test]
async fn lines_from_two_reads_are_kept_one_after_the_other() {
    let d = dir();
    let first = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("2-1-1"));
    read(&first, &d.0, at(1_762_000_000)).await.unwrap();
    let second = speaks(vec![cycle(13, "2026-11-02T10:00:00Z")], Some("3-1-1"));
    let kept = read(&second, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(
        printed(&kept),
        [12, 13],
        "oldest first, as tehas printed them"
    );
}

#[tokio::test]
async fn a_line_that_ended_more_than_8_days_ago_is_dropped() {
    let d = dir();
    let now = at(1_762_000_000);
    let f = speaks(
        vec![
            cycle(1, &ended_days_before(now, 3)),
            cycle(2, &ended_days_before(now, 7)),
            cycle(3, &ended_days_before(now, 9)),
        ],
        Some("4-1-1"),
    );
    let kept = read(&f, &d.0, now).await.unwrap();
    assert_eq!(printed(&kept), [1, 2], "the 9-day-old line is gone");
    assert_eq!(
        lines_of(&d.0).len(),
        2,
        "the file holds the window, not the factory's whole life"
    );
    // The cursor still moves past the dropped line: tehas will not give it out
    // again, which is why the file is what remembers it.
    assert_eq!(cursor_of(&d.0).as_deref(), Some("4-1-1"));
}

#[tokio::test]
async fn a_line_with_no_ended_is_kept() {
    let d = dir();
    let now = at(1_762_000_000);
    let old = ended_days_before(now, 30);
    let f = speaks(
        vec![
            json!({"kind": "work", "issue": 1, "started": old}),
            cycle(2, &ended_days_before(now, 30)),
        ],
        Some("5-1-1"),
    );
    let kept = read(&f, &d.0, now).await.unwrap();
    assert_eq!(kept.len(), 1, "a run that has not ended is not 8 days old");
    assert_eq!(lines_of(&d.0)[0]["issue"], 1);
}

#[tokio::test]
async fn a_line_whose_ended_this_cannot_read_is_kept() {
    let d = dir();
    let f = speaks(
        vec![json!({"kind": "work", "issue": 7, "ended": "sometime"})],
        Some("6-1-1"),
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(
        kept.len(),
        1,
        "a shape this does not know is kept, not thrown away"
    );
}

#[tokio::test]
async fn nothing_new_writes_no_line_and_still_moves_the_cursor() {
    let d = dir();
    put_cursor(&d.0, "9-1-1");
    let f = speaks(vec![], Some("9-2-1"));
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(kept.len(), 0);
    assert!(
        !lines_path(&d.0, "acme-web").exists(),
        "the file is what it was"
    );
    assert_eq!(cursor_of(&d.0).as_deref(), Some("9-2-1"));
}

#[tokio::test]
async fn an_answer_with_no_next_leaves_the_cursor_where_it_was() {
    let d = dir();
    put_cursor(&d.0, "9-1-1");
    let f = speaks(vec![cycle(3, "2026-11-01T10:00:00Z")], None);
    read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(
        cursor_of(&d.0).as_deref(),
        Some("9-1-1"),
        "the same lines are read again rather than lost"
    );
    assert_eq!(lines_of(&d.0).len(), 1);
}

#[tokio::test]
async fn a_next_that_is_not_a_cursor_is_no_answer_at_all() {
    let d = dir();
    put_cursor(&d.0, "9-1-1");
    let f = Fake::default();
    f.answer(
        "tehas@acme-web api --json",
        vec![api(&["status", "history"])],
    );
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(0, r#"{"api":1,"cycles":[],"next":"1-1"}"#, "")],
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(matches!(kept, Kept::None(_)), "{kept:?}");
    assert_eq!(cursor_of(&d.0).as_deref(), Some("9-1-1"));
}

#[tokio::test]
async fn a_read_dies_before_the_cursor_moves_and_asks_those_lines_again() {
    let d = dir();
    put_cursor(&d.0, "9-1-1");
    // A file that cannot be read: a directory where the lines should be.
    std::fs::create_dir_all(lines_path(&d.0, "acme-web")).unwrap();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("10-1-1"));
    let e = read(&f, &d.0, at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("lines.jsonl"), "{e}");
    assert_eq!(
        cursor_of(&d.0).as_deref(),
        Some("9-1-1"),
        "the cursor never moves past lines the host does not hold"
    );
}

#[tokio::test]
async fn a_read_makes_its_own_history_directory() {
    let d = dir();
    // A factory whose history was never read has no directory under the
    // archive at all: the lock and the files are made by the read, not by a
    // command run before it.
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    assert!(!d.0.join("history").exists());
    read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(lines_path(&d.0, "acme-web").exists());
    assert!(lines_cursor_path(&d.0, "acme-web").exists());
}

#[tokio::test]
async fn the_archive_holds_its_lines_at_mode_600() {
    let d = dir();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("2-1-1"));
    read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    for path in [
        lines_path(&d.0, "acme-web"),
        lines_cursor_path(&d.0, "acme-web"),
    ] {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{}: {mode:o}", path.display());
    }
}

// --- what the factory answers ---------------------------------------------

#[tokio::test]
async fn a_factory_without_the_history_feature_is_told_so() {
    let d = dir();
    let f = Fake::default();
    f.answer("tehas@acme-web api --json", vec![api(&["status", "limit"])]);
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(why(&kept).contains("history"), "{}", why(&kept));
    assert_eq!(kept.print(), r#"{"api":1,"lines":null}"#);
    assert_eq!(kept.status(), 1);
    assert!(
        !f.calls().iter().any(|c| c.contains("history --json")),
        "a factory that does not speak it is not asked: {:?}",
        f.calls()
    );
    assert_eq!(cursor_of(&d.0), None, "and its cursor stays unread");
}

#[tokio::test]
async fn a_factory_whose_history_refuses_the_command_has_no_history() {
    let d = dir();
    let f = Fake::default();
    f.answer(
        "tehas@acme-web api --json",
        vec![api(&["status", "history"])],
    );
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(64, "", r#"tehas: the factory lacks "history""#)],
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(why(&kept).contains("lacks"), "{}", why(&kept));
    assert_eq!(kept.status(), 1);
    assert_eq!(cursor_of(&d.0), None);
}

#[tokio::test]
async fn a_factory_that_fails_for_another_reason_is_not_said_to_lack_it() {
    let d = dir();
    let f = Fake::default();
    f.answer(
        "tehas@acme-web api --json",
        vec![api(&["status", "history"])],
    );
    // Exit 1 with no object is how tehas says "not yet"; a refusal that names
    // another reason must not be shown as a factory with no history, since the
    // panel reads that as a factory that did no work.
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(1, "", "tehas: no state database")],
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    let why = why(&kept);
    assert!(!why.contains("lacks"), "{why}");
    assert!(why.contains("no state database"), "{why}");
    // The panel prints the same either way: no lines, never a 0.
    assert_eq!(kept.print(), r#"{"api":1,"lines":null}"#);
    assert_eq!(kept.status(), 1);
}

#[tokio::test]
async fn a_history_command_that_fails_by_the_tool_itself_is_no_history() {
    let d = dir();
    let f = Fake::default();
    f.answer(
        "tehas@acme-web api --json",
        vec![api(&["status", "history"])],
    );
    // Exit 64, tehas's own refusal: a tool that could not read its state has no
    // history to give, whatever it said while saying so.
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(64, "", "tehas: no state database")],
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert!(why(&kept).contains("history"), "{}", why(&kept));
    assert_eq!(kept.status(), 1);
}

#[tokio::test]
async fn a_factory_whose_api_never_answers_is_still_asked_for_its_history() {
    let d = dir();
    let f = Fake::default();
    // Nothing answers `api --json`; the history command is asked anyway and
    // answers, so a factory that answers is read.
    f.answer(
        "tehas@acme-web history --json --after",
        vec![history_answer(
            vec![cycle(4, "2026-11-01T10:00:00Z")],
            Some("1-1-1"),
        )],
    );
    let kept = read(&f, &d.0, at(1_762_000_000)).await.unwrap();
    assert_eq!(kept.len(), 1, "{:?}", f.calls());
}

// --- the answer itself, with no factory and no clock ----------------------

fn answer(status: i32, stdout: &str, stderr: &str) -> Answer {
    Answer {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

#[test]
fn an_answer_is_read_whichever_way_tehas_exited() {
    let lines = vec![cycle(12, "2026-11-01T10:00:00Z")];
    let good = history_answer(lines.clone(), Some("1-1-1"));
    for status in [0, 1] {
        // tehas exits 1 with the object still printed on a fail or a stale
        // file, as `Output::status` reads it.
        let a = answer(status, std::str::from_utf8(&good.stdout).unwrap(), "");
        match answer_of(&a) {
            Read::Lines { lines: got, next } => {
                assert_eq!(got, lines, "status {status}");
                assert_eq!(next.unwrap().to_string(), "1-1-1");
            }
            other => panic!("status {status}: {other:?}"),
        }
    }
}

#[test]
fn an_answer_must_be_one_object_at_api_1() {
    let bad = [
        "not json",
        "[]",
        r#"["api":1]"#,
        r#"{"api":2,"cycles":[]}"#,
        r#"{"cycles":[]}"#,
        r#"{"api":"1","cycles":[]}"#,
    ];
    for bad in bad {
        match answer_of(&answer(0, bad, "")) {
            Read::NoAnswer(_) => {}
            other => panic!("{bad}: {other:?}"),
        }
    }
}

#[test]
fn an_answer_with_no_cycles_has_no_lines_rather_than_none_to_read() {
    // A factory with nothing finished prints the empty list: that is a window
    // with nothing in it, which the panel shows as it is.
    match answer_of(&answer(0, r#"{"api":1,"cycles":[]}"#, "")) {
        Read::Lines { lines, next } => {
            assert!(lines.is_empty());
            assert!(next.is_none());
        }
        other => panic!("{other:?}"),
    }
    match answer_of(&answer(0, r#"{"api":1,"cycles":null,"next":null}"#, "")) {
        Read::Lines { lines, .. } => assert!(lines.is_empty()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_answer_whose_cycles_are_not_a_list_is_no_answer() {
    for bad in [
        r#"{"api":1,"cycles":"x"}"#,
        r#"{"api":1,"cycles":3}"#,
        r#"{"api":1,"cycles":{"issue":1}}"#,
    ] {
        assert!(
            matches!(answer_of(&answer(0, bad, "")), Read::NoAnswer(_)),
            "{bad}"
        );
    }
}

#[test]
fn an_answer_of_nothing_at_all_is_no_answer() {
    // Exit 0 with no object: tehas always prints one, so this read keeps its
    // cursor rather than believing it read the history.
    assert!(matches!(answer_of(&answer(0, "", "")), Read::NoAnswer(_)));
    assert!(matches!(
        answer_of(&answer(0, "  \n", "")),
        Read::NoAnswer(_)
    ));
}

#[test]
fn an_answer_that_is_not_text_is_no_answer() {
    let a = Answer {
        status: Some(0),
        stdout: vec![0xff, 0xfe, 0x00],
        stderr: String::new(),
    };
    match answer_of(&a) {
        Read::NoAnswer(why) => assert!(why.contains("UTF-8"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_answer_far_too_long_is_no_answer() {
    // One line of the factory's history is a few hundred bytes; a tehas that
    // printed a gigabyte is not a factory that finished a lot of work.
    let big = format!(
        r#"{{"api":1,"cycles":[],"filler":"{}"}}"#,
        "x".repeat(9 << 20)
    );
    assert!(matches!(answer_of(&answer(0, &big, "")), Read::NoAnswer(_)));
}

#[test]
fn a_refusal_names_the_factorys_own_words() {
    let a = answer(70, "", "tehas: history is not a command of this release");
    match answer_of(&a) {
        Read::NoAnswer(why) => {
            assert!(why.contains("exit 70"), "{why}");
            assert!(why.contains("not a command"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refusal_shows_one_line_of_what_tehas_printed() {
    let a = answer(2, "first line\nsecond line\n", "");
    match answer_of(&a) {
        Read::NoAnswer(why) => {
            assert!(why.contains("first line"), "{why}");
            assert!(!why.contains("second line"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

// --- the lock --------------------------------------------------------------

#[test]
fn one_read_of_a_project_holds_the_lock() {
    let d = dir();
    std::fs::create_dir_all(d.0.join("history/acme-web")).unwrap();
    let held = history::lock(&d.0, "acme-web").unwrap();
    let e = match history::lock(&d.0, "acme-web") {
        Ok(_) => panic!("a second read took the lock"),
        Err(industry::Locked::Held(path)) => path,
        Err(industry::Locked::Failed(e)) => panic!("{e}"),
    };
    assert!(e.contains("history.lock"), "{e}");
    // The lock lives in the project's history directory, where the archive's
    // own lock lives too, so one project has one reader of its cursors.
    assert!(e.contains("history/acme-web"), "{e}");
    drop(held);
    assert!(history::lock(&d.0, "acme-web").is_ok());
}
