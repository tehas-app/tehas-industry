//! `industry factory archive <project>` against a fake runner: the cursor
//! moves only once the copy has come down, a failure leaves it where it was,
//! and an archive directory that is not there stops the command before a
//! machine is touched.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use industry::archive::{
    FIRST_CURSOR, archive, check_dir, cursor_path, next_cursor, read_cursor, write_cursor,
};
use industry::backend::Output;
use industry::create::{Machine, Runner};

/// The answers a run of the export step gives.
fn exported(next: &str) -> Output {
    out(0, &format!("{{\"cycles\":2,\"next\":\"{next}\"}}"), "")
}

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// Answers by the start of the command line; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, Output>>,
    calls: RefCell<Vec<String>>,
    said: RefCell<Vec<String>>,
}

impl Fake {
    /// A machine whose factory user has uid and gid 1000, so the steps that
    /// run as that user can be built.
    fn new() -> Self {
        let f = Self::default();
        // What `ids` asks the machine for: a plain `incus exec`, answered by
        // the start of the command.
        f.answer("incus exec acme-web -- id -u tehas", out(0, "1000", ""));
        f.answer("incus exec acme-web -- id -g tehas", out(0, "1000", ""));
        f
    }

    /// What the machine answers when it is not there at all: `ids` stops the
    /// run before its archive directory is made ready.
    fn no_machine(&self) -> &Self {
        self.refuse("-- id -", "incus: Instance not found")
    }

    fn answer(&self, starts: &str, o: Output) -> &Self {
        self.answers.borrow_mut().insert(starts.to_owned(), o);
        self
    }

    /// Answer any command whose line contains `text`.
    fn containing(&self, text: &str, o: Output) -> &Self {
        self.answers
            .borrow_mut()
            .insert(format!("#contains:{text}"), o);
        self
    }

    /// Refuse a command whose line contains `text`.
    fn refuse(&self, text: &str, stderr: &str) -> &Self {
        self.containing(text, out(1, "", stderr))
    }

    /// A key for a command the factory's user runs: `as_user` puts the
    /// working directory and the runtime environment in front of it, so the
    /// part a test cares about is found by matching anywhere in the line
    /// (see `containing`), not at its start.
    fn as_user(cmd: &[&str]) -> String {
        format!("runuser -u tehas -- {}", cmd.join(" "))
    }

    /// Answer a command the factory's user runs, whatever `as_user` puts in
    /// front of it.
    fn as_user_answer(&self, cmd: &[&str], o: Output) -> &Self {
        self.containing(&Fake::as_user(cmd), o)
    }

    /// The `ask:` or `run:` a recorded line starts with.
    fn how(line: &str) -> Option<&str> {
        match line.split_once(": ") {
            Some((how, _)) if how == "ask" || how == "run" => Some(how),
            _ => None,
        }
    }

    /// The command, with the `ask:` or `run:` a recorded line starts with
    /// taken off: answers are keyed on the command, not on how it was asked.
    fn command(line: &str) -> &str {
        match Fake::how(line) {
            Some(_) => &line[5..],
            None => line,
        }
    }

    fn reply(&self, line: &str) -> Output {
        let answers = self.answers.borrow();
        let command = Fake::command(line);
        if let Some((_, o)) = answers
            .iter()
            .filter(|(k, _)| k.starts_with("#contains:"))
            .rev()
            .find(|(k, _)| command.contains(&k["#contains:".len()..]))
        {
            return o.clone();
        }
        // The longest key that matches wins: a key naming the command the
        // factory's user runs is more exact than one naming the machine it
        // is execed on.
        answers
            .iter()
            .filter(|(k, _)| !k.starts_with("#contains:") && command.contains(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, o)| o.clone())
            .unwrap_or_else(|| out(0, "", ""))
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn ran(&self, start: &str) -> bool {
        self.calls()
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .any(|c| c.contains(start))
    }

    /// The lines with `text` in them, in the order they ran, with the lines
    /// `run_steps` said filtered out.
    fn lines(&self, text: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| Fake::how(c).is_some())
            .filter(|c| c.contains(text))
            .collect()
    }

