//! `industry factory archive <project>` against a fake runner: the cursor
//! moves only once the copy has come down, a failure leaves it where it was,
//! and an archive directory that is not there stops the command before a
//! machine is touched.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Duration;

use provision::analytics;
use provision::archive::{self, FIRST_CURSOR, archive, check_dir};
use provision::backend::Output;
use provision::create::{Machine, Runner};
use testing::TestDir;

/// The answers a run of the export step gives: `next` is the cursor it
/// names, and the count is what the export says it wrote.
fn exported(cycles: u64, next: &str) -> Output {
    out(
        0,
        &format!("{{\"cycles\":{cycles},\"next\":\"{next}\"}}"),
        "",
    )
}

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// Answers by the start of the command line, or anywhere in it for the
/// answers registered with [`Fake::containing`]; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, Output>>,
    /// Answers for any line that has the text, asked before the others, the
    /// way `tests/common`'s `Host` does it. Last registered wins, so a test
    /// can answer one command specially after registering it generally.
    containing: RefCell<Vec<(String, Output)>>,
    calls: RefCell<Vec<String>>,
    said: RefCell<Vec<String>>,
    /// What each `input` call was given on its standard input.
    stdin: RefCell<Vec<Vec<u8>>>,
    /// The bound each `input_within` call was given: the fake has no clock,
    /// so a test reads what the real runner would wait.
    bounds: RefCell<Vec<Duration>>,
    /// The bound each `run_env_within` call was given, kept apart from the
    /// bounds of the posts so each says one thing.
    run_bounds: RefCell<Vec<Duration>>,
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

    /// Answer a command whose line starts with `starts`.
    fn answer(&self, starts: &str, o: Output) -> &Self {
        self.answers.borrow_mut().insert(starts.to_owned(), o);
        self
    }

    /// Answer any command whose line contains `text`, before the answers by
    /// the start of the line.
    fn containing(&self, text: &str, o: Output) -> &Self {
        self.containing.borrow_mut().push((text.to_owned(), o));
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

    /// Whether the removal of the export's directory was asked of the
    /// machine. Named rather than spelled out in a test: what `as_user` puts
    /// in front of the command is its own business.
    fn removed(&self, tmp: &str) -> bool {
        self.ran(&format!("runuser -u tehas -- rm -rf -- {tmp}"))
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
        let command = Fake::command(line);
        // A substring answer first, the last one registered: `as_user` puts
        // the working directory and the runtime environment in front of a
        // command the factory's user runs, so those are answered by what is
        // anywhere in the line.
        if let Some((_, o)) = self
            .containing
            .borrow()
            .iter()
            .rev()
            .find(|(t, _)| command.contains(t.as_str()))
        {
            return o.clone();
        }
        // Then the longest key that the command contains: a key naming the
        // command the factory's user runs is more exact than one naming the
        // machine it is execed on.
        self.answers
            .borrow()
            .iter()
            .filter(|(k, _)| command.contains(k.as_str()))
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
        // What a pull of one file makes, so the run can rename it whole: the
        // fake runs no `incus`.
        if o.ok()
            && line.contains("incus file pull ")
            && let Some(dest) = args.last().filter(|d| d.ends_with(".part"))
        {
            std::fs::write(dest, b"SQLite format 3\0").unwrap();
        }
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

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.stdin.borrow_mut().push(stdin.to_vec());
        self.record("ask", program, args)
    }

    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        self.bounds.borrow_mut().push(bound);
        self.input(program, args, stdin)
    }

    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        _env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        self.run_bounds.borrow_mut().push(bound);
        self.run(program, args)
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

fn dir() -> TestDir {
    TestDir::new("industry-archive")
}

/// A run into `dir`, with what it said. Named for what it does: `Fake::run`
/// is the `Runner` method that records a step, so a helper called `run` here
/// would be the same word for two things.
fn run_archive(f: &Fake, dir: &Path) -> Result<(), String> {
    run_archive_at(f, dir, NOW, None)
}

/// The clock of a run: the analytics copy is named for it.
const NOW: u64 = 1_792_800_000;
/// The key of the tests' warehouse: a test asserts it is never printed.
const KEY: &str = "whk-SECRET-archive-key";
/// The bound the copy step carries, as `archive` sets it: the test reads the
/// same number so a change there shows up here. It is past what the copy's
/// `timeout` can take, four hours plus the kill, so `timeout` ends the copy
/// first.
const COPY_BOUND: Duration = Duration::from_secs(4 * 60 * 60 + 30 + 30);

/// A run at `now`, posting to `post` when it is given.
fn run_archive_at(
    f: &Fake,
    dir: &Path,
    now: u64,
    post: Option<&analytics::Post<'_>>,
) -> Result<(), String> {
    let mut said = f.said.borrow_mut();
    archive(f, &machine(), dir, now, post, &mut |line: &str| {
        said.push(line.to_owned());
    })
}

/// The steps a run answers, so it reaches the copy and the cursor: the
/// directory `mktemp -d` names, and an export that moved on to `next`. Its
/// tehas has no analytics, so the run stops at the cursor.
fn steps(f: &Fake, tmp: &str, next: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], exported(2, next));
    no_analytics(f);
}

/// The same, with the export printing `stdout` as it did: not always JSON.
fn steps_plain(f: &Fake, tmp: &str, stdout: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], out(0, stdout, ""));
    no_analytics(f);
}

