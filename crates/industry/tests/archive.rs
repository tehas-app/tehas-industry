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
use std::sync::atomic::{AtomicU32, Ordering};

use industry::archive::{self, FIRST_CURSOR, archive, check_dir};
use industry::backend::Output;
use industry::create::{Machine, Runner, quote};

/// The one shell escaper of the workspace, tested where it can be reached:
/// adopt's steps and archive's export line are both built with it, and a
/// quote that missed a case would only show on the machine.
#[test]
fn a_word_is_quoted_as_one_word() {
    assert_eq!(quote("a"), "'a'");
    assert_eq!(quote(""), "''");
    assert_eq!(quote(r"a'b"), r"'a'\''b'");
    // Nothing a shell would read as more than one word: no substitution, no
    // split, no redirection survives the quoting.
    for word in [
        "$(x)",
        "a b",
        "a\nb",
        "; rm -rf /",
        "`id`",
        "|cat",
        "*",
        "'']",
    ] {
        let q = quote(word);
        assert!(q.starts_with('\'') && q.ends_with('\''), "{word}: {q}");
        assert!(q.len() > word.len(), "{word}: {q}");
        // Every quote inside is closed, escaped and reopened, so the word is
        // never left outside a quoting.
        assert!(
            !q[1..q.len() - 1]
                .split(r"'\''")
                .any(|part| part.contains('\'')),
            "{word}: {q}"
        );
    }
}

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

/// A run into `dir`, with what it said. Named for what it does: `Fake::run`
/// is the `Runner` method that records a step, so a helper called `run` here
/// would be the same word for two things.
fn run_archive(f: &Fake, dir: &Path) -> Result<(), String> {
    let mut said = f.said.borrow_mut();
    archive(f, &machine(), dir, &mut |line| {
        said.push(line.to_owned());
    })
}

/// The steps a run answers, so it reaches the copy and the cursor: the
/// directory `mktemp -d` names, and an export that moved on to `next`.
fn steps(f: &Fake, tmp: &str, next: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], exported(2, next));
}

/// The same, with the export printing `stdout` as it did: not always JSON.
fn steps_plain(f: &Fake, tmp: &str, stdout: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], out(0, stdout, ""));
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
        archive::cursor_path(&d.0, "acme-web"),
        d.0.join("history/acme-web/cursor")
    );
    assert_eq!(
        archive::cycles_dir(&d.0, "acme-web"),
        d.0.join("history/acme-web/cycles")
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
        archive::history_dir(&d.0, "../evil"),
        d.0.join("history").join("-")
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
    put_cursor(&d.0, "acme-web", "1731-4-9");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1731-5-1");
    run_archive(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(
        export.contains("--after '1731-4-9'"),
        "the run asked from the cursor's line: {export}"
    );
    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "1731-5-1");
    // One line, so a reader of the archive takes the whole file as the cursor.
    let text = std::fs::read_to_string(archive::cursor_path(&d.0, "acme-web")).unwrap();
    assert_eq!(text, "1731-5-1\n");
}

#[test]
fn no_cursor_file_starts_at_the_export_start() {
    let d = dir();
    assert_eq!(cursor_file(&d.0, "acme-web"), None);
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(
        export.contains(&format!("--after '{FIRST_CURSOR}'")),
        "the first run starts where tehas does: {export}"
    );
}

#[test]
fn a_cursor_file_with_nothing_on_its_line_is_refused() {
    let d = dir();
    put_cursor(&d.0, "acme-web", "");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");

    let e = run_archive(&f, &d.0).unwrap_err();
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
        put_cursor(&d.0, "acme-web", bad);
        let f = Fake::new();
        steps(&f, "/tmp/industry-archive.exp", "1-1-1");

        let e = run_archive(&f, &d.0).unwrap_err();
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
    put_cursor(&d.0, "acme-web", &"1".repeat(200));
    let f = Fake::new();

    let e = run_archive(&f, &d.0).unwrap_err();
    assert!(e.contains("longer than"), "{e}");
    assert!(!f.ran("mktemp"), "{:?}", f.calls());
}

#[test]
fn writing_a_cursor_leaves_no_temporary_file_and_holds_only_its_cursor() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.one", "1-1-1");
    run_archive(&f, &d.0).unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.two", "2-1-1");
    run_archive(&f, &d.0).unwrap();
    copied(&d.0);

    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "2-1-1");
    let mut left: Vec<String> = std::fs::read_dir(d.0.join("history/acme-web"))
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
    run_archive(&f, &d.0).unwrap();
    // This is the test's own process, so the name is known: no bare
    // `cursor.tmp` is left, and no other name either.
    let staged =
        d.0.join("history/acme-web")
            .join(format!("cursor.tmp.{}", process::id()));
    assert!(staged.starts_with(d.0.join("history/acme-web")));
    assert!(!staged.exists(), "the rename took it: {:?}", staged);
    assert!(!d.0.join("history/acme-web/cursor.tmp").exists());
}

#[test]
fn the_archive_directories_are_not_readable_by_others() {
    let d = dir();
    // A directory opened as an example and then narrowed. Nothing is exec'd
    // from it, so there is no `ETXTBSY` here: the mode itself is what the
    // test reads back, and `write_exe` could not answer that question.
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o755)).unwrap();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, &d.0).unwrap();

    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let history = d.0.join("history/acme-web");
    assert_eq!(mode(&history), 0o750, "the copies are not world-readable");
    assert_eq!(
        mode(&archive::cursor_path(&d.0, "acme-web")),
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
        let e = match run_archive(&f, &d.0) {
            Ok(()) => panic!("{bad}: the answer was accepted"),
            Err(e) => e,
        };
        assert!(e.contains("tehas export"), "{bad}: {e}");
        assert!(!f.ran("file pull"), "{bad}: {:?}", f.calls());
        assert_eq!(cursor_file(&d.0, "acme-web"), None, "{bad}");
    }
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