    fn said(&self) -> Vec<String> {
        self.said.borrow().clone()
    }

    /// Every call is recorded with how it was asked, so a test can tell a
    /// quiet call from one whose output goes to the terminal.
    fn record(&self, how: &str, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{how}: {program} {}", args.join(" "));
        let o = self.reply(&line);
        self.calls.borrow_mut().push(line);
        Ok(o)
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.record("ask", program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.record("run", program, args)
    }
}

fn machine() -> Machine<'static> {
    Machine {
        name: "acme-web",
        user: "tehas",
        image: "images:ubuntu/26.04",
        cpus: 4,
        memory_gib: 8,
    }
}

/// A directory removed when the test ends.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-archive-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A run into `dir`, with what it said.
fn run(f: &Fake, dir: &Path) -> Result<(), String> {
    let mut said = f.said.borrow_mut();
    archive(f, &machine(), dir, &mut |line| {
        said.push(line.to_owned());
    })
}

/// The steps a run answers, so it reaches the copy and the cursor: the
/// directory `mktemp -d` names, and an export that moved on to `next`.
fn steps(f: &Fake, tmp: &str, next: &str) {
    f.as_user_answer(
        &["mktemp", "-d", "--", "/tmp/industry-archive.XXXXXXXXXX"],
        out(0, &format!("{tmp}\n"), ""),
    );
    f.as_user_answer(&["bash", "-c"], exported(next));
}

/// The same, with the export printing `stdout` as it did: not always JSON.
fn steps_plain(f: &Fake, tmp: &str, stdout: &str) {
    f.as_user_answer(
        &["mktemp", "-d", "--", "/tmp/industry-archive.XXXXXXXXXX"],
        out(0, &format!("{tmp}\n"), ""),
    );
    f.as_user_answer(&["bash", "-c"], out(0, stdout, ""));
}

#[test]
fn a_cursor_file_is_the_first_line_of_the_file() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "1731-4-9").unwrap();
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "1731-4-9");
    assert_eq!(
        cursor_path(&d.0, "acme-web"),
        d.0.join("history/acme-web/cursor")
    );
    // One line, so a reader of the archive takes the whole file as the cursor.
    let text = std::fs::read_to_string(cursor_path(&d.0, "acme-web")).unwrap();
    assert_eq!(text, "1731-4-9\n");
}

#[test]
fn no_cursor_file_starts_at_the_export_start() {
    let d = dir();
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), FIRST_CURSOR);
}

#[test]
fn a_cursor_file_with_nothing_on_its_line_is_refused() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "").unwrap();
    let e = read_cursor(&d.0, "acme-web").unwrap_err();
    assert!(e.contains("cursor"), "{e}");
}

#[test]
fn writing_a_cursor_leaves_no_temporary_file() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "1-1-1").unwrap();
    write_cursor(&d.0, "acme-web", "2-1-1").unwrap();
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "2-1-1");
    let left: Vec<String> = std::fs::read_dir(d.0.join("history/acme-web"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["cursor"]);
}