/// `tehas api --json` of a factory, naming `features`.
fn api(features: &[&str]) -> Output {
    let features: Vec<String> = features.iter().map(|f| format!("{f:?}")).collect();
    out(
        0,
        &format!(
            "{{\"api\":1,\"tehas\":\"v0.21.0\",\"repo\":\"acme/web\",\"features\":[{}]}}",
            features.join(",")
        ),
        "",
    )
}

/// A factory whose tehas does not name the analytics feature.
fn no_analytics(f: &Fake) {
    f.containing("tehas api --json", api(&["status", "limit"]));
}

/// The answer of `mktemp` a test wants the run to be given. The command is
/// answered anywhere in its line, so this registers a substring answer: the
/// last one registered wins, which is what lets a test answer the one
/// `mktemp` command of the run however `Fake::new` answered before it.
fn mktemp_answers(f: &Fake, stdout: &str) {
    f.containing("-- runuser -u tehas -- mktemp", out(0, stdout, ""));
}

/// What the copy makes of the export: the fake runs no `incus`, so the
/// directory the copy names is made here for the tests that read it back.
fn copied(d: &Path) {
    std::fs::create_dir_all(d.join("history/acme-web/cycles")).unwrap();
}

/// The cursor of `project` as the archive holds it, or None when it has no
/// file: the cursor's only reader is the command, so the tests read its file.
fn cursor_file(dir: &Path, project: &str) -> Option<String> {
    match std::fs::read_to_string(archive::cursor_path(dir, project)) {
        Ok(text) => Some(text.lines().next().unwrap_or_default().trim().to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{}: {e}", archive::cursor_path(dir, project).display()),
    }
}

/// `project`'s cursor written by hand, to set where a run starts.
fn put_cursor(dir: &Path, project: &str, text: &str) {
    let path = archive::cursor_path(dir, project);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{text}\n")).unwrap();
}

#[test]
fn the_archive_layout_has_one_owner() {
    let d = dir();
    assert_eq!(
        archive::cursor_path(d.path(), "acme-web"),
        d.path().join("history/acme-web/cursor")
    );
    assert_eq!(
        archive::cycles_dir(d.path(), "acme-web"),
        d.path().join("history/acme-web/cycles")
    );
    // The names the copies go under, and the cursor beside them.
    assert_eq!(archive::CYCLES, "cycles");
    assert_eq!(archive::CURSOR, "cursor");
}

#[test]
fn a_name_that_is_not_a_factory_name_keeps_the_history_inside_the_archive() {
    let d = dir();
    // The command refuses such a name before it gets here; the helper still
    // composes nothing outside the archive (the same refusal as Scratch).
    assert_eq!(
        archive::history_dir(d.path(), "../evil"),
        d.path().join("history").join("-")
    );
}

#[test]
fn a_cursor_is_three_groups_of_digits_or_nothing() {
    for good in ["0-1-1", "1731-4-9", "1-1-1"] {
        assert!(archive::Cursor::parse(good).is_ok(), "{good}");
    }
    for bad in [
        "", "1-1", "1-1-1-1", "a-1-1", "1--1", "0-1-1 ", "$(x)", "1-1-\n",
    ] {
        let e = archive::Cursor::parse(bad).unwrap_err();
        assert!(e.contains("is not a cursor"), "{bad}: {e}");
    }
}

#[test]
fn a_cursor_file_is_the_first_line_of_the_file() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "1731-4-9");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1731-5-1");
    run_archive(&f, d.path()).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(
        export.contains("--after '1731-4-9'"),
        "the run asked from the cursor's line: {export}"
    );
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1731-5-1");
    // One line, so a reader of the archive takes the whole file as the cursor.
    let text = std::fs::read_to_string(archive::cursor_path(d.path(), "acme-web")).unwrap();
    assert_eq!(text, "1731-5-1\n");
}

#[test]
fn no_cursor_file_starts_at_the_export_start() {
    let d = dir();
    assert_eq!(cursor_file(d.path(), "acme-web"), None);
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(
        export.contains(&format!("--after '{FIRST_CURSOR}'")),
        "the first run starts where tehas does: {export}"
    );
}

#[test]
fn a_cursor_file_with_nothing_on_its_line_is_refused() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("no cursor on its first line"), "{e}");
    assert!(
        !f.ran("mktemp"),
        "nothing runs on the machine: {:?}",
        f.calls()
    );
}

/// The most likely operator mistake: an editor left open on the cursor file.
/// It is said at that file, not by tehas exiting 64 on the export.
#[test]
fn a_cursor_file_that_is_not_a_cursor_is_refused_by_name() {
    for bad in ["garbage", "1-1", "a-1-1", "0-1-1; rm -rf /"] {
        let d = dir();
        put_cursor(d.path(), "acme-web", bad);
        let f = Fake::new();
        steps(&f, "/tmp/industry-archive.exp", "1-1-1");

        let e = run_archive(&f, d.path()).unwrap_err();
        assert!(e.contains("is not a cursor"), "{bad}: {e}");
        assert!(
            e.contains("history/acme-web/cursor"),
            "{bad}: the file is named: {e}"
        );
        assert!(!f.ran("mktemp"), "{bad}: {:?}", f.calls());
    }
}