/// "Each cycle is copied once" rests on one run per project, and the lock
/// `main.rs` takes for the run is what says so. Held here, it is what a
/// second run meets, at the path of that project's history.
#[test]
fn one_run_of_a_project_holds_its_archive_lock() {
    let d = dir();
    std::fs::create_dir_all(archive::history_dir(&d.0, "acme-web")).unwrap();
    let held = industry::lock_as(&archive::history_dir(&d.0, "acme-web"), archive::LOCK)
        .expect("the lock is free to start with");

    match industry::lock_as(&archive::history_dir(&d.0, "acme-web"), archive::LOCK) {
        Err(industry::Locked::Held(path)) => {
            assert!(
                path.ends_with("history/acme-web/archive.lock"),
                "the holder is named: {path}"
            );
        }
        Ok(second) => {
            drop(second);
            panic!("a second run took the lock of the first")
        }
        Err(industry::Locked::Failed(e)) => panic!("the lock could not be tried: {e}"),
    }
    drop(held);
    assert!(
        industry::lock_as(&archive::history_dir(&d.0, "acme-web"), archive::LOCK).is_ok(),
        "the lock is free again once the run ends"
    );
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
    steps(&f, "/tmp/industry-archive.abc", "41-2-3");

    run_archive(&f, &d.0).unwrap();

    let calls = f.calls();
    let at = |t: &str| {
        calls
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .position(|c| c.contains(t))
            .unwrap_or_else(|| panic!("no line with {t:?}: {calls:#?}"))
    };
    let export = at("tehas export --json --after '0-1-1' '/tmp/industry-archive.abc'");
    let pull = at("file pull --recursive acme-web:/tmp/industry-archive.abc/cycles");
    let rm = at("runuser -u tehas -- rm -rf -- /tmp/industry-archive.abc");
    assert!(export < pull, "the copy follows the export: {calls:#?}");
    assert!(pull < rm, "the copy is removed after it: {calls:#?}");
    assert_eq!(
        cursor_file(&d.0, "acme-web").unwrap(),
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
    steps(&f, "/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, &d.0).unwrap();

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
    run_archive(&f, &d.0).unwrap();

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
        pull.contains("acme-web:/tmp/industry-archive.exp/cycles"),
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
    put_cursor(&d.0, "acme-web", "10-1-1");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "99-1-1");
    f.refuse("file pull", "incus: no such file");

    let e = run_archive(&f, &d.0).unwrap_err();
    assert!(e.contains("copy the cycles"), "{e}");
    assert_eq!(
        cursor_file(&d.0, "acme-web").unwrap(),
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
    put_cursor(&d.0, "acme-web", "10-1-1");
    let f = Fake::new();
    mktemp_answers(&f, "/tmp/industry-archive.exp\n");
    f.refuse("tehas export", "tehas: no state database");

    let e = run_archive(&f, &d.0).unwrap_err();
    assert!(e.contains("export the cycles"), "{e}");
    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "10-1-1");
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
    put_cursor(&d.0, "acme-web", "10-1-1");
    let f = Fake::new();
    steps_plain(&f, "/tmp/industry-archive.exp", r#"{"cycles":0}"#);

    run_archive(&f, &d.0).unwrap();

    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "10-1-1");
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
    run_archive(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '0-1-1'"), "{export}");
    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "1-1-1");
}

#[test]
fn a_second_run_asks_for_only_what_the_cursor_misses() {
    let d = dir();
    put_cursor(&d.0, "acme-web", "20-3-2");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "35-1-1");
    run_archive(&f, &d.0).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '20-3-2'"), "{export}");
    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "35-1-1");
}

#[test]
fn a_machine_that_is_not_up_is_said_before_the_archive_is_written() {
    let d = dir();
    let f = Fake::new();
    f.no_machine();

    let e = run_archive(&f, &d.0).unwrap_err();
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

    let e = run_archive(&f, &d.0).unwrap_err();
    assert!(e.contains("make a directory for the export"), "{e}");
    assert!(!f.ran("file pull"), "{:?}", f.calls());
    assert_eq!(cursor_file(&d.0, "acme-web"), None, "no cursor is written");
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

        let e = match run_archive(&f, &d.0) {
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
        assert_eq!(cursor_file(&d.0, "acme-web"), None, "{why}");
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

    run_archive(&f, &d.0).unwrap();
    assert!(
        f.ran("file pull --recursive acme-web:/tmp/industry-archive.AbCdEfGh/cycles"),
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

    let e = run_archive(&f, &d.0).unwrap_err();
    assert!(e.contains("tehas export"), "{e}");
    assert!(
        !f.ran("file pull"),
        "nothing is copied on an answer that cannot be read: {:?}",
        f.calls()
    );
    assert_eq!(cursor_file(&d.0, "acme-web"), None, "no cursor is written");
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

    run_archive(&f, &d.0).unwrap();
    assert_eq!(cursor_file(&d.0, "acme-web").unwrap(), "8-1-1");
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
    run_archive(&f, &d.0).unwrap();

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