#[test]
fn the_next_of_an_export_is_its_answer_or_nothing() {
    let next = |json: &str| next_cursor(json).unwrap();
    assert_eq!(
        next(r#"{"cycles":3,"next":"9-2-1"}"#).as_deref(),
        Some("9-2-1")
    );
    assert_eq!(next(r#"{"cycles":0}"#), None);
    assert_eq!(next(r#"{"cycles":0,"next":null}"#), None);
    assert!(next_cursor("not json").is_err());
    assert!(
        next_cursor(r#"{"next":7}"#).is_err(),
        "next is not a cursor"
    );
}

#[test]
fn an_archive_that_is_not_there_is_refused_before_the_runner_is_asked() {
    let f = Fake::new();
    let missing = std::env::temp_dir().join(format!("industry-archive-missing-{}", process::id()));
    let _ = std::fs::remove_dir_all(&missing);
    let e = check_dir(&missing).unwrap_err();
    assert!(e.contains("no archive directory"), "{e}");
    assert!(f.calls().is_empty(), "{:?}", f.calls());
}

#[test]
fn an_archive_that_is_a_file_is_refused() {
    let d = dir();
    let file = d.0.join("not-a-dir");
    std::fs::write(&file, "x").unwrap();
    let e = check_dir(&file).unwrap_err();
    assert!(e.contains("not a directory"), "{e}");
}

/// The whole run, in order: the export as the factory's user, the copy down,
/// the temporary directory removed, and the cursor written after the copy.
#[test]
fn the_cursor_moves_only_after_the_copy_has_arrived() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive-abc", "41-2-3");

    run(&f, &d.0).unwrap();

    let calls = f.calls();
    let at = |t: &str| {
        calls
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .position(|c| c.contains(t))
            .unwrap_or_else(|| panic!("no line with {t:?}: {calls:#?}"))
    };
    let export = at("tehas export --json --after '0-1-1' '/tmp/industry-archive-abc'");
    let pull = at("incus file pull --recursive acme-web:/tmp/industry-archive-abc/cycles");
    let rm = at("-- rm -rf -- /tmp/industry-archive-abc");
    assert!(export < pull, "the copy follows the export: {calls:#?}");
    assert!(pull < rm, "the copy is removed after it: {calls:#?}");
    assert_eq!(
        read_cursor(&d.0, "acme-web").unwrap(),
        "41-2-3",
        "the cursor is the export's next"
    );
    assert!(
        std::fs::metadata(d.0.join("history/acme-web/cursor")).is_ok(),
        "the cursor is kept in the archive"
    );
}

#[test]
fn the_export_runs_as_the_factorys_user_outside_its_home() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "7-1-1");
    run(&f, &d.0).unwrap();

    let export = f
        .lines("tehas export")
        .into_iter()
        .next()
        .expect("the export ran");
    assert!(
        export.contains(
            "/home/tehas/tehas/current/bin/tehas export --json --after '0-1-1' '/tmp/exp'"
        ),
        "{export}"
    );
    assert!(export.contains(". /home/tehas/tehas/env.sh"), "{export}");
    assert!(
        export.contains("runuser -u tehas"),
        "as the factory's user: {export}"
    );
    assert!(
        export.contains("incus exec acme-web"),
        "on the machine: {export}"
    );
    // tehas never writes an export under the factory's home, and industry
    // asks for it outside: nothing of the factory is left in /tmp by this.
    assert!(!export.contains("/home/tehas/exp"), "{export}");
}

#[test]
fn the_copy_lands_in_the_archive_by_factory() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "7-1-1");
    run(&f, &d.0).unwrap();

    let pull = f
        .lines("incus file pull")
        .into_iter()
        .next()
        .expect("the copy ran")
        .split(" -- ")
        .last()
        .unwrap()
        .to_owned();
    assert!(
        pull.contains("acme-web:/tmp/exp/cycles"),
        "from the export's cycles: {pull}"
    );
    assert!(
        pull.ends_with(&format!("{}/history/acme-web/cycles", d.0.display())),
        "into the factory's history: {pull}"
    );
    assert!(f.ran("file pull --recursive"), "{:?}", f.calls());
}

/// The point of the cursor: a copy that did not arrive must be copied again.
#[test]
fn a_failed_copy_leaves_the_cursor_as_it_was() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "10-1-1").unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "99-1-1");
    f.refuse("file pull", "incus: no such file");

    let e = run(&f, &d.0).unwrap_err();
    assert!(e.contains("copy the cycles"), "{e}");
    assert_eq!(
        read_cursor(&d.0, "acme-web").unwrap(),
        "10-1-1",
        "those cycles are copied again next time"
    );
    assert!(
        !f.ran("incus exec acme-web --cwd / --env XDG_RUNTIME_DIR=/run/user/1000 --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus --env PATH=/usr/bin -- runuser -u tehas -- rm"),
        "{:?}",
        f.calls()
    );
}