#[test]
fn a_cursor_line_that_is_too_long_is_refused() {
    let d = dir();
    put_cursor(d.path(), "acme-web", &"1".repeat(200));
    let f = Fake::new();

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("longer than"), "{e}");
    assert!(!f.ran("mktemp"), "{:?}", f.calls());
}

#[test]
fn writing_a_cursor_leaves_no_temporary_file_and_holds_only_its_cursor() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.one", "1-1-1");
    run_archive(&f, d.path()).unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.two", "2-1-1");
    run_archive(&f, d.path()).unwrap();
    copied(d.path());

    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "2-1-1");
    let mut left: Vec<String> = std::fs::read_dir(d.path().join("history/acme-web"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    // The cursor and the copies, and no staging file left behind.
    assert_eq!(left, ["cursor", "cycles"]);
}

/// The staging file is this process's own, so two runs of one project never
/// write the same temporary name.
#[test]
fn the_cursor_is_staged_under_a_name_of_its_own() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, d.path()).unwrap();
    // This is the test's own process, so the name is known: no bare
    // `cursor.tmp` is left, and no other name either.
    let staged = d
        .path()
        .join("history/acme-web")
        .join(format!("cursor.tmp.{}", process::id()));
    assert!(staged.starts_with(d.path().join("history/acme-web")));
    assert!(!staged.exists(), "the rename took it: {:?}", staged);
    assert!(!d.path().join("history/acme-web/cursor.tmp").exists());
}

#[test]
fn the_archive_directories_are_not_readable_by_others() {
    let d = dir();
    // A directory opened as an example and then narrowed. Nothing is exec'd
    // from it, so there is no `ETXTBSY` here: the mode itself is what the
    // test reads back, and `write_exe` could not answer that question.
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, d.path()).unwrap();

    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let history = d.path().join("history/acme-web");
    assert_eq!(mode(&history), 0o750, "the copies are not world-readable");
    assert_eq!(
        mode(&archive::cursor_path(d.path(), "acme-web")),
        0o600,
        "neither is the cursor"
    );
}

#[test]
fn the_next_of_an_export_is_a_cursor_or_nothing() {
    // An answer that is not an object, or that holds a `next` which is not a
    // cursor, stops the run rather than moving the cursor or leaving it. A
    // fresh fake each round: an answer registered in one would answer the
    // next round's command too.
    for bad in [
        "not json",
        r#"["next":"1-1-1"]"#,
        "[]",
        r#"{"next":"1-1"}"#,
        r#"{"next":"garbage"}"#,
        r#"{"next":""}"#,
        r#"{"next":"1-1","cycles":"x"}"#,
    ] {
        let d = dir();
        let f = Fake::new();
        steps_plain(&f, "/tmp/industry-archive.exp", bad);
        let e = match run_archive(&f, d.path()) {
            Ok(()) => panic!("{bad}: the answer was accepted"),
            Err(e) => e,
        };
        assert!(e.contains("tehas export"), "{bad}: {e}");
        assert!(!f.ran("file pull"), "{bad}: {:?}", f.calls());
        assert_eq!(cursor_file(d.path(), "acme-web"), None, "{bad}");
    }
}

#[test]
fn an_archive_that_is_not_there_is_refused_before_the_runner_is_asked() {
    let f = Fake::new();
    let scratch = testing::TestDir::new("industry-archive-missing");
    let missing = scratch.join("missing");
    let e = check_dir(&missing).unwrap_err();
    assert!(e.contains("no archive directory"), "{e}");
    assert!(f.calls().is_empty(), "{:?}", f.calls());
}

/// "Each cycle is copied once" rests on one run per project, and the lock
/// `main.rs` takes for the run is what says so. Held here, it is what a
/// second run meets, at the path of that project's history.
#[test]
fn one_run_of_a_project_holds_its_archive_lock() {
    let d = dir();
    std::fs::create_dir_all(archive::history_dir(d.path(), "acme-web")).unwrap();
    let held = settings::lock_as(&archive::history_dir(d.path(), "acme-web"), archive::LOCK)
        .expect("the lock is free to start with");

    match settings::lock_as(&archive::history_dir(d.path(), "acme-web"), archive::LOCK) {
        Err(settings::Locked::Held(path)) => {
            assert!(
                path.ends_with("history/acme-web/archive.lock"),
                "the holder is named: {path}"
            );
        }
        Ok(second) => {
            drop(second);
            panic!("a second run took the lock of the first")
        }
        Err(settings::Locked::Failed(e)) => panic!("the lock could not be tried: {e}"),
    }
    drop(held);
    assert!(
        settings::lock_as(&archive::history_dir(d.path(), "acme-web"), archive::LOCK).is_ok(),
        "the lock is free again once the run ends"
    );
}

#[test]
fn an_archive_that_is_a_file_is_refused() {
    let d = dir();
    let file = d.path().join("not-a-dir");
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
    steps(&f, "/tmp/industry-archive.abc", "41-2-3");

    run_archive(&f, d.path()).unwrap();

    let calls = f.calls();
    let at = |t: &str| {
        calls
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .position(|c| c.contains(t))
            .unwrap_or_else(|| panic!("no line with {t:?}: {calls:#?}"))
    };
    let export = at("tehas export --json --after '0-1-1' '/tmp/industry-archive.abc'");
    let pull = at("file pull --recursive acme-web/tmp/industry-archive.abc/cycles");
    let rm = at("runuser -u tehas -- rm -rf -- /tmp/industry-archive.abc");
    assert!(export < pull, "the copy follows the export: {calls:#?}");
    assert!(pull < rm, "the copy is removed after it: {calls:#?}");
    assert_eq!(
        cursor_file(d.path(), "acme-web").unwrap(),
        "41-2-3",
        "the cursor is the export's next"
    );
    assert!(
        std::fs::metadata(d.path().join("history/acme-web/cursor")).is_ok(),
        "the cursor is kept in the archive"
    );
}

