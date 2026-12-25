//! The gate's `factory history <project>`: what the read asks the factory,
//! what it keeps in the archive, and what it prints when the factory has no
//! history to give. The read is driven by a fake backend that answers
//! `tehas api --json` and `tehas history --json`, so no machine is touched and
//! the window is judged against a clock the test holds.

use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Mutex;

use chrono::{TimeZone, Utc};
use provision::{Backend, Output, first_line};
use provision::{KEEP, Kept, Read, history_answer_of, lines_cursor_path, lines_path};
use serde_json::{Value, json};
use testing::TestDir;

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

/// What a command gave back, as the real backend hands it over: the first
/// line of its error, bounded. A test that wants the whole of an answer builds
/// an `Output` itself, as the unbounded-answer test below does.
fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: first_line(stderr.as_bytes()),
        stderr_bytes: 0,
    }
}

/// A factory's `tehas api --json`, naming `features`.
fn api(features: &[&str]) -> Output {
    out(
        0,
        &json!({"api": 1, "tehas": "v0.14.0", "repo": "acme/web", "features": features})
            .to_string(),
        "",
    )
}

/// The answer of `tehas history --json --after <cursor>`: the lines under
/// `runs`, oldest first, and the `next` tehas names for the following read.
fn history_answer(lines: Vec<Value>, next: Option<&str>) -> Output {
    let mut v = json!({"api": 1, "runs": lines});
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

fn dir() -> TestDir {
    TestDir::new("industry-history")
}

/// A read of `acme-web` into `dir`, at a clock `now`.
async fn read(f: &Fake, dir: &Path, now: chrono::DateTime<Utc>) -> Result<Kept, String> {
    provision::history_read(f, "acme-web", dir, now)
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

/// The lines a read kept, as the gate prints them: the panel reads the same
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

/// The number of lines a read kept, from the answer the gate prints: the
/// panel counts the same array.
fn kept_len(kept: &Kept) -> usize {
    kept.print().parse::<Value>().unwrap()["lines"]
        .as_array()
        .map_or(0, |lines| lines.len())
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
    f.answer("tehas@acme-web api --json", vec![api(&factory_api::NEEDED)]);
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
        lines_path(d.path(), "acme-web"),
        d.path().join("history/acme-web/lines.jsonl")
    );
    assert_eq!(
        lines_cursor_path(d.path(), "acme-web"),
        d.path().join("history/acme-web/lines.cursor")
    );
    // The names of the two files are what the path helpers end with, so a
    // rename shows up here rather than in a reader outside this module.
    assert!(lines_path(d.path(), "acme-web").ends_with("lines.jsonl"));
    assert!(lines_cursor_path(d.path(), "acme-web").ends_with("lines.cursor"));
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
        lines_path(d.path(), "../evil"),
        d.path().join("history/-/lines.jsonl")
    );
}

// --- what the read asks ----------------------------------------------------

#[tokio::test]
async fn the_first_read_starts_at_the_export_start() {
    let d = dir();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(kept_len(&kept), 1);
    assert!(
        f.asked()
            .contains(&format!("--after {}", provision::FIRST_CURSOR)),
        "the whole history once: {}",
        f.asked()
    );
}

#[tokio::test]
async fn a_second_read_asks_from_the_cursor_the_last_one_kept() {
    let d = dir();
    put_cursor(d.path(), "1731-4-9");
    let f = speaks(vec![], Some("1731-5-1"));
    read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(
        f.asked().contains("--after 1731-4-9"),
        "the read started where the last one ended: {}",
        f.asked()
    );
    assert_eq!(cursor_of(d.path()).as_deref(), Some("1731-5-1"));
}