#[test]
fn a_failed_export_leaves_the_cursor_and_removes_its_directory() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "10-1-1").unwrap();
    let f = Fake::new();
    f.as_user_answer(
        &["mktemp", "-d", "--", "/tmp/industry-archive.XXXXXXXXXX"],
        out(0, "/tmp/exp\n", ""),
    );
    f.refuse("tehas export", "tehas: no state database");

    let e = run(&f, &d.0).unwrap_err();
    assert!(e.contains("export the cycles"), "{e}");
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "10-1-1");
    assert!(
        !f.ran("incus file pull"),
        "nothing is copied from a failed export: {:?}",
        f.calls()
    );
    assert_eq!(
        f.lines("rm -rf -- /tmp/exp").len(),
        1,
        "the temporary directory goes: {:?}",
        f.calls()
    );
}

#[test]
fn an_export_with_nothing_new_keeps_the_cursor() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "10-1-1").unwrap();
    let f = Fake::new();
    steps_plain(&f, "/tmp/exp", r#"{"cycles":0}"#);

    run(&f, &d.0).unwrap();

    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "10-1-1");
    assert!(
        f.said().iter().any(|l| l.contains("the cursor stays")),
        "{:?}",
        f.said()
    );
}

/// The first run of a factory the archive has never seen asks for everything
/// from tehas's own start.
#[test]
fn no_cursor_file_sends_the_start_of_the_history() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "1-1-1");
    run(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '0-1-1'"), "{export}");
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "1-1-1");
}

#[test]
fn a_second_run_asks_for_only_what_the_cursor_misses() {
    let d = dir();
    write_cursor(&d.0, "acme-web", "20-3-2").unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "35-1-1");
    run(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '20-3-2'"), "{export}");
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "35-1-1");
}

#[test]
fn a_machine_that_is_not_up_is_said_before_the_archive_is_written() {
    let d = dir();
    let f = Fake::new();
    f.no_machine();

    let e = run(&f, &d.0).unwrap_err();
    assert!(e.contains("no running machine"), "{e}");
    assert!(
        !std::fs::metadata(d.0.join("history")).is_ok(),
        "the archive is not made ready for a machine that is not there"
    );
}

#[test]
fn a_directory_that_mktemp_cannot_name_stops_the_run() {
    let d = dir();
    let f = Fake::new();
    f.refuse(
        "runuser -u tehas -- mktemp -d",
        "mktemp: No space left on device",
    );

    let e = run(&f, &d.0).unwrap_err();
    assert!(e.contains("make a directory for the export"), "{e}");
    assert!(!f.ran("incus file pull"), "{:?}", f.calls());
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), FIRST_CURSOR);
}

#[test]
fn an_answer_that_is_not_json_stops_the_run_before_the_copy() {
    let d = dir();
    let f = Fake::new();
    steps_plain(&f, "/tmp/exp", "tehas: written 3 cycles\n");

    let e = run(&f, &d.0).unwrap_err();
    assert!(e.contains("tehas export"), "{e}");
    assert!(
        !f.ran("incus file pull"),
        "nothing is copied on an answer that cannot be read: {:?}",
        f.calls()
    );
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), FIRST_CURSOR);
}

/// A leftover of the removal is worth saying and not failing: the copy is
/// already in the archive and the cursor has moved.
#[test]
fn a_temporary_directory_left_on_the_machine_is_said_and_not_fatal() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "8-1-1");
    f.refuse(
        "runuser -u tehas -- rm -rf -- /tmp/exp",
        "rm: Permission denied",
    );

    run(&f, &d.0).unwrap();
    assert_eq!(read_cursor(&d.0, "acme-web").unwrap(), "8-1-1");
    assert!(
        f.said()
            .iter()
            .any(|l| l.contains("remove the export's directory")),
        "{:?}",
        f.said()
    );
}

#[test]
fn the_export_is_asked_and_not_run_to_the_terminal() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/exp", "8-1-1");
    run(&f, &d.0).unwrap();

    // The export is asked for its answer, so its line is recorded as a quiet
    // call; the copy's steps are the ones run_steps reports.
    assert!(
        f.lines("ask: incus exec acme-web --cwd /home/tehas")
            .iter()
            .any(|c| c.contains("tehas export")),
        "the export is asked quietly, for its answer: {:?}",
        f.calls()
    );
    assert!(
        f.lines("run: incus file pull")
            .iter()
            .any(|c| c.contains("--recursive")),
        "the copy is run, not asked: {:?}",
        f.calls()
    );
}