#[test]
fn the_export_runs_as_the_factorys_user_outside_its_home() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f
        .lines("tehas export")
        .into_iter()
        .next()
        .expect("the export ran");
    assert!(
        export.contains(
            "/home/tehas/tehas/current/bin/tehas export --json --after '0-1-1' '/tmp/industry-archive.exp'"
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
    assert!(
        !export.contains("/home/tehas/industry-archive"),
        "the export is outside the factory's home: {export}"
    );
}

#[test]
fn the_copy_lands_in_the_archive_by_factory() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, d.path()).unwrap();

    // The whole step: `timeout` bounds `incus`, so the line names the
    // wrapper, its two flags and then the pull, which is what it costs to
    // read a bounded step back.
    let pull = f
        .lines("file pull")
        .into_iter()
        .next()
        .expect("the copy ran");
    assert!(
        pull.starts_with("run: timeout --kill-after=30s 4h incus file pull --recursive"),
        "the copy is bounded by timeout, as create bounds its execs: {pull}"
    );
    assert!(
        pull.contains("acme-web/tmp/industry-archive.exp/cycles"),
        "from the export's cycles: {pull}"
    );
    assert!(
        pull.ends_with(&format!("{}/history/acme-web/cycles", d.path().display())),
        "into the factory's history: {pull}"
    );
    assert!(f.ran("file pull --recursive"), "{:?}", f.calls());
}

/// The copy is a run that means to outlast the bound on a run: the step
/// carries a bound of its own, past what its `timeout` can take, and the
/// fake sees it. A run without one waits the bound on a run, which would
/// read a copy this size as a stall; only the copy carries one, so every
/// other run of the archive goes the plain way.
#[test]
fn the_copy_carries_a_bound_past_the_bound_on_a_run() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, d.path()).unwrap();
    let bounds = f.run_bounds.borrow();
    assert_eq!(
        bounds.len(),
        1,
        "the copy is the one run with a bound of its own: {bounds:?}"
    );
    assert_eq!(bounds[0], COPY_BOUND);
    // Past what `timeout` gives the copy (4h) and the kill after it, so
    // the runner ends `timeout` only after `timeout` has ended the copy.
    assert!(
        bounds[0] > Duration::from_secs(4 * 60 * 60),
        "{:?}",
        bounds[0]
    );
}

/// The point of the cursor: a copy that did not arrive must be copied again.
#[test]
fn a_failed_copy_leaves_the_cursor_as_it_was() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "99-1-1");
    f.refuse("file pull", "incus: no such file");

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the cycles"), "{e}");
    assert_eq!(
        cursor_file(d.path(), "acme-web").unwrap(),
        "10-1-1",
        "those cycles are copied again next time"
    );
    // The name is this run's own, so it is taken back whichever way the copy
    // went; what the failure keeps is the cursor.
    assert!(
        f.removed("/tmp/industry-archive.exp"),
        "the export's directory is taken back: {:?}",
        f.calls()
    );
}

#[test]
fn a_failed_export_leaves_the_cursor_and_removes_its_directory() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    mktemp_answers(&f, "/tmp/industry-archive.exp\n");
    f.refuse("tehas export", "tehas: no state database");

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("export the cycles"), "{e}");
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "10-1-1");
    assert!(
        !f.ran("file pull"),
        "nothing is copied from a failed export: {:?}",
        f.calls()
    );
    assert_eq!(
        f.lines("rm -rf -- /tmp/industry-archive.exp").len(),
        1,
        "the temporary directory goes: {:?}",
        f.calls()
    );
}

#[test]
fn an_export_with_nothing_new_keeps_the_cursor() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    steps_plain(&f, "/tmp/industry-archive.exp", r#"{"cycles":0}"#);

    run_archive(&f, d.path()).unwrap();

    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "10-1-1");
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
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '0-1-1'"), "{export}");
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1-1-1");
}

#[test]
fn a_second_run_asks_for_only_what_the_cursor_misses() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "20-3-2");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "35-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '20-3-2'"), "{export}");
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "35-1-1");
}

#[test]
fn a_machine_that_is_not_up_is_said_before_the_archive_is_written() {
    let d = dir();
    let f = Fake::new();
    f.no_machine();

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("no running machine"), "{e}");
    assert!(
        !std::fs::metadata(d.path().join("history")).is_ok(),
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

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("make a directory for the export"), "{e}");
    assert!(!f.ran("file pull"), "{:?}", f.calls());
    assert_eq!(
        cursor_file(d.path(), "acme-web"),
        None,
        "no cursor is written"
    );
}