#[tokio::test]
async fn a_cursor_that_is_not_a_cursor_stops_the_read_before_the_factory() {
    let d = dir();
    put_cursor(d.path(), "$(rm -rf /)");
    let f = speaks(vec![cycle(1, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    let e = read(&f, d.path(), at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("is not a cursor"), "{e}");
    assert!(
        !f.calls().iter().any(|c| c.contains("history")),
        "nothing is asked of the factory: {:?}",
        f.calls()
    );
    assert_eq!(cursor_of(d.path()).as_deref(), Some("$(rm -rf /)"));
}

#[tokio::test]
async fn a_cursor_file_with_nothing_on_its_line_is_refused() {
    let d = dir();
    put_cursor(d.path(), "");
    let f = speaks(vec![], Some("1-1-1"));
    let e = read(&f, d.path(), at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("no cursor on its first line"), "{e}");
    assert_eq!(cursor_of(d.path()).as_deref(), Some(""));
}

// --- what the read keeps ---------------------------------------------------

#[tokio::test]
async fn the_lines_are_appended_and_the_cursor_moves_only_after_them() {
    let d = dir();
    put_cursor(d.path(), "1-1-1");
    let f = speaks(
        vec![
            cycle(12, "2026-11-01T10:00:00Z"),
            cycle(13, "2026-11-01T11:00:00Z"),
        ],
        Some("2-1-1"),
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(kept_len(&kept), 2);
    assert_eq!(lines_of(d.path()).len(), 2, "both lines are on disk");
    assert_eq!(cursor_of(d.path()).as_deref(), Some("2-1-1"));
    // One JSON object a line, so the panel reads the file the same way it
    // reads what was printed.
    let text = std::fs::read_to_string(lines_path(d.path(), "acme-web")).unwrap();
    assert!(text.ends_with('\n') && !text.ends_with("\n\n"), "{text}");
}

#[tokio::test]
async fn lines_from_two_reads_are_kept_one_after_the_other() {
    let d = dir();
    let first = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("2-1-1"));
    read(&first, d.path(), at(1_762_000_000)).await.unwrap();
    let second = speaks(vec![cycle(13, "2026-11-02T10:00:00Z")], Some("3-1-1"));
    let kept = read(&second, d.path(), at(1_762_000_000)).await.unwrap();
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
    let kept = read(&f, d.path(), now).await.unwrap();
    assert_eq!(printed(&kept), [1, 2], "the 9-day-old line is gone");
    assert_eq!(
        lines_of(d.path()).len(),
        2,
        "the file holds the window, not the factory's whole life"
    );
    // The cursor still moves past the dropped line: tehas will not give it out
    // again, which is why the file is what remembers it.
    assert_eq!(cursor_of(d.path()).as_deref(), Some("4-1-1"));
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
    let kept = read(&f, d.path(), now).await.unwrap();
    assert_eq!(
        kept_len(&kept),
        1,
        "a run that has not ended is not 8 days old"
    );
    assert_eq!(lines_of(d.path())[0]["issue"], 1);
}

#[tokio::test]
async fn a_line_whose_ended_this_cannot_read_is_kept() {
    let d = dir();
    let f = speaks(
        vec![json!({"kind": "work", "issue": 7, "ended": "sometime"})],
        Some("6-1-1"),
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(
        kept_len(&kept),
        1,
        "a shape this does not know is kept, not thrown away"
    );
}

#[tokio::test]
async fn nothing_new_writes_no_line_and_still_moves_the_cursor() {
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    let f = speaks(vec![], Some("9-2-1"));
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(kept_len(&kept), 0);
    assert!(
        !lines_path(d.path(), "acme-web").exists(),
        "the file is what it was"
    );
    assert_eq!(cursor_of(d.path()).as_deref(), Some("9-2-1"));
}

#[tokio::test]
async fn an_answer_with_no_next_leaves_the_cursor_where_it_was() {
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    let f = speaks(vec![cycle(3, "2026-11-01T10:00:00Z")], None);
    read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(
        cursor_of(d.path()).as_deref(),
        Some("9-1-1"),
        "the same lines are read again rather than lost"
    );
    assert_eq!(lines_of(d.path()).len(), 1);
}

#[tokio::test]
async fn a_next_that_is_not_a_cursor_is_no_answer_at_all() {
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    let f = Fake::default();
    f.answer("tehas@acme-web api --json", vec![api(&factory_api::NEEDED)]);
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(0, r#"{"api":1,"runs":[],"next":"1-1"}"#, "")],
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(matches!(kept, Kept::None(_)), "{kept:?}");
    assert_eq!(cursor_of(d.path()).as_deref(), Some("9-1-1"));
}

#[tokio::test]
async fn a_read_dies_before_the_cursor_moves_and_asks_those_lines_again() {
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    // A file that cannot be read: a directory where the lines should be.
    std::fs::create_dir_all(lines_path(d.path(), "acme-web")).unwrap();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("10-1-1"));
    let e = read(&f, d.path(), at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("lines.jsonl"), "{e}");
    assert_eq!(
        cursor_of(d.path()).as_deref(),
        Some("9-1-1"),
        "the cursor never moves past lines the host does not hold"
    );
}

#[tokio::test]
async fn a_lines_file_that_is_a_directory_stops_the_read_before_the_factory() {
    // The host's own file, refused before a question is taken to the factory:
    // a factory that did not answer and a host that cannot hold its lines
    // print the same to the panel and are not the same event.
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    std::fs::create_dir_all(lines_path(d.path(), "acme-web")).unwrap();
    let f = speaks(vec![], Some("9-2-1"));
    let e = read(&f, d.path(), at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("lines.jsonl"), "{e}");
    assert!(
        !f.calls().iter().any(|c| c.contains("history")),
        "nothing is asked of the factory: {:?}",
        f.calls()
    );
    assert_eq!(cursor_of(d.path()).as_deref(), Some("9-1-1"));
}

#[tokio::test]
async fn a_read_makes_its_own_history_directory() {
    let d = dir();
    // A factory whose history was never read has no directory under the
    // archive at all: the lock and the files are made by the read, not by a
    // command run before it.
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("1-1-1"));
    assert!(!d.path().join("history").exists());
    read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(lines_path(d.path(), "acme-web").exists());
    assert!(lines_cursor_path(d.path(), "acme-web").exists());
}

#[tokio::test]
async fn the_archive_holds_its_lines_at_mode_600() {
    let d = dir();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("2-1-1"));
    read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    for path in [
        lines_path(d.path(), "acme-web"),
        lines_cursor_path(d.path(), "acme-web"),
    ] {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{}: {mode:o}", path.display());
    }
}

#[tokio::test]
async fn the_history_directory_is_not_readable_by_others() {
    // The same directory the archive's copies live in, and the same rule:
    // a fresh install whose gate was started by sshd must not leave the
    // factory's cycle history group- or other-readable, nor a directory
    // another account can write a staged name into.
    let d = dir();
    // A directory opened as an example and then narrowed, never exec'd from:
    // the mode is the thing read back, so `write_exe` does not belong here.
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let f = speaks(vec![cycle(12, "2026-11-01T10:00:00Z")], Some("2-1-1"));
    read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    let history = d.path().join("history/acme-web");
    let mode = std::fs::metadata(&history).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o750, "the lines are not world-readable");
    // And a read that only moves its cursor, which makes the directory too.
    let e = dir();
    // The same: a directory whose mode is the answer, not a script run.
    std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    provision::history_lock(e.path(), "acme-web").unwrap();
    let mode = std::fs::metadata(e.path().join("history/acme-web"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o750, "the lock's directory too");
}

#[tokio::test]
async fn a_cursor_of_a_fantastic_length_is_refused_where_it_is_read() {
    // The file is the operator's to read, so it is read narrowly, as the
    // archive's own cursor is: the whole line never reaches the parse.
    let d = dir();
    put_cursor(d.path(), &"1".repeat(2000));
    let f = speaks(vec![], Some("1-1-1"));
    let e = read(&f, d.path(), at(1_762_000_000)).await.unwrap_err();
    assert!(e.contains("longer than"), "{e}");
    assert!(
        !f.calls().iter().any(|c| c.contains("history")),
        "nothing is asked of the factory: {:?}",
        f.calls()
    );
}

#[tokio::test]
async fn a_line_that_is_not_json_stays_on_disk_until_the_window_trims() {
    // A line this cannot read is the operator's, or the torn end of a write
    // that died: it is left out of what is printed, and it is what makes the
    // next read that trims also drop it, rather than being erased quietly by a
    // read that needed no trim at all.
    let d = dir();
    std::fs::create_dir_all(lines_path(d.path(), "acme-web").parent().unwrap()).unwrap();
    std::fs::write(
        lines_path(d.path(), "acme-web"),
        "not json\n{\"issue\":1,\"ended\":\"2026-11-01T10:00:00Z\"}\n",
    )
    .unwrap();
    let now = at(1_762_000_000);
    let f = speaks(vec![], Some("2-1-1"));
    let kept = read(&f, d.path(), now).await.unwrap();
    assert_eq!(printed(&kept), [1]);
    assert_eq!(
        std::fs::read_to_string(lines_path(d.path(), "acme-web")).unwrap(),
        "not json\n{\"issue\":1,\"ended\":\"2026-11-01T10:00:00Z\"}\n",
        "a read that appended nothing rewrote nothing"
    );
}

#[tokio::test]
async fn a_line_that_is_not_json_is_dropped_by_the_read_that_trims() {
    let d = dir();
    std::fs::create_dir_all(lines_path(d.path(), "acme-web").parent().unwrap()).unwrap();
    std::fs::write(
        lines_path(d.path(), "acme-web"),
        format!(
            "not json\n{{\"issue\":1,\"ended\":\"{}\"}}\n",
            ended_days_before(at(1_762_000_000), 30)
        ),
    )
    .unwrap();
    let now = at(1_762_000_000);
    let f = speaks(vec![cycle(2, &ended_days_before(now, 1))], Some("3-1-1"));
    let kept = read(&f, d.path(), now).await.unwrap();
    assert_eq!(printed(&kept), [2], "the 30-day-old line fell out");
    let text = std::fs::read_to_string(lines_path(d.path(), "acme-web")).unwrap();
    assert!(
        !text.contains("not json"),
        "the trim that ran dropped it too: {text}"
    );
}

#[tokio::test]
async fn a_read_that_drops_one_line_and_adds_one_still_rewrites_the_file() {
    // The test for the rewrite is what fell out of the window, not a length
    // that could tie with what came in.
    let d = dir();
    let now = at(1_762_000_000);
    let f = speaks(
        vec![
            cycle(1, &ended_days_before(now, 30)),
            cycle(2, &ended_days_before(now, 1)),
        ],
        Some("4-1-1"),
    );
    let kept = read(&f, d.path(), now).await.unwrap();
    assert_eq!(printed(&kept), [2]);
    assert_eq!(lines_of(d.path()).len(), 1, "the old line is off the disk");
}

#[tokio::test]
async fn a_zero_new_line_read_rewrites_nothing() {
    // The steady state: workshop polls, tehas has nothing new, and the file is
    // left exactly as it was however many unreadable lines sit in it, so a
    // poll never rewrites and fsyncs a file it did not change.
    let d = dir();
    put_cursor(d.path(), "9-1-1");
    std::fs::create_dir_all(lines_path(d.path(), "acme-web").parent().unwrap()).unwrap();
    let before = "not json\n{\"issue\":1,\"ended\":\"2026-11-01T10:00:00Z\"}\n";
    std::fs::write(lines_path(d.path(), "acme-web"), before).unwrap();
    for _ in 0..3 {
        let f = speaks(vec![], Some("9-2-1"));
        let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
        assert_eq!(kept_len(&kept), 1);
    }
    assert_eq!(
        std::fs::read_to_string(lines_path(d.path(), "acme-web")).unwrap(),
        before
    );
    assert_eq!(
        cursor_of(d.path()).as_deref(),
        Some("9-2-1"),
        "and it moved"
    );
}

// --- what the factory answers ---------------------------------------------

#[tokio::test]
async fn a_factory_industry_does_not_manage_is_not_asked() {
    let d = dir();
    let f = Fake::default();
    let unmanaged: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .filter(|w| *w != "history")
        .collect();
    f.answer("tehas@acme-web api --json", vec![api(&unmanaged)]);
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(
        why(&kept).contains(r#"not managed: the factory lacks "history""#),
        "{}",
        why(&kept)
    );
    assert_eq!(kept.print(), r#"{"api":1,"lines":null}"#);
    assert_eq!(kept.status(), 1);
    assert!(
        !f.calls().iter().any(|c| c.contains("history --json")),
        "a factory that does not speak it is not asked: {:?}",
        f.calls()
    );
    assert_eq!(cursor_of(d.path()), None, "and its cursor stays unread");
}

#[tokio::test]
async fn a_refusal_that_names_the_feature_is_no_answer_like_any_other() {
    let d = dir();
    let f = Fake::default();
    f.answer("tehas@acme-web api --json", vec![api(&factory_api::NEEDED)]);
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(64, "", r#"tehas: the factory lacks "history""#)],
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(why(&kept).contains("lacks"), "{}", why(&kept));
    assert_eq!(kept.print(), r#"{"api":1,"lines":null}"#);
    assert_eq!(kept.status(), 1);
    assert_eq!(cursor_of(d.path()), None);
}

#[tokio::test]
async fn a_factory_that_fails_for_another_reason_is_not_said_to_lack_it() {
    let d = dir();
    let f = Fake::default();
    f.answer("tehas@acme-web api --json", vec![api(&factory_api::NEEDED)]);
    // Exit 1 with no object is how tehas says "not yet"; a refusal that names
    // another reason must not be shown as a factory with no history, since the
    // panel reads that as a factory that did no work.
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(1, "", "tehas: no state database")],
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    let why = why(&kept);
    assert!(!why.contains("lacks"), "{why}");
    assert!(why.contains("no state database"), "{why}");
    // The panel prints the same either way: no lines, never a 0.
    assert_eq!(kept.print(), r#"{"api":1,"lines":null}"#);
    assert_eq!(kept.status(), 1);
}

#[tokio::test]
async fn a_history_command_that_fails_by_the_tool_itself_is_no_answer() {
    let d = dir();
    let f = Fake::default();
    f.answer("tehas@acme-web api --json", vec![api(&factory_api::NEEDED)]);
    // Exit 64, tehas's own refusal: a tool that could not read its state has no
    // history to give, whatever it said while saying so.
    f.answer(
        "tehas@acme-web history --json --after",
        vec![out(64, "", "tehas: no state database")],
    );
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert!(why(&kept).contains("no state database"), "{}", why(&kept));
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
    let kept = read(&f, d.path(), at(1_762_000_000)).await.unwrap();
    assert_eq!(kept_len(&kept), 1, "{:?}", f.calls());
}

// --- the answer itself, with no factory and no clock ----------------------

#[test]
fn an_answer_is_read_whichever_way_tehas_exited() {
    let lines = vec![cycle(12, "2026-11-01T10:00:00Z")];
    for status in [0, 1] {
        // tehas exits 1 with the object still printed on a fail or a stale
        // file, as `Output::status` reads it.
        let a = {
            let good = history_answer(lines.clone(), Some("1-1-1"));
            Output {
                status: Some(status),
                stdout: good.stdout,
                stderr: String::new(),
                stderr_bytes: 0,
            }
        };
        match history_answer_of(&a) {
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
        r#"{"api":2,"runs":[]}"#,
        r#"{"runs":[]}"#,
        r#"{"api":"1","runs":[]}"#,
    ];
    for bad in bad {
        match history_answer_of(&out(0, bad, "")) {
            Read::NoAnswer(_) => {}
            other => panic!("{bad}: {other:?}"),
        }
    }
}

#[test]
fn an_answer_with_no_cycles_has_no_lines_rather_than_none_to_read() {
    // A factory with nothing finished prints the empty list: that is a window
    // with nothing in it, which the panel shows as it is.
    match history_answer_of(&out(0, r#"{"api":1,"runs":[]}"#, "")) {
        Read::Lines { lines, next } => {
            assert!(lines.is_empty());
            assert!(next.is_none());
        }
        other => panic!("{other:?}"),
    }
    // One longer than another answer may be is read as well.
    let long = format!("{}{}", r#"{"api":1,"runs":[]}"#, " ".repeat(9 << 20));
    assert!(matches!(
        history_answer_of(&out(0, &long, "")),
        Read::Lines { .. }
    ));
}

#[test]
fn an_answer_whose_cycles_are_not_a_list_is_no_answer() {
    // tehas always prints `runs`: left out, null or not a list, the window
    // is no answer, not a window with nothing in it.
    for bad in [
        r#"{"api":1}"#,
        r#"{"api":1,"runs":null,"next":null}"#,
        r#"{"api":1,"runs":"x"}"#,
        r#"{"api":1,"runs":3}"#,
        r#"{"api":1,"runs":{"issue":1}}"#,
    ] {
        assert!(
            matches!(history_answer_of(&out(0, bad, "")), Read::NoAnswer(_)),
            "{bad}"
        );
    }
}

#[test]
fn an_answer_of_nothing_at_all_is_no_answer() {
    // Exit 0 with no object: tehas always prints one, so this read keeps its
    // cursor rather than believing it read the history.
    assert!(matches!(
        history_answer_of(&out(0, "", "")),
        Read::NoAnswer(_)
    ));
    assert!(matches!(
        history_answer_of(&out(0, "  \n", "")),
        Read::NoAnswer(_)
    ));
}

#[test]
fn an_answer_that_is_not_text_is_no_answer() {
    let a = Output {
        status: Some(0),
        stdout: vec![0xff, 0xfe, 0x00],
        stderr: String::new(),
        stderr_bytes: 0,
    };
    match history_answer_of(&a) {
        Read::NoAnswer(why) => assert!(why.contains("UTF-8"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_answer_far_too_long_is_no_answer() {
    // One line of the factory's history is a few hundred bytes; a tehas that
    // printed a gigabyte is not a factory that finished a lot of work.
    let big = format!(
        r#"{{"api":1,"runs":[],"filler":"{}"}}"#,
        "x".repeat(64 << 20)
    );
    match history_answer_of(&out(0, &big, "")) {
        Read::NoAnswer(why) => assert!(why.contains("longer than this reads"), "{why}"),
        Read::Lines { .. } => panic!("it was read"),
    }
}

#[test]
fn a_refusal_names_the_factorys_own_words() {
    match history_answer_of(&out(
        70,
        "",
        "tehas: history is not a command of this release",
    )) {
        Read::NoAnswer(why) => {
            assert!(why.contains("exit 70"), "{why}");
            assert!(why.contains("not a command"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refusal_shows_one_line_of_what_tehas_printed() {
    match history_answer_of(&out(2, "first line\nsecond line\n", "")) {
        Read::NoAnswer(why) => {
            assert!(why.contains("first line"), "{why}");
            assert!(!why.contains("second line"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refusal_shows_a_bounded_answer_even_when_the_backend_kept_it_whole() {
    // The gate logs one line per request. The error half of an answer reaches
    // this reader already bounded by the backend (`backend::first_line`, see
    // the test below); the answer half is bounded here, in the module, so a
    // tehas that printed a page on standard output gives the gate one line of
    // it and not the page.
    let long = "y".repeat(5_000);
    let a = Output {
        status: Some(2),
        stdout: format!("first {long}\nsecond {long}").into_bytes(),
        stderr: first_line("one tehas said this\ntwo it did not".as_bytes()),
        stderr_bytes: 0,
    };
    match history_answer_of(&a) {
        Read::NoAnswer(why) => {
            assert_eq!(why.lines().count(), 1, "{} lines", why.lines().count());
            assert!(why.contains("one tehas said this"), "{why}");
            assert!(!why.contains("two it did not"), "{why}");
            assert!(why.contains("first y"), "{why}");
            assert!(!why.contains("second y"), "the page came through: {why}");
            assert!(why.chars().count() < 500, "{} chars", why.chars().count());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refusal_shows_one_bounded_line_of_the_factorys_error() {
    // What the backend hands over for a command is already one bounded line, as
    // `backend::first_line` makes it; the module shows that line whole, so a
    // refusal's reason carries the words tehas said and no more.
    let a = Output {
        status: Some(70),
        stdout: Vec::new(),
        stderr: first_line("tehas: no state database\nand a second line".as_bytes()),
        stderr_bytes: 0,
    };
    match history_answer_of(&a) {
        Read::NoAnswer(why) => {
            assert_eq!(why.lines().count(), 1, "{why}");
            assert!(why.contains("no state database"), "{why}");
            assert!(!why.contains("second line"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refusal_shows_a_bounded_line_of_what_tehas_printed() {
    // The gate prints one line per request, so neither half of a refusal
    // reaches it whole however much tehas printed.
    let long = "x".repeat(2_000);
    match history_answer_of(&out(2, &long, &long)) {
        Read::NoAnswer(why) => {
            assert!(why.lines().count() <= 1, "{why}");
            assert!(why.chars().count() < 900, "{} chars", why.chars().count());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_refusal_is_no_answer_and_keeps_what_tehas_said() {
    // A refusal that names a missing command is no answer like any other:
    // every factory industry manages has the command, so the gate prints no
    // lines for it and logs what tehas said.
    for (stdout, stderr, kept) in [
        ("", r#"tehas: the factory lacks "history""#, "lacks"),
        (
            "",
            "tehas: history is not a command of this release",
            "not a command",
        ),
        (
            "",
            "tehas: the log lacks a history of its own",
            "the log lacks",
        ),
        (r#"the factory lacks "history""#, "", "lacks"),
    ] {
        let a = Output {
            status: Some(64),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.to_owned(),
            stderr_bytes: 0,
        };
        match history_answer_of(&a) {
            Read::NoAnswer(why) => assert!(why.contains(kept), "{why}"),
            other => panic!("{stdout} / {stderr}: {other:?}"),
        }
    }
}

// --- the lock --------------------------------------------------------------

#[test]
fn one_read_of_a_project_holds_the_lock() {
    let d = dir();
    std::fs::create_dir_all(d.path().join("history/acme-web")).unwrap();
    let held = provision::history_lock(d.path(), "acme-web").unwrap();
    let e = match provision::history_lock(d.path(), "acme-web") {
        Ok(_) => panic!("a second read took the lock"),
        Err(settings::Locked::Held(path)) => path,
        Err(settings::Locked::Failed(e)) => panic!("{e}"),
    };
    assert!(e.contains("history.lock"), "{e}");
    // The lock lives in the project's history directory. The archive's own
    // lock lives in the same directory under its own name: the two commands
    // hold different locks and move different cursor files, so each has one
    // reader of its own cursor and neither waits for the other.
    assert!(e.contains("history/acme-web"), "{e}");
    drop(held);
    assert!(provision::history_lock(d.path(), "acme-web").is_ok());
}