/// What `mktemp` prints becomes the argument of an `rm -rf` run as the
/// factory's user, so an answer that is not this run's own name is refused
/// before anything is pulled or removed.
#[test]
fn an_answer_of_mktemp_that_is_not_its_own_name_stops_the_run() {
    for (answer, why) in [
        ("x\ny\n", "more than one name"),
        ("/home/tehas/tehas/state\n", "a path it did not make"),
        (
            "/tmp/industry-archive.abc/../../etc",
            "a path below its own name",
        ),
        ("\n", "no name at all"),
        ("/tmp/a\nb", "an interior newline"),
    ] {
        let d = dir();
        let f = Fake::new();
        mktemp_answers(&f, answer);
        f.as_user_answer(&["bash", "-c"], exported(1, "1-1-1"));

        let e = match run_archive(&f, d.path()) {
            Ok(()) => panic!("{why}: the answer was accepted"),
            Err(e) => e,
        };
        assert!(e.contains("make a directory for the export"), "{why}: {e}");
        assert!(!f.ran("file pull"), "{why}: {:?}", f.calls());
        assert!(
            !f.calls().iter().any(|c| c.contains("rm -rf")),
            "{why}: nothing is removed: {:?}",
            f.calls()
        );
        assert_eq!(cursor_file(d.path(), "acme-web"), None, "{why}");
    }
}

/// The name `mktemp` made is the one the copy pulls from and the one the run
/// removes.
#[test]
fn the_export_directory_mktemp_named_is_the_one_used_and_removed() {
    let d = dir();
    let f = Fake::new();
    mktemp_answers(&f, "/tmp/industry-archive.AbCdEfGh\n");
    f.as_user_answer(&["bash", "-c"], exported(1, "1-1-1"));
    no_analytics(&f);

    run_archive(&f, d.path()).unwrap();
    assert!(
        f.ran("file pull --recursive acme-web/tmp/industry-archive.AbCdEfGh/cycles"),
        "{:?}",
        f.calls()
    );
    assert!(
        f.removed("/tmp/industry-archive.AbCdEfGh"),
        "{:?}",
        f.calls()
    );
}

#[test]
fn an_answer_that_is_not_json_stops_the_run_before_the_copy() {
    let d = dir();
    let f = Fake::new();
    steps_plain(&f, "/tmp/industry-archive.exp", "tehas: written 3 cycles\n");

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("tehas export"), "{e}");
    assert!(
        !f.ran("file pull"),
        "nothing is copied on an answer that cannot be read: {:?}",
        f.calls()
    );
    assert_eq!(
        cursor_file(d.path(), "acme-web"),
        None,
        "no cursor is written"
    );
}

/// A leftover of the removal is worth saying and not failing: the copy is
/// already in the archive and the cursor has moved.
#[test]
fn a_temporary_directory_left_on_the_machine_is_said_and_not_fatal() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "8-1-1");
    f.refuse(
        "runuser -u tehas -- rm -rf -- /tmp/industry-archive.exp",
        "rm: Permission denied",
    );

    run_archive(&f, d.path()).unwrap();
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "8-1-1");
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
    steps(&f, "/tmp/industry-archive.exp", "8-1-1");
    run_archive(&f, d.path()).unwrap();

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
        f.lines("run: timeout")
            .iter()
            .any(|c| c.contains("incus file pull --recursive")),
        "the copy is run, not asked: {:?}",
        f.calls()
    );
}

// --- The analytics copy -----------------------------------------------------

/// A run whose factory has analytics, its export answering as tehas does.
fn analytics_steps(f: &Fake, tmp: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], exported(2, "5-1-1"));
    f.containing("tehas api --json", api(&["status", "analytics"]));
    for form in ["tehas analytics copy", "tehas analytics export"] {
        f.containing(
            form,
            out(
                0,
                r#"{"api":1,"schema":3,"from":1792022400,"to":1792800000,"runs":42}"#,
                "",
            ),
        );
    }
}

/// A waiting copy of `project` fetched at `at`, put there by hand.
fn waiting(dir: &Path, project: &str, at: u64) -> PathBuf {
    let pending = analytics::pending_dir(dir);
    std::fs::create_dir_all(&pending).unwrap();
    let path = pending.join(analytics::pending_name(project, at));
    std::fs::write(&path, b"SQLite format 3\0").unwrap();
    path
}

/// curl's answer for a post: the body, then the status `-w` adds.
fn warehouse(code: u16, body: &str) -> Output {
    out(0, &format!("{body}\n{code}"), "")
}

fn post() -> analytics::Post<'static> {
    analytics::Post {
        url: "http://192.0.2.1:7480",
        key: KEY,
    }
}

#[test]
fn the_analytics_are_fetched_into_pending_after_the_export() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    run_archive(&f, d.path()).unwrap();

    let calls = f.calls();
    let at = |t: &str| {
        calls
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .position(|c| c.contains(t))
            .unwrap_or_else(|| panic!("no line with {t:?}: {calls:#?}"))
    };
    let export = at("tehas export --json");
    let api = at("tehas api --json");
    let fetch = at(
        "/home/tehas/tehas/current/bin/tehas analytics copy --to '/tmp/industry-archive.exp/analytics.db' --json",
    );
    let pull = at("incus file pull acme-web/tmp/industry-archive.exp/analytics.db");
    let rm = at("runuser -u tehas -- rm -rf -- /tmp/industry-archive.exp");
    assert!(
        export < api && api < fetch && fetch < pull && pull < rm,
        "{calls:#?}"
    );
    let line = &calls[pull];
    assert!(
        line.starts_with("run: timeout --kill-after=30s 4h incus file pull acme-web/"),
        "bounded, one file: {line}"
    );
    assert!(!line.contains("--recursive"), "{line}");
    assert!(
        !f.ran("analytics export"),
        "the old form only on usage: {calls:#?}"
    );

    let name = "acme-web-1792800000.db";
    assert_eq!(analytics::pending_name("acme-web", NOW), name);
    let copy = analytics::pending_dir(d.path()).join(name);
    assert!(copy.is_file(), "the copy waits in the archive");
    assert!(
        !analytics::pending_dir(d.path())
            .join(format!("{name}.part"))
            .exists(),
        "no partial copy is left"
    );
    let state = analytics::read_state(d.path(), "acme-web").unwrap();
    assert_eq!(state.fetched, Some(NOW));
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
    // No warehouse: nothing is posted and that is said.
    assert!(!f.ran("curl"), "{calls:#?}");
    assert!(
        f.said()
            .iter()
            .any(|l| l.contains("1 copy waits in") && l.contains("no [warehouse] takes them")),
        "{:?}",
        f.said()
    );
}

#[test]
fn a_factory_without_the_analytics_feature_is_skipped() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "5-1-1");
    run_archive(&f, d.path()).unwrap();
    assert!(!f.ran("analytics copy"), "{:?}", f.calls());
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
    assert!(analytics::pending(d.path(), "acme-web").unwrap().is_empty());
    assert_eq!(
        analytics::read_state(d.path(), "acme-web").unwrap().fetched,
        None
    );
}

/// tehas 1.x's words for `TEHAS_ANALYTICS=off`, from its
/// `console/src/commands.rs`, with exit 78.
const SAYS_OFF: &str =
    "tehas analytics: analytics is off on this host (TEHAS_ANALYTICS=off); nothing is recorded";

#[test]
fn analytics_switched_off_is_not_a_failure() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("tehas analytics copy", out(78, "", SAYS_OFF));
    run_archive(&f, d.path()).unwrap();
    assert!(
        !f.ran("analytics.db /"),
        "nothing is pulled: {:?}",
        f.calls()
    );
    assert!(analytics::pending(d.path(), "acme-web").unwrap().is_empty());
    assert!(f.said().iter().any(|l| l.contains("off on the factory")));
}

/// 78 is also settings that are missing or malformed: only the words of
/// analytics off skip the copy, and any other 78 fails the run and names
/// both causes.
#[test]
fn another_settings_exit_from_the_copy_fails_the_run() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing(
        "tehas analytics copy",
        out(78, "", "tehas: TEHAS_REPO: not owner/name"),
    );
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.contains("copy the analytics: exit 78: tehas: TEHAS_REPO: not owner/name"),
        "{e}"
    );
    assert!(e.contains("analytics are off"), "{e}");
    assert!(e.contains("tehas analytics report"), "{e}");
    assert!(
        !f.ran("analytics.db /"),
        "nothing is pulled: {:?}",
        f.calls()
    );
    assert!(analytics::pending(d.path(), "acme-web").unwrap().is_empty());
    assert!(!f.said().iter().any(|l| l.contains("off on the factory")));
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
}

/// No 1.x tehas exits 69 for analytics: it is a failure like any other.
#[test]
fn the_old_exit_for_analytics_off_fails_the_run() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("tehas analytics copy", out(69, "", SAYS_OFF));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics: exit 69"), "{e}");
    assert!(analytics::pending(d.path(), "acme-web").unwrap().is_empty());
}

/// `upgrade` stops on a fetch that fails, so the run fails; the cycles are
/// copied and the cursor moves all the same.
#[test]
fn a_failed_analytics_export_fails_the_run_after_the_cursor_moves() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("tehas analytics copy", out(1, "", "disk full"));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics: exit 1: disk full"), "{e}");
    assert!(
        !f.ran("analytics export"),
        "no old form is asked: {:?}",
        f.calls()
    );
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
    assert!(f.removed("/tmp/industry-archive.exp"), "{:?}", f.calls());
}

/// tehas 1.x answers the old `analytics export` with usage, and industry
/// asks only `analytics copy`: usage from it is a failure, not a way back.
#[test]
fn usage_from_the_copy_fails_the_run_and_asks_no_export() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing(
        "tehas analytics copy",
        out(64, "", "usage: tehas analytics ..."),
    );
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics: exit 64"), "{e}");
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
}

#[test]
fn a_tehas_api_that_does_not_answer_fails_the_run() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("tehas api --json", out(0, "not json", ""));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("tehas api printed no answer"), "{e}");
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
}

#[test]
fn a_failed_analytics_pull_leaves_no_copy() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.refuse("analytics.db /", "incus: no such file");
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics"), "{e}");
    let left: Vec<_> = std::fs::read_dir(analytics::pending_dir(d.path()))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        analytics::read_state(d.path(), "acme-web").unwrap().fetched,
        None
    );
}

/// A copy of 256 MB over a slow link takes minutes. The post is not a
/// question, whose bound is seconds: the runner waits past curl's own
/// `--max-time`, so curl ends a post that is too slow and says why.
#[test]
fn a_post_waits_as_long_as_curl_does_not_the_bound_on_a_question() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("curl", warehouse(200, "{}"));
    run_archive_at(&f, d.path(), NOW, Some(&post())).unwrap();

    let posts = f.lines("curl");
    assert_eq!(posts.len(), 1, "{posts:#?}");
    let max_time = analytics::POST_MAX_TIME.as_secs();
    assert!(
        posts[0].contains(&format!("--max-time {max_time} ")),
        "{posts:#?}"
    );
    let bounds = f.bounds.borrow();
    assert_eq!(bounds.len(), 1, "every post goes through input_within");
    assert!(
        bounds[0] > analytics::POST_MAX_TIME,
        "the runner kills the post before curl's --max-time: {:?}",
        bounds[0]
    );
}

/// AC1: the post goes to the warehouse with the archive key, and the key
/// reaches curl only on its standard input: never a command line, never a
/// line the run says.
#[test]
fn waiting_copies_are_posted_oldest_first_and_deleted_on_200() {
    let d = dir();
    let older = waiting(d.path(), "acme-web", 1_792_000_000);
    let old = waiting(d.path(), "acme-web", 1_792_400_000);
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("curl", warehouse(200, r#"{"runs":42}"#));
    run_archive_at(&f, d.path(), NOW, Some(&post())).unwrap();

    let posts = f.lines("curl");
    assert_eq!(posts.len(), 3, "{posts:#?}");
    assert!(posts[0].contains("acme-web-1792000000.db"), "{posts:#?}");
    assert!(posts[1].contains("acme-web-1792400000.db"), "{posts:#?}");
    assert!(posts[2].contains("acme-web-1792800000.db"), "{posts:#?}");
    for p in &posts {
        assert!(
            p.ends_with("http://192.0.2.1:7480/v1/analytics/acme-web"),
            "{p}"
        );
        assert!(
            p.contains("-X POST -H @- "),
            "the key header from stdin: {p}"
        );
        assert!(p.contains("Content-Type: application/octet-stream"), "{p}");
    }
    assert!(!older.exists() && !old.exists());
    assert!(analytics::pending(d.path(), "acme-web").unwrap().is_empty());

    let stdin = f.stdin.borrow();
    assert!(
        stdin
            .iter()
            .all(|s| s == format!("Authorization: Bearer {KEY}\n").as_bytes())
    );
    assert!(
        f.calls().iter().all(|c| !c.contains(KEY)),
        "{:?}",
        f.calls()
    );
    assert!(f.said().iter().all(|l| !l.contains(KEY)), "{:?}", f.said());
}

#[test]
fn a_refused_copy_stays_with_the_warehouses_reason_and_the_rest_go() {
    let d = dir();
    let bad = waiting(d.path(), "acme-web", 1_792_000_000);
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("curl", warehouse(200, "{}"));
    f.containing(
        "acme-web-1792000000.db",
        warehouse(422, "unknown schema version 9\nmore"),
    );
    run_archive_at(&f, d.path(), NOW, Some(&post())).unwrap();

    assert!(bad.exists(), "the refused copy stays");
    let left = analytics::pending(d.path(), "acme-web").unwrap();
    assert_eq!(left.len(), 1, "the new copy went: {left:?}");
    let state = analytics::read_state(d.path(), "acme-web").unwrap();
    assert_eq!(
        state.refused,
        Some(analytics::Refusal {
            file: "acme-web-1792000000.db".to_owned(),
            reason: "422: unknown schema version 9".to_owned(),
        })
    );
    let note = analytics::read_note(d.path(), "acme-web", true, NOW).unwrap();
    assert!(
        note.contains(
            "the warehouse refused acme-web-1792000000.db: 422: unknown schema version 9"
        ),
        "{note}"
    );
}

/// A warehouse that is down makes the copy late and never fails the run.
#[test]
fn a_warehouse_that_is_down_leaves_the_copies_waiting() {
    let d = dir();
    waiting(d.path(), "acme-web", 1_792_000_000);
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    f.containing("curl", out(7, "", "curl: (7) Failed to connect"));
    run_archive_at(&f, d.path(), NOW, Some(&post())).unwrap();

    assert_eq!(
        f.lines("curl").len(),
        1,
        "it stops at the first: {:?}",
        f.calls()
    );
    assert_eq!(analytics::pending(d.path(), "acme-web").unwrap().len(), 2);
    assert!(
        f.said()
            .iter()
            .any(|l| l.contains("did not take") && l.contains("2 copies wait")),
        "{:?}",
        f.said()
    );
    assert_eq!(
        analytics::read_state(d.path(), "acme-web").unwrap().refused,
        None
    );
}

/// Only this factory's copies, by their exact name, are posted or deleted.
#[test]
fn other_files_in_pending_are_left_alone() {
    let d = dir();
    let other = waiting(d.path(), "acme-site", 1_792_000_000);
    let pending = analytics::pending_dir(d.path());
    let junk = [
        "acme-web-123.db",
        "acme-web-1792000000.db.part",
        "acme-web-web-1792000000.db",
        "notes.txt",
    ];
    for j in junk {
        std::fs::write(pending.join(j), b"x").unwrap();
    }
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "5-1-1");
    f.containing("curl", warehouse(200, "{}"));
    run_archive_at(&f, d.path(), NOW, Some(&post())).unwrap();
    assert!(!f.ran("curl"), "{:?}", f.calls());
    assert!(other.exists());
    for j in junk {
        assert!(pending.join(j).exists(), "{j}");
    }
}

#[test]
fn a_warehouse_answer_is_read_from_its_status_line() {
    use analytics::{Answer, answer_of};
    assert_eq!(answer_of(b"{}\n200", KEY), Answer::Taken);
    assert_eq!(answer_of(b"\n200", KEY), Answer::Taken);
    assert_eq!(
        answer_of(b"bad\n422", KEY),
        Answer::Refused("422: bad".to_owned())
    );
    assert_eq!(
        answer_of(b"not a key here\n\n401", KEY),
        Answer::Refused("401: not a key here".to_owned())
    );
    assert_eq!(
        answer_of(b"busy; try again\n503", KEY),
        Answer::Down("503: busy; try again".to_owned())
    );
    assert!(matches!(answer_of(b"", KEY), Answer::Down(_)));
    // A reason that echoes the key never carries it on.
    let echoed = format!("no {KEY}\n403");
    let Answer::Refused(r) = answer_of(echoed.as_bytes(), KEY) else {
        panic!()
    };
    assert!(!r.contains(KEY), "{r}");
    // Bounded, as a command's answer is.
    let long = format!("{}\n422", "x".repeat(1000));
    let Answer::Refused(r) = answer_of(long.as_bytes(), KEY) else {
        panic!()
    };
    assert!(r.len() <= analytics::REASON_MAX + 5, "{}", r.len());
}

#[test]
fn a_pending_name_is_the_project_and_ten_digits() {
    assert_eq!(
        analytics::pending_name("acme-web", 5),
        "acme-web-0000000005.db"
    );
    assert_eq!(
        analytics::pending_at("acme-web", "acme-web-0000000005.db"),
        Some(5)
    );
    assert_eq!(
        analytics::pending_at("acme", "acme-web-0000000005.db"),
        None
    );
    assert_eq!(analytics::pending_at("acme-web", "acme-web-5.db"), None);
    assert_eq!(
        analytics::pending_at("acme-web", "acme-web-000000000x.db"),
        None
    );
}

// --- What status says of it ------------------------------------------------

const DAY: u64 = 24 * 60 * 60;

#[test]
fn status_says_nothing_while_the_copies_are_fresh() {
    use analytics::note;
    assert_eq!(note(None, None, &[], true, NOW), None, "never copied");
    assert_eq!(note(Some(NOW - DAY), None, &[], true, NOW), None);
    let fresh = [(NOW - DAY, "acme-web-x.db".to_owned())];
    assert_eq!(note(Some(NOW - DAY), None, &fresh, true, NOW), None);
}

#[test]
fn status_shows_a_copy_older_than_seven_days() {
    let n = analytics::note(Some(NOW - 8 * DAY), None, &[], true, NOW).unwrap();
    assert_eq!(n, "analytics: last copied 8 days ago");
    assert_eq!(
        analytics::note(Some(NOW - 7 * DAY), None, &[], true, NOW),
        None
    );
}

#[test]
fn status_shows_copies_that_wait_longer_than_seven_days() {
    let w = [(NOW - 9 * DAY, "a".to_owned()), (NOW - DAY, "b".to_owned())];
    let n = analytics::note(Some(NOW - DAY), None, &w, true, NOW).unwrap();
    assert_eq!(
        n,
        "analytics: 2 copies have waited 9 days for the warehouse"
    );
}

#[test]
fn status_shows_that_nothing_takes_the_copies_without_a_warehouse() {
    let w = [(NOW - DAY, "a".to_owned())];
    let n = analytics::note(Some(NOW - DAY), None, &w, false, NOW).unwrap();
    assert_eq!(
        n,
        "analytics: 1 copy waits in the archive; no [warehouse] takes them"
    );
}

#[test]
fn status_shows_a_refusal_only_while_its_file_waits() {
    let r = analytics::Refusal {
        file: "a".to_owned(),
        reason: "422: unknown schema version 9".to_owned(),
    };
    let w = [(NOW - DAY, "a".to_owned())];
    assert_eq!(
        analytics::note(Some(NOW), Some(&r), &w, true, NOW).unwrap(),
        "analytics: the warehouse refused a: 422: unknown schema version 9"
    );
    assert_eq!(analytics::note(Some(NOW), Some(&r), &[], true, NOW), None);
}

// --- The key ----------------------------------------------------------------

fn secrets(d: &Path, text: &str, mode: u32) -> PathBuf {
    let s = d.join("secrets");
    std::fs::create_dir_all(&s).unwrap();
    let f = s.join("industry.env");
    std::fs::write(&f, text).unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(mode)).unwrap();
    s
}

#[test]
fn the_key_comes_from_industrys_secrets() {
    let d = dir();
    let s = secrets(
        d.path(),
        &format!("OTHER=1\n{}={KEY}\n", analytics::KEY_ENV),
        0o600,
    );
    assert_eq!(analytics::key(Some(&s)).unwrap(), KEY);
}

#[test]
fn a_missing_or_open_key_is_refused_without_its_value() {
    let d = dir();
    assert!(analytics::key(None).unwrap_err().contains("--secrets"));
    let s = secrets(d.path(), "OTHER=1\n", 0o600);
    let e = analytics::key(Some(&s)).unwrap_err();
    assert!(e.contains("has no INDUSTRY_WAREHOUSE_ARCHIVE_KEY"), "{e}");
    let s = secrets(d.path(), &format!("{}={KEY}\n", analytics::KEY_ENV), 0o644);
    let e = analytics::key(Some(&s)).unwrap_err();
    assert!(e.contains("readable by others"), "{e}");
    assert!(!e.contains(KEY), "{e}");
}
