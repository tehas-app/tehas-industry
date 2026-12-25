//! `industry factory archive <project>` against a fake runner: the cursor
//! moves only once the copy has come down, a failure leaves it where it was,
//! and an archive directory that is not there stops the command before a
//! machine is touched.

use std::cell::RefCell;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::words;
use provision::Output;
use provision::create::{Machine, Runner};
use provision::{
    Bound, Call, Ended, FakeMachines, Fault as MachineFault, GuestPath, HostPath, Ids, Keep,
    MachineName, Machines, Op, Presence, Ran, Refusal, Run, Said, Target, Times, UserName, Version,
    Who,
};
use provision::{FIRST_CURSOR, archive, check_dir};
use testing::TestDir;

/// What tehas's export prints when it copied nothing: its vendored sample.
const EXPORT_EMPTY: &str = include_str!("../../../../vendor/tehas/api/export.empty.json");

/// The export's answer with `next` as the cursor it names: tehas's own
/// sample with that cursor in it.
fn export_answer(next: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(EXPORT_EMPTY).unwrap();
    v["next"] = serde_json::json!(next);
    v.to_string()
}

/// The answers a run of the export step gives: `next` is the cursor it
/// names.
fn exported(next: &str) -> Output {
    out(0, &export_answer(next), "")
}

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    }
}

/// The answers, by text anywhere in a command, the last registered first,
/// the way `tests/common`'s `Host` does it, so a test can answer one command
/// specially after registering it generally: the host's commands and the
/// runs on the machine alike, a run read as its command's words. Anything
/// else exits 0.
#[derive(Default)]
struct Answers {
    containing: Vec<(String, Output)>,
}

impl Answers {
    fn reply(&self, command: &str) -> Output {
        self.containing
            .iter()
            .rev()
            .find(|(t, _)| command.contains(t.as_str()))
            .map_or_else(|| out(0, "", ""), |(_, o)| o.clone())
    }
}

/// The host, answered by [`Answers`], and the machine port's fake, whose
/// machine acme-web runs with its user and answers its runs from the same
/// table. What the export and the analytics copy write is left in the
/// machine's files for the copy down to take.
struct Fake {
    answers: Arc<Mutex<Answers>>,
    port: FakeMachines,
    /// The host's commands, each with how many calls the port had been
    /// asked before it.
    host: RefCell<Vec<(String, usize)>>,
    said: RefCell<Vec<String>>,
    /// What each `input` call was given on its standard input.
    stdin: RefCell<Vec<Vec<u8>>>,
    /// The bound each `input_within` call was given: the fake has no clock,
    /// so a test reads what the real runner would wait.
    bounds: RefCell<Vec<Duration>>,
}

/// What the host says of its Incus client.
fn incus(major: u32, minor: u32) -> Option<Version> {
    Some(Version { major, minor })
}

fn acme() -> Target {
    Target::Factory(MachineName::new("acme-web").unwrap())
}

/// Where a run of the export or of the analytics copy writes, from its
/// words: the last quoted word of the export, the quoted word after `--to`.
fn written(words: &str) -> Option<String> {
    let quoted = |w: &str| w.strip_prefix('\'')?.strip_suffix('\'').map(str::to_owned);
    if words.contains("tehas export") {
        return Some(format!("{}/cycles", quoted(words.split(' ').next_back()?)?));
    }
    let (_, rest) = words.split_once("analytics copy --to ")?;
    quoted(rest.split(' ').next()?)
}

impl Fake {
    /// A machine whose factory user has uid and gid 1000, so the steps that
    /// run as that user can be built, on a host whose Incus copies a history.
    fn new() -> Self {
        let answers = Arc::new(Mutex::new(Answers::default()));
        let port = FakeMachines::new();
        port.host(incus(7, 7), true, true);
        port.machine(&acme(), Presence::Running).user(
            &acme(),
            &UserName::new("tehas").unwrap(),
            Ids {
                uid: 1000,
                gid: 1000,
            },
        );
        let table = Arc::clone(&answers);
        port.guest(move |_, run, _, files| {
            let words = words(run);
            let o = table.lock().unwrap().reply(&words);
            if o.ok()
                && let Some(at) = written(&words)
            {
                files.insert(GuestPath::new(&at).unwrap(), b"SQLite format 3\0".to_vec());
            }
            Some(Ran {
                ended: o.status.map_or(Ended::Signal, Ended::Exit),
                stdout: o.stdout,
                said: o.stderr,
            })
        });
        Fake {
            answers,
            port,
            host: RefCell::default(),
            said: RefCell::default(),
            stdin: RefCell::default(),
            bounds: RefCell::default(),
        }
    }

    /// The machine is not there at all: `ids` stops the run before its
    /// archive directory is made ready.
    fn no_machine(&self) -> &Self {
        self.port.machine(&acme(), Presence::Missing);
        self
    }

    /// Answer any command whose line contains `text`.
    fn containing(&self, text: &str, o: Output) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .containing
            .push((text.to_owned(), o));
        self
    }

    /// Refuse a command whose line contains `text`.
    fn refuse(&self, text: &str, stderr: &str) -> &Self {
        self.containing(text, out(1, "", stderr))
    }

    /// Answer a command the factory's user runs.
    fn as_user_answer(&self, cmd: &[&str], o: Output) -> &Self {
        self.containing(&cmd.join(" "), o)
    }

    /// Copies down fail as the port says a failed one, `times` over.
    fn refuse_pull(&self, times: Times) -> &Self {
        self.port.fail(
            Op::Pull,
            times,
            MachineFault::Refused(Refusal::Invalid, Said::new("exit 1: no such file")),
        );
        self
    }

    /// The `ask:`, `run:` or `pull:` a recorded line starts with.
    fn how(line: &str) -> Option<&str> {
        match line.split_once(": ") {
            Some((how, _)) if ["ask", "run", "pull"].contains(&how) => Some(how),
            _ => None,
        }
    }

    /// Whether the removal of the export's directory was asked.
    fn removed(&self, tmp: &str) -> bool {
        self.ran(&format!("rm -rf -- {tmp}"))
    }

    /// A call of the port as [`Fake::calls`] shows it: a run, asked for its
    /// answer, as its words, and a copy down as what it copies to where.
    fn told(c: &Call) -> Option<String> {
        match c {
            Call::Exec(_, run, _) => Some(format!("ask: {}", words(run))),
            Call::Pull(t, from, to, tree, _) => Some(format!(
                "pull: {}{}{} to {}",
                if *tree { "--recursive " } else { "" },
                t.name(),
                from.as_str(),
                to.as_str()
            )),
            _ => None,
        }
    }

    /// Every command of the host and every run and copy of the port, in
    /// the order asked.
    fn calls(&self) -> Vec<String> {
        let port: Vec<Option<String>> = self.port.calls().iter().map(Fake::told).collect();
        let mut all = Vec::new();
        let mut at = 0;
        for (line, n) in self.host.borrow().iter() {
            all.extend(port[at..*n].iter().flatten().cloned());
            at = *n;
            all.push(line.clone());
        }
        all.extend(port[at..].iter().flatten().cloned());
        all
    }

    fn ran(&self, start: &str) -> bool {
        self.calls()
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .any(|c| c.contains(start))
    }

    /// The lines with `text` in them, in the order they ran.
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

    /// The runs on the machine, as the port was asked them.
    fn runs(&self) -> Vec<Run> {
        self.port
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Exec(_, run, _) => Some(run),
                _ => None,
            })
            .collect()
    }

    /// Every call of the host is recorded with how it was asked, so a test
    /// can tell a quiet call from one whose output goes to the terminal.
    fn record(&self, how: &str, program: &str, args: &[String]) -> io::Result<Output> {
        let command = format!("{program} {}", args.join(" "));
        let o = self.answers.lock().unwrap().reply(&command);
        self.host
            .borrow_mut()
            .push((format!("{how}: {command}"), self.port.calls().len()));
        Ok(o)
    }
}

impl Runner for Fake {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.port
    }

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

    fn machines(&self) -> impl Machines + '_ {
        &self.port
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

/// A run at `now`, posting to `post` when it is given.
fn run_archive_at(
    f: &Fake,
    dir: &Path,
    now: u64,
    post: Option<&provision::Post<'_>>,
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
    f.as_user_answer(&["bash", "-c"], exported(next));
    no_analytics(f);
}

/// The same, with the export printing `stdout` as it did: not always JSON.
fn steps_plain(f: &Fake, tmp: &str, stdout: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], out(0, stdout, ""));
    no_analytics(f);
}

/// `tehas api --json` as factory-api names it, which owns the words.
fn api_cmd() -> String {
    factory_api::factory::shown(&factory_api::factory::api_args())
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
    f.containing(&api_cmd(), api(&["status", "limit"]));
}

/// The answer of `mktemp` a test wants the run to be given. The command is
/// answered anywhere in its line, so this registers a substring answer: the
/// last one registered wins, which is what lets a test answer the one
/// `mktemp` command of the run however `Fake::new` answered before it.
fn mktemp_answers(f: &Fake, stdout: &str) {
    f.containing("mktemp -d", out(0, stdout, ""));
}

/// The cursor of `project` as the archive holds it, or None when it has no
/// file: the cursor's only reader is the command, so the tests read its file.
fn cursor_file(dir: &Path, project: &str) -> Option<String> {
    match std::fs::read_to_string(provision::cursor_path(dir, project)) {
        Ok(text) => Some(text.lines().next().unwrap_or_default().trim().to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{}: {e}", provision::cursor_path(dir, project).display()),
    }
}

/// `project`'s cursor written by hand, to set where a run starts.
fn put_cursor(dir: &Path, project: &str, text: &str) {
    let path = provision::cursor_path(dir, project);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{text}\n")).unwrap();
}

#[test]
fn the_archive_layout_has_one_owner() {
    let d = dir();
    assert_eq!(
        provision::cursor_path(d.path(), "acme-web"),
        d.path().join("history/acme-web/cursor")
    );
    assert_eq!(
        provision::cycles_dir(d.path(), "acme-web"),
        d.path().join("history/acme-web/cycles")
    );
    // The names the copies go under, and the cursor beside them.
    assert_eq!(provision::CYCLES, "cycles");
    assert_eq!(provision::CURSOR, "cursor");
}

#[test]
fn a_name_that_is_not_a_factory_name_keeps_the_history_inside_the_archive() {
    let d = dir();
    // The command refuses such a name before it gets here; the helper still
    // composes nothing outside the archive (the same refusal as Scratch).
    assert_eq!(
        provision::history_dir(d.path(), "../evil"),
        d.path().join("history").join("-")
    );
}

#[test]
fn a_cursor_is_three_groups_of_digits_or_nothing() {
    for good in ["0-1-1", "1731-4-9", "1-1-1"] {
        assert!(provision::Cursor::parse(good).is_ok(), "{good}");
    }
    for bad in [
        "", "1-1", "1-1-1-1", "a-1-1", "1--1", "0-1-1 ", "$(x)", "1-1-\n",
    ] {
        let e = provision::Cursor::parse(bad).unwrap_err();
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
    let text = std::fs::read_to_string(provision::cursor_path(d.path(), "acme-web")).unwrap();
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

/// What the gate's history read of 2.2 kept for the achievements panel lies
/// beside the archive's own files on a host that was upgraded. Nothing reads
/// it, and the archive's run leaves each file as it is.
#[test]
fn what_the_achievements_read_kept_is_left_as_it_is() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "1731-4-9");
    let history = provision::history_dir(d.path(), "acme-web");
    let kept = [
        ("lines.jsonl", "{\"kind\":\"work\",\"issue\":7}\n"),
        ("lines.cursor", "1731-9-9\n"),
        ("history.lock", ""),
    ];
    for (name, text) in kept {
        std::fs::write(history.join(name), text).unwrap();
    }
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "1731-5-1");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1731-5-1");
    for (name, text) in kept {
        assert_eq!(std::fs::read_to_string(history.join(name)).unwrap(), text);
    }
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

    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "2-1-1");
    let mut left: Vec<String> = std::fs::read_dir(d.path().join("history/acme-web"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    // The cursor and the copies, and no staging file or folder left behind.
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
        mode(&provision::cursor_path(d.path(), "acme-web")),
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
        r#"{"next":"1-1-1"}"#,
        r#"{"api":1,"next":"1-1"}"#,
        r#"{"api":1,"next":"garbage"}"#,
        r#"{"api":1,"next":""}"#,
        r#"{"api":1}"#,
    ] {
        let d = dir();
        let f = Fake::new();
        steps_plain(&f, "/tmp/industry-archive.exp", bad);
        let e = match run_archive(&f, d.path()) {
            Ok(()) => panic!("{bad}: the answer was accepted"),
            Err(e) => e,
        };
        assert!(e.contains("tehas export"), "{bad}: {e}");
        assert!(!f.ran("pull: "), "{bad}: {:?}", f.calls());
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
    std::fs::create_dir_all(provision::history_dir(d.path(), "acme-web")).unwrap();
    let held = settings::lock_as(
        &provision::history_dir(d.path(), "acme-web"),
        provision::LOCK,
    )
    .expect("the lock is free to start with");

    match settings::lock_as(
        &provision::history_dir(d.path(), "acme-web"),
        provision::LOCK,
    ) {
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
        settings::lock_as(
            &provision::history_dir(d.path(), "acme-web"),
            provision::LOCK
        )
        .is_ok(),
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
    let pull = at("pull: --recursive acme-web/tmp/industry-archive.abc/cycles");
    let rm = at("rm -rf -- /tmp/industry-archive.abc");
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
        .runs()
        .into_iter()
        .find(|r| words(r).contains("tehas export"))
        .expect("the export ran");
    let said = words(&export);
    assert!(
        said.contains(
            "/home/tehas/tehas/current/bin/tehas export --json --after '0-1-1' '/tmp/industry-archive.exp'"
        ),
        "{said}"
    );
    assert!(said.contains(". /home/tehas/tehas/env.sh"), "{said}");
    assert!(
        matches!(&export.who, Who::User { name, .. } if name.as_str() == "tehas"),
        "as the factory's user: {export:?}"
    );
    assert_eq!(export.cwd.as_ref().map(|c| c.as_str()), Some("/home/tehas"));
    assert!(
        f.port
            .calls()
            .iter()
            .any(|c| matches!(c, Call::Exec(t, r, _) if *t == acme() && *r == export)),
        "on the machine"
    );
    // tehas never writes an export under the factory's home, and industry
    // asks for it outside: nothing of the factory is left in /tmp by this.
    assert!(
        !said.contains("/home/tehas/industry-archive"),
        "the export is outside the factory's home: {said}"
    );
}

#[test]
fn the_copy_lands_in_the_archive_by_factory() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, d.path()).unwrap();

    // The whole export, from its cycles into the run's own folder in the
    // factory's history, bounded, and from there into the history's cycles.
    let pulls: Vec<Call> = f
        .port
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Pull(..)))
        .collect();
    let fresh = format!("history/acme-web/.cycles.new.{}/cycles", process::id());
    let to = HostPath::new(&d.path().join(fresh)).unwrap();
    assert_eq!(
        pulls,
        [Call::Pull(
            acme(),
            GuestPath::new("/tmp/industry-archive.exp/cycles").unwrap(),
            to,
            true,
            provision::COPY_BOUND,
        )]
    );
    assert_eq!(provision::COPY_BOUND, Duration::from_secs(4 * 60 * 60));
    assert_eq!(
        tree(&d.path().join("history/acme-web")),
        ["cursor = 7-1-1", "cycles/"]
    );
}

/// A copy down past its bound may have happened in part: the cursor stays,
/// so those cycles are copied again.
#[test]
fn a_copy_past_its_bound_leaves_the_cursor_as_it_was() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "99-1-1");
    f.port
        .lose_answer(Op::Pull, Times::Always, provision::LostAs::NoAnswer);
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.starts_with("copy the cycles to ") && e.ends_with(": no answer in 25s"),
        "{e}"
    );
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "10-1-1");
    assert!(f.removed("/tmp/industry-archive.exp"), "{:?}", f.calls());
}

/// The point of the cursor: a copy that did not arrive must be copied again.
#[test]
fn a_failed_copy_leaves_the_cursor_as_it_was() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    steps(&f, "/tmp/industry-archive.exp", "99-1-1");
    f.refuse_pull(Times::Always);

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
        !f.ran("pull: "),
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
    steps_plain(&f, "/tmp/industry-archive.exp", &export_answer("10-1-1"));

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
    f.refuse("mktemp -d", "mktemp: No space left on device");

    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("make a directory for the export"), "{e}");
    assert!(!f.ran("pull: "), "{:?}", f.calls());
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
        f.as_user_answer(&["bash", "-c"], exported("1-1-1"));

        let e = match run_archive(&f, d.path()) {
            Ok(()) => panic!("{why}: the answer was accepted"),
            Err(e) => e,
        };
        assert!(e.contains("make a directory for the export"), "{why}: {e}");
        assert!(!f.ran("pull: "), "{why}: {:?}", f.calls());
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
    f.as_user_answer(&["bash", "-c"], exported("1-1-1"));
    no_analytics(&f);

    run_archive(&f, d.path()).unwrap();
    assert!(
        f.ran("pull: --recursive acme-web/tmp/industry-archive.AbCdEfGh/cycles"),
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
        !f.ran("pull: "),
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
        "rm -rf -- /tmp/industry-archive.exp",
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

    // The export is asked for its answer, within the bound on a question;
    // the copy is a copy down, not a run.
    let export = f
        .runs()
        .into_iter()
        .find(|r| words(r).contains("tehas export"))
        .expect("the export ran");
    // Its size grows with the factory: a bound of its own, 64 MiB.
    assert_eq!(export.keep, Keep::UpTo(64 << 20));
    assert_eq!(export.within, Bound::Within(Duration::from_secs(25)));
    assert!(f.ran("pull: --recursive"), "{:?}", f.calls());
}

// --- The copy's arrival -----------------------------------------------------

/// What stands under `at`, each name once and sorted: a folder with a `/`, a
/// file with its text, a link with where it leads.
fn tree(at: &Path) -> Vec<String> {
    fn walk(top: &Path, at: &Path, all: &mut Vec<String>) {
        for e in std::fs::read_dir(at).unwrap() {
            let e = e.unwrap();
            let name = e.path().strip_prefix(top).unwrap().display().to_string();
            let kind = e.file_type().unwrap();
            if kind.is_symlink() {
                let to = std::fs::read_link(e.path()).unwrap();
                all.push(format!("{name} -> {}", to.display()));
            } else if kind.is_dir() {
                all.push(format!("{name}/"));
                walk(top, &e.path(), all);
            } else {
                let text = std::fs::read_to_string(e.path()).unwrap();
                all.push(format!("{name} = {}", text.trim_end()));
            }
        }
    }
    let mut all = Vec::new();
    walk(at, at, &mut all);
    all.sort();
    all
}

/// One thing under a factory's `cycles`.
#[derive(Clone)]
enum Holds {
    Folder,
    File(&'static str),
    Link(PathBuf),
    Pipe,
}

/// `what` laid at `at`, as the fake's copy down lays it.
fn lay(at: &Path, what: &Holds) {
    match what {
        Holds::Folder if at.is_dir() => {}
        Holds::Folder => std::fs::create_dir(at).unwrap(),
        Holds::File(text) => std::fs::write(at, text).unwrap(),
        Holds::Link(to) => std::os::unix::fs::symlink(to, at).unwrap(),
        Holds::Pipe => {
            let made = process::Command::new("mkfifo").arg(at).status().unwrap();
            assert!(made.success());
        }
    }
}

/// A run of acme-web whose export holds `cycles` and names `next`. The copy
/// goes into the target, or into a folder `cycles` below it when the target is
/// there.
fn holding(next: &str, cycles: &[(&'static str, Holds)]) -> Fake {
    let tmp = "/tmp/industry-archive.exp";
    let f = Fake::new();
    steps(&f, tmp, next);
    let cycles = cycles.to_vec();
    f.port.lays(
        &GuestPath::new(&format!("{tmp}/cycles")).unwrap(),
        move |to| {
            let to = if to.exists() {
                to.join("cycles")
            } else {
                to.to_owned()
            };
            lay(&to, &Holds::Folder);
            for (name, what) in &cycles {
                lay(&to.join(name), what);
            }
        },
    );
    f
}

/// The history of acme-web in `d`, made, and a second folder with a file in
/// it.
fn history_and_other(d: &Path) -> (PathBuf, PathBuf) {
    let (history, other) = (provision::history_dir(d, "acme-web"), d.join("other"));
    std::fs::create_dir_all(&history).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("kept"), "as it was").unwrap();
    (history, other)
}

/// Two runs with a copy that the history does not take for what it holds at
/// `at`, then two with `copy`, which it takes.
fn refused_then_taken(
    (at, to): (&'static str, &str),
    copy: &[(&'static str, Holds)],
    then: &[&str],
) {
    let d = dir();
    let (history, other) = history_and_other(d.path());
    let mut refused: Vec<_> = copy.iter().take_while(|(n, _)| *n != at).cloned().collect();
    refused.push((at, Holds::Link(other.join(to))));
    let mut runs = Vec::new();
    let mut stood = Vec::new();
    for holds in [&refused, &refused, &copy.to_vec(), &copy.to_vec()] {
        runs.push(run_archive(&holding("1-1-1", holds), d.path()));
        stood.push(tree(&history));
    }

    assert_eq!(
        tree(&other),
        ["kept = as it was"],
        "the second folder stays as it is"
    );
    for n in [0, 1] {
        let e = runs[n].as_ref().unwrap_err();
        assert!(e.starts_with("copy the cycles to "), "{e}");
        let named = format!("\"cycles/{at}\" on the machine is a link");
        assert!(e.contains(&named), "{e}");
        assert!(stood[n].is_empty(), "nothing moved: {:?}", stood[n]);
    }
    for n in [2, 3] {
        runs[n].as_ref().unwrap();
        assert_eq!(stood[n], then);
    }
}

#[test]
fn a_copy_refused_for_a_folder_s_name_leaves_nothing_and_the_next_one_is_taken() {
    refused_then_taken(
        ("a", ""),
        &[("a", Holds::Folder), ("a/kept", Holds::File("the copy's"))],
        &[
            "cursor = 1-1-1",
            "cycles/",
            "cycles/a/",
            "cycles/a/kept = the copy's",
        ],
    );
}

#[test]
fn a_copy_refused_for_a_file_s_name_leaves_nothing_and_the_next_one_is_taken() {
    refused_then_taken(
        ("1-1-1/log", "kept"),
        &[
            ("1-1-1", Holds::Folder),
            ("1-1-1/log", Holds::File("the copy's")),
        ],
        &[
            "cursor = 1-1-1",
            "cycles/",
            "cycles/1-1-1/",
            "cycles/1-1-1/log = the copy's",
        ],
    );
}

/// Folders and files alone are taken, and what stands at `cycles` itself is a
/// folder of them.
#[test]
fn a_copy_of_any_other_kind_stops_the_run_and_the_cursor_stays() {
    for (name, what, kind) in [
        ("1-1-1", Holds::Pipe, "neither a folder nor a file"),
        ("1-1-1", Holds::Link("nowhere".into()), "a link"),
    ] {
        let d = dir();
        put_cursor(d.path(), "acme-web", "0-1-1");
        let f = holding("1-1-1", &[(name, what)]);
        let e = run_archive(&f, d.path()).unwrap_err();
        assert!(
            e.contains(&format!("\"cycles/{name}\" on the machine is {kind}")),
            "{e}"
        );
        let history = provision::history_dir(d.path(), "acme-web");
        assert_eq!(tree(&history), ["cursor = 0-1-1"]);
        assert!(f.removed("/tmp/industry-archive.exp"), "{:?}", f.calls());
    }
    for (what, kind) in [
        (Holds::Link("nowhere".into()), "a link"),
        (Holds::File("x"), "a file"),
    ] {
        let d = dir();
        let f = holding("1-1-1", &[]);
        let cycles = GuestPath::new("/tmp/industry-archive.exp/cycles").unwrap();
        f.port.lays(&cycles, move |to| lay(to, &what));
        let e = run_archive(&f, d.path()).unwrap_err();
        assert!(
            e.contains(&format!("what arrived is {kind}, not a folder")),
            "{e}"
        );
        assert!(tree(&provision::history_dir(d.path(), "acme-web")).is_empty());
    }
}

#[test]
fn two_runs_leave_the_cycles_in_one_folder() {
    let d = dir();
    let one = [
        ("1-1-1", Holds::Folder),
        ("1-1-1/history.json", Holds::File("one")),
    ];
    run_archive(&holding("1-1-1", &one), d.path()).unwrap();
    let two = [
        ("2-1-1", Holds::Folder),
        ("2-1-1/history.json", Holds::File("two")),
    ];
    run_archive(&holding("2-1-1", &two), d.path()).unwrap();
    assert_eq!(
        tree(&provision::history_dir(d.path(), "acme-web")),
        [
            "cursor = 2-1-1",
            "cycles/",
            "cycles/1-1-1/",
            "cycles/1-1-1/history.json = one",
            "cycles/2-1-1/",
            "cycles/2-1-1/history.json = two",
        ]
    );
}

/// A folder comes down with the mode it had on the machine, after what it
/// holds.
#[test]
fn a_folder_that_came_down_closed_is_opened_to_its_owner() {
    let d = dir();
    let f = holding("1-1-1", &[]);
    let cycles = GuestPath::new("/tmp/industry-archive.exp/cycles").unwrap();
    f.port.lays(&cycles, |to| {
        std::fs::create_dir_all(to.join("1-1-1/logs")).unwrap();
        std::fs::write(to.join("1-1-1/logs/a"), "one").unwrap();
        for closed in ["1-1-1/logs", "1-1-1"] {
            let none = std::fs::Permissions::from_mode(0o000);
            std::fs::set_permissions(to.join(closed), none).unwrap();
        }
    });
    run_archive(&f, d.path()).unwrap();
    assert_eq!(
        tree(&provision::cycles_dir(d.path(), "acme-web")),
        ["1-1-1/", "1-1-1/logs/", "1-1-1/logs/a = one"]
    );
}

/// A file that came down closed is opened to its owner, whose run syncs it.
#[test]
fn a_file_that_came_down_closed_is_opened_to_its_owner() {
    let d = dir();
    let f = holding("1-1-1", &[]);
    let cycles = GuestPath::new("/tmp/industry-archive.exp/cycles").unwrap();
    f.port.lays(&cycles, |to| {
        std::fs::create_dir_all(to.join("1-1-1")).unwrap();
        std::fs::write(to.join("1-1-1/log"), "one").unwrap();
        set_mode(&to.join("1-1-1/log"), 0o000);
    });
    run_archive(&f, d.path()).unwrap();
    assert_eq!(
        tree(&provision::cycles_dir(d.path(), "acme-web")),
        ["1-1-1/", "1-1-1/log = one"]
    );
}

/// The cursor waits for the disk: a folder of the history that took a file and
/// cannot be synced, here as it does not open, stops the run by its name.
#[test]
fn the_cursor_stays_when_the_copy_is_not_on_the_disk() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "0-1-1");
    let at = provision::cycles_dir(d.path(), "acme-web").join("1-1-1");
    std::fs::create_dir_all(&at).unwrap();
    set_mode(&at, 0o300);
    let copy = [("1-1-1", Holds::Folder), ("1-1-1/log", Holds::File("one"))];
    let done = run_archive(&holding("1-1-1", &copy), d.path());
    set_mode(&at, 0o700);
    let e = done.unwrap_err();
    assert!(e.contains(&format!("{at:?}: ")), "{e}");
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "0-1-1");

    run_archive(&holding("1-1-1", &copy), d.path()).unwrap();
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1-1-1");
}

/// The history as an earlier release left it: the first copy in `cycles`, all
/// later ones in `cycles/cycles`.
#[test]
fn the_two_folders_of_an_earlier_release_become_one() {
    let d = dir();
    let (history, _) = history_and_other(d.path());
    for (at, text) in [
        ("cycles/1-1-1/log", "first"),
        ("cycles/1-1-1/only-first", "first"),
        ("cycles/2-1-1/log", "first"),
        ("cycles/cycles/1-1-1/log", "later"),
        ("cycles/cycles/1-1-1/only-later", "later"),
        ("cycles/cycles/3-1-1/log", "later"),
    ] {
        let at = history.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    let f = holding(
        "4-1-1",
        &[("4-1-1", Holds::Folder), ("4-1-1/log", Holds::File("new"))],
    );
    run_archive(&f, d.path()).unwrap();
    assert_eq!(
        tree(&history),
        [
            "cursor = 4-1-1",
            "cycles/",
            "cycles/1-1-1/",
            "cycles/1-1-1/log = later",
            "cycles/1-1-1/only-first = first",
            "cycles/1-1-1/only-later = later",
            "cycles/2-1-1/",
            "cycles/2-1-1/log = first",
            "cycles/3-1-1/",
            "cycles/3-1-1/log = later",
            "cycles/4-1-1/",
            "cycles/4-1-1/log = new",
        ]
    );
    let moved = |f: &Fake| f.said().iter().filter(|l| l.contains("moved up")).count();
    assert_eq!(moved(&f), 1, "{:?}", f.said());
    let f = holding("4-1-1", &[]);
    run_archive(&f, d.path()).unwrap();
    assert_eq!(moved(&f), 0, "{:?}", f.said());
}

/// What an earlier release left at a name the copy needs, and is no folder for
/// a folder or no file for a file: the run stops at it, by name, and it and
/// all else stay as they are.
#[test]
fn what_stands_in_the_way_of_a_copy_stops_the_run_and_stays() {
    let d = dir();
    let (_, other) = history_and_other(d.path());
    let to_other = || Holds::Link(other.clone());
    let to_file = || Holds::Link(other.join("kept"));
    let folder = || Holds::Folder;
    type Stood = Vec<(&'static str, Holds)>;
    let cases: [(&str, Stood, &str); 11] = [
        ("cycles", vec![("cycles", to_other())], "a link"),
        ("cycles", vec![("cycles", Holds::File("x"))], "a file"),
        (
            "cycles/cycles",
            vec![("cycles", folder()), ("cycles/cycles", to_other())],
            "a link",
        ),
        (
            "cycles/a",
            vec![("cycles", folder()), ("cycles/a", to_other())],
            "a link",
        ),
        (
            "cycles/a",
            vec![("cycles", folder()), ("cycles/a", Holds::File("x"))],
            "a file",
        ),
        (
            "cycles/a/kept",
            vec![
                ("cycles", folder()),
                ("cycles/a", folder()),
                ("cycles/a/kept", to_file()),
            ],
            "a link",
        ),
        (
            "cycles/a/kept",
            vec![
                ("cycles", folder()),
                ("cycles/a", folder()),
                ("cycles/a/kept", folder()),
            ],
            "a folder",
        ),
        // The first copy's, and the later copies' folder of its name.
        (
            "cycles/a",
            vec![
                ("cycles", folder()),
                ("cycles/a", to_other()),
                ("cycles/cycles", folder()),
                ("cycles/cycles/a", folder()),
                ("cycles/cycles/a/kept", Holds::File("later")),
            ],
            "a link",
        ),
        // The first copy's folder, and the later copies' of its name, which
        // is the one to put somewhere else.
        (
            "cycles/cycles/a",
            vec![
                ("cycles", folder()),
                ("cycles/a", folder()),
                ("cycles/a/kept", Holds::File("first")),
                ("cycles/cycles", folder()),
                ("cycles/cycles/a", to_other()),
            ],
            "a link",
        ),
        (
            "cycles/cycles/a",
            vec![
                ("cycles", folder()),
                ("cycles/a", folder()),
                ("cycles/a/kept", Holds::File("first")),
                ("cycles/cycles", folder()),
                ("cycles/cycles/a", Holds::File("x")),
            ],
            "a file",
        ),
        // The later copies' folder stays, and the one inside it is named.
        (
            "cycles/cycles/cycles",
            vec![
                ("cycles", folder()),
                ("cycles/cycles", folder()),
                ("cycles/cycles/b", folder()),
                ("cycles/cycles/b/log", Holds::File("later")),
                ("cycles/cycles/cycles", folder()),
            ],
            "a folder",
        ),
    ];
    for (n, (at, stood, kind)) in cases.into_iter().enumerate() {
        let archive = d.path().join(format!("archive-{n}"));
        put_cursor(&archive, "acme-web", "0-1-1");
        let history = provision::history_dir(&archive, "acme-web");
        for (name, what) in &stood {
            lay(&history.join(name), what);
        }
        let before = tree(&history);
        let copy = [
            ("b", Holds::Folder),
            ("b/log", Holds::File("new")),
            ("a", Holds::Folder),
            ("a/kept", Holds::File("new")),
        ];
        let done = run_archive(&holding("1-1-1", &copy), &archive);
        assert_eq!(
            tree(&other),
            ["kept = as it was"],
            "{n}: the second folder stays as it is"
        );
        let e = done.unwrap_err();
        let named = format!(
            "copy the cycles to {}: {:?} is {kind}, ",
            history.display(),
            history.join(at)
        );
        assert!(e.starts_with(&named), "{n}: {e}");
        assert!(e.contains(": put it somewhere else, "), "{n}: {e}");
        assert_eq!(tree(&history), before, "{n}: nothing moved");
    }
}

/// What stands in the history where no copy goes is left there.
#[test]
fn what_is_in_no_copys_way_stays_as_it_is() {
    let d = dir();
    let (history, other) = history_and_other(d.path());
    lay(&history.join("cycles"), &Holds::Folder);
    lay(&history.join("cycles/cycles"), &Holds::Folder);
    lay(&history.join("cycles/a"), &Holds::Link(other.clone()));
    lay(
        &history.join("cycles/cycles/b"),
        &Holds::Link(other.clone()),
    );
    let f = holding("1-1-1", &[("1-1-1", Holds::Folder)]);
    run_archive(&f, d.path()).unwrap();
    assert_eq!(
        tree(&history),
        [
            "cursor = 1-1-1".to_owned(),
            "cycles/".to_owned(),
            "cycles/1-1-1/".to_owned(),
            format!("cycles/a -> {}", other.display()),
            format!("cycles/b -> {}", other.display()),
        ]
    );
    assert_eq!(tree(&other), ["kept = as it was"]);
}

/// A copy that stops on its way leaves nothing in the history, and what a run
/// that was cut left there goes with the next one.
#[test]
fn a_cut_run_leaves_a_folder_that_the_next_one_clears() {
    let d = dir();
    let (history, other) = history_and_other(d.path());
    let copy = [("1-1-1", Holds::Folder), ("1-1-1/log", Holds::File("one"))];
    let f = holding("1-1-1", &copy);
    f.port
        .lose_answer(Op::Pull, Times::Always, provision::LostAs::NoAnswer);
    run_archive(&f, d.path()).unwrap_err();
    assert!(tree(&history).is_empty(), "{:?}", tree(&history));

    let left = history.join(".cycles.new.1");
    for at in [left.clone(), left.join("cycles"), left.join("cycles/a")] {
        lay(&at, &Holds::Folder);
    }
    lay(&left.join("cycles/a/log"), &Holds::File("half"));
    lay(&left.join("cycles/b"), &Holds::Link(other.clone()));
    lay(&left.join("cycles/c"), &Holds::Link(other.join("kept")));
    let closed = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(left.join("cycles/a"), closed).unwrap();
    lay(&history.join(".cycles.new.2"), &Holds::Link(other.clone()));

    run_archive(&holding("1-1-1", &copy), d.path()).unwrap();
    assert_eq!(
        tree(&history),
        [
            "cursor = 1-1-1",
            "cycles/",
            "cycles/1-1-1/",
            "cycles/1-1-1/log = one"
        ]
    );
    assert_eq!(tree(&other), ["kept = as it was"]);
}

/// A folder of a cut run that can not be cleared is said and stays, and the
/// run goes on. This one is deeper than a path can name.
#[test]
fn a_folder_that_can_not_be_cleared_is_said_and_the_run_goes_on() {
    let d = dir();
    let (history, _) = history_and_other(d.path());
    let deep = |top: &Path| {
        let mut at = top.to_owned();
        for _ in 0..15 {
            at.push("a".repeat(200));
        }
        std::fs::create_dir_all(&at).unwrap();
        at
    };
    let left = history.join(".cycles.new.1");
    let below = d.path().join("below");
    deep(&below);
    std::fs::rename(&below, deep(&left).join("below")).unwrap();

    let f = holding("1-1-1", &[("1-1-1", Holds::Folder)]);
    run_archive(&f, d.path()).unwrap();
    let said = f.said();
    let stays = said
        .iter()
        .filter(|l| l.starts_with("a folder that a cut run left stays: "));
    assert_eq!(stays.count(), 1, "{said:?}");
    assert!(left.is_dir());
    assert!(history.join("cycles/1-1-1").is_dir());
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1-1-1");
}

/// The folder a copy arrives in is its owner's alone.
#[test]
fn the_folder_a_copy_arrives_in_has_mode_700() {
    let d = dir();
    let f = holding("1-1-1", &[]);
    let cycles = GuestPath::new("/tmp/industry-archive.exp/cycles").unwrap();
    let seen = Arc::new(Mutex::new(None));
    let mode = Arc::clone(&seen);
    f.port.lays(&cycles, move |to| {
        let fresh = std::fs::metadata(to.parent().unwrap()).unwrap();
        *mode.lock().unwrap() = Some(fresh.permissions().mode() & 0o7777);
        lay(to, &Holds::Folder);
    });
    run_archive(&f, d.path()).unwrap();
    assert_eq!(*seen.lock().unwrap(), Some(0o700));
}

const THREE: [&str; 3] = ["1-1-1", "2-1-1", "3-1-1"];

/// A copy of [`THREE`] cycles, each with its log.
fn three() -> Fake {
    let copy: Vec<_> = [
        ("1-1-1", "1-1-1/log"),
        ("2-1-1", "2-1-1/log"),
        ("3-1-1", "3-1-1/log"),
    ]
    .into_iter()
    .flat_map(|(cycle, log)| [(cycle, Holds::Folder), (log, Holds::File("the copy's"))])
    .collect();
    holding("3-1-1", &copy)
}

/// The history [`three`] leaves when the cycle `first` stood there with a file
/// of its own.
fn whole(first: &str) -> Vec<String> {
    let mut all = vec!["cursor = 3-1-1".to_owned(), "cycles/".to_owned()];
    for cycle in THREE {
        all.push(format!("cycles/{cycle}/"));
        if cycle == first {
            all.push(format!("cycles/{cycle}/kept = first"));
        }
        all.push(format!("cycles/{cycle}/log = the copy's"));
    }
    all
}

/// The cycle `name` standing in acme-web's history in `d` with a file of its
/// own, closed to writing: a move stops there.
fn closed(d: &Path, name: &str) -> PathBuf {
    let at = provision::cycles_dir(d, "acme-web").join(name);
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("kept"), "first").unwrap();
    set_mode(&at, 0o555);
    at
}

fn set_mode(at: &Path, mode: u32) {
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Whichever cycle the move stops at, the first, the last or one between, the
/// cursor stays and the next run brings them all.
#[test]
fn a_move_into_the_history_that_is_cut_ends_whole_with_the_next_run() {
    let mut between = 0;
    for name in THREE {
        let d = dir();
        put_cursor(d.path(), "acme-web", "0-1-1");
        let at = closed(d.path(), name);
        run_archive(&three(), d.path()).unwrap_err();
        assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "0-1-1");
        let cycles = provision::cycles_dir(d.path(), "acme-web");
        let moved = |n: &&str| cycles.join(n).join("log").exists();
        between += usize::from(THREE.iter().filter(|n| moved(n)).count() == 1);

        set_mode(&at, 0o755);
        run_archive(&three(), d.path()).unwrap();
        assert_eq!(
            tree(&provision::history_dir(d.path(), "acme-web")),
            whole(name)
        );
    }
    assert!(between > 0, "no move was cut between two cycles");
}

/// The same for the move of the later copies up to the first: what did not
/// move stands where it was, and the next run moves it.
#[test]
fn a_move_into_one_folder_that_is_cut_ends_whole_with_the_next_run() {
    let mut between = 0;
    for name in THREE {
        let d = dir();
        put_cursor(d.path(), "acme-web", "3-1-1");
        let at = closed(d.path(), name);
        let cycles = provision::cycles_dir(d.path(), "acme-web");
        for later in THREE {
            let later = cycles.join("cycles").join(later);
            std::fs::create_dir_all(&later).unwrap();
            std::fs::write(later.join("log"), "the copy's").unwrap();
        }
        let f = holding("3-1-1", &[]);
        run_archive(&f, d.path()).unwrap_err();
        assert!(!f.ran("pull: "), "{:?}", f.calls());
        let mut up = 0;
        for later in THREE {
            let moved = cycles.join(later).join("log").exists();
            let waits = cycles.join("cycles").join(later).join("log").exists();
            assert!(moved != waits, "{later} stands in one of the two");
            up += usize::from(moved);
        }
        between += usize::from(up == 1);

        set_mode(&at, 0o755);
        run_archive(&holding("3-1-1", &[]), d.path()).unwrap();
        assert_eq!(
            tree(&provision::history_dir(d.path(), "acme-web")),
            whole(name)
        );
    }
    assert!(between > 0, "no move was cut between two cycles");
}

// --- The Incus of the host ---------------------------------------------------

/// The run asks the host's Incus client first, and takes 7.7 and later. An
/// older one, and one whose version does not read, ends it with nothing asked
/// of the machine and the archive as it was.
#[test]
fn a_copy_asks_for_the_version_of_incus() {
    let lost = MachineFault::Refused(Refusal::Invalid, Said::new("exit 1"));
    for (says, fails, stands) in [
        (incus(7, 6), None, "Incus is 7.6"),
        (incus(6, 23), None, "Incus is 6.23"),
        (None, None, "the version of Incus could not be read"),
        (
            incus(7, 7),
            Some(lost),
            "the version of Incus could not be read",
        ),
    ] {
        let d = dir();
        put_cursor(d.path(), "acme-web", "0-1-1");
        let f = holding("1-1-1", &[("1-1-1", Holds::Folder)]);
        f.port.host(says, true, true);
        if let Some(fault) = fails {
            f.port.fail(Op::Version, Times::Always, fault);
        }
        let e = run_archive(&f, d.path()).unwrap_err();
        let then = if stands.starts_with("Incus is") {
            "Upgrade Incus, then run this again: "
        } else {
            "Run incus --version and see what it says, then run this again; "
        };
        let line =
            format!("{stands}; industry needs 7.7 or newer to copy a factory's history. {then}");
        assert!(e.starts_with(&line), "{e}");
        assert_eq!(f.port.calls(), [Call::Version]);
        assert!(f.host.borrow().is_empty(), "{:?}", f.calls());
        assert_eq!(f.said(), Vec::<String>::new());
        assert_eq!(
            tree(d.path()),
            [
                "history/",
                "history/acme-web/",
                "history/acme-web/cursor = 0-1-1"
            ]
        );
    }
    for says in [incus(7, 7), incus(7, 10), incus(8, 0)] {
        let d = dir();
        let f = holding("1-1-1", &[("1-1-1", Holds::Folder)]);
        f.port.host(says, true, true);
        run_archive(&f, d.path()).unwrap();
        assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1-1-1");
    }
}

// --- The analytics copy -----------------------------------------------------

/// A run whose factory has analytics, its export answering as tehas does.
fn analytics_steps(f: &Fake, tmp: &str) {
    mktemp_answers(f, &format!("{tmp}\n"));
    f.as_user_answer(&["bash", "-c"], exported("5-1-1"));
    f.containing(&api_cmd(), api(&["status", "analytics"]));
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
    let pending = provision::pending_dir(dir);
    std::fs::create_dir_all(&pending).unwrap();
    let path = pending.join(provision::pending_name(project, at));
    std::fs::write(&path, b"SQLite format 3\0").unwrap();
    path
}

/// A group this process may give a file it owns, other than `not`: one of
/// its own other groups, or any group as root. None when it has no other.
fn another_group(not: u32) -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let field = |name: &str| -> Vec<u32> {
        let line = status.lines().find_map(|l| l.strip_prefix(name));
        line.unwrap_or_default()
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    if field("Uid:").get(1) == Some(&0) {
        return Some(if not == 1 { 2 } else { 1 });
    }
    field("Groups:").into_iter().find(|g| *g != not)
}

/// What stands under `at` and is not of `group`, by name.
fn of_others(at: &Path, group: u32) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(at).unwrap() {
        let e = e.unwrap();
        let m = e.metadata().unwrap();
        if m.gid() != group {
            out.push(e.path().display().to_string());
        }
        if m.is_dir() {
            out.extend(of_others(&e.path(), group));
        }
    }
    out
}

/// All that a run brings and makes belongs to the owner of the folder it
/// stands in, so the timer's user can work on after a run of root's. A test
/// that is not root cannot give a file another user, and the user rides the
/// same call as the group: here the archive is of one of this process's other
/// groups, then one factory's history alone. A user in no second group cannot
/// show this: the test then prints why and stops.
#[test]
fn what_a_run_brings_belongs_to_the_owner_of_the_archive() {
    let d = dir();
    let own = std::fs::metadata(d.path()).unwrap().gid();
    let Some(group) = another_group(own) else {
        eprintln!("skipped: the user running this test is in no second group");
        return;
    };
    let run = |dir: &Path| {
        let tmp = "/tmp/industry-archive.exp";
        let copy = [
            ("5-1-1", Holds::Folder),
            ("5-1-1/logs", Holds::Folder),
            ("5-1-1/logs/a", Holds::File("one")),
        ];
        let f = holding("5-1-1", &copy);
        analytics_steps(&f, tmp);
        let _lock = provision::archive_lock(dir, "acme-web").unwrap();
        run_archive(&f, dir).unwrap();
        let state = provision::read_state(dir, "acme-web").unwrap();
        assert_eq!(state.fetched, Some(NOW));
        assert_eq!(provision::pending(dir, "acme-web").unwrap().len(), 1);
    };
    let give = |at: &Path| std::os::unix::fs::chown(at, None, Some(group)).unwrap();

    let whole = d.path().join("whole");
    std::fs::create_dir(&whole).unwrap();
    give(&whole);
    run(&whole);
    assert_eq!(of_others(&whole, group), Vec::<String>::new());

    let one = d.path().join("one");
    let history = provision::history_dir(&one, "acme-web");
    std::fs::create_dir_all(&history).unwrap();
    give(&history);
    run(&one);
    assert_eq!(of_others(&history, group), Vec::<String>::new());
    assert_eq!(of_others(&one.join("analytics"), own), Vec::<String>::new());
}

/// curl's answer for a post: the body, then the status `-w` adds.
fn warehouse(code: u16, body: &str) -> Output {
    out(0, &format!("{body}\n{code}"), "")
}

fn post() -> provision::Post<'static> {
    provision::Post {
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
    let api = at(&api_cmd());
    let fetch = at(
        "/home/tehas/tehas/current/bin/tehas analytics copy --to '/tmp/industry-archive.exp/analytics.db' --json",
    );
    let pull = at("pull: acme-web/tmp/industry-archive.exp/analytics.db");
    let rm = at("rm -rf -- /tmp/industry-archive.exp");
    assert!(
        export < api && api < fetch && fetch < pull && pull < rm,
        "{calls:#?}"
    );
    let line = &calls[pull];
    assert!(!line.contains("--recursive"), "one file: {line}");
    assert!(
        f.port
            .calls()
            .iter()
            .all(|c| !matches!(c, Call::Pull(.., within) if *within != provision::COPY_BOUND)),
        "bounded"
    );
    assert!(
        !f.ran("analytics export"),
        "the old form only on usage: {calls:#?}"
    );

    let name = "acme-web-1792800000.db";
    assert_eq!(provision::pending_name("acme-web", NOW), name);
    let copy = provision::pending_dir(d.path()).join(name);
    assert!(copy.is_file(), "the copy waits in the archive");
    assert!(
        !provision::pending_dir(d.path())
            .join(format!("{name}.part"))
            .exists(),
        "no partial copy is left"
    );
    let state = provision::read_state(d.path(), "acme-web").unwrap();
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
    assert!(provision::pending(d.path(), "acme-web").unwrap().is_empty());
    assert_eq!(
        provision::read_state(d.path(), "acme-web").unwrap().fetched,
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
        !f.ran("analytics.db to /"),
        "nothing is pulled: {:?}",
        f.calls()
    );
    assert!(provision::pending(d.path(), "acme-web").unwrap().is_empty());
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
    assert!(e.contains("`tehas analytics` as the factory"), "{e}");
    assert!(
        !f.ran("analytics.db to /"),
        "nothing is pulled: {:?}",
        f.calls()
    );
    assert!(provision::pending(d.path(), "acme-web").unwrap().is_empty());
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
    assert!(provision::pending(d.path(), "acme-web").unwrap().is_empty());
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
    f.containing(&api_cmd(), out(0, "not json", ""));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("tehas api printed no answer"), "{e}");
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
}

#[test]
fn a_failed_analytics_pull_leaves_no_copy() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    // The copy of the cycles comes down; the analytics' does not.
    f.refuse_pull(Times::After(1));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics"), "{e}");
    let left: Vec<_> = std::fs::read_dir(provision::pending_dir(d.path()))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        provision::read_state(d.path(), "acme-web").unwrap().fetched,
        None
    );
}

/// The analytics come down as a plain file or not at all, and a waiting copy
/// is one.
#[test]
fn a_copy_of_the_analytics_is_a_plain_file() {
    let d = dir();
    let (_, other) = history_and_other(d.path());
    let f = Fake::new();
    analytics_steps(&f, "/tmp/industry-archive.exp");
    let file = GuestPath::new("/tmp/industry-archive.exp/analytics.db").unwrap();
    let kept = other.join("kept");
    f.port
        .lays(&file, move |to| lay(to, &Holds::Link(kept.clone())));
    let pending = provision::pending_dir(d.path());
    std::fs::create_dir_all(&pending).unwrap();
    let older = pending.join(provision::pending_name("acme-web", 1_792_000_000));
    lay(&older, &Holds::Link(other.join("kept")));
    let before = tree(&pending);
    f.containing("curl", warehouse(200, "{}"));

    let done = run_archive_at(&f, d.path(), NOW, Some(&post()));
    assert!(!f.ran("curl"), "nothing is posted: {:?}", f.calls());
    let e = done.unwrap_err();
    assert!(e.contains("what arrived is a link, not a file"), "{e}");
    assert_eq!(tree(&pending), before);
    assert_eq!(tree(&other), ["kept = as it was"]);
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
    let max_time = provision::POST_MAX_TIME.as_secs();
    assert!(
        posts[0].contains(&format!("--max-time {max_time} ")),
        "{posts:#?}"
    );
    let bounds = f.bounds.borrow();
    assert_eq!(bounds.len(), 1, "every post goes through input_within");
    assert!(
        bounds[0] > provision::POST_MAX_TIME,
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
    assert!(provision::pending(d.path(), "acme-web").unwrap().is_empty());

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
    let left = provision::pending(d.path(), "acme-web").unwrap();
    assert_eq!(left.len(), 1, "the new copy went: {left:?}");
    let state = provision::read_state(d.path(), "acme-web").unwrap();
    assert_eq!(
        state.refused,
        Some(provision::AnalyticsRefusal {
            file: "acme-web-1792000000.db".to_owned(),
            reason: "422: unknown schema version 9".to_owned(),
        })
    );
    let note = provision::read_note(d.path(), "acme-web", true, NOW).unwrap();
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
    assert_eq!(provision::pending(d.path(), "acme-web").unwrap().len(), 2);
    assert!(
        f.said()
            .iter()
            .any(|l| l.contains("did not take") && l.contains("2 copies wait")),
        "{:?}",
        f.said()
    );
    assert_eq!(
        provision::read_state(d.path(), "acme-web").unwrap().refused,
        None
    );
}

/// Only this factory's copies, by their exact name, are posted or deleted.
#[test]
fn other_files_in_pending_are_left_alone() {
    let d = dir();
    let other = waiting(d.path(), "acme-site", 1_792_000_000);
    let pending = provision::pending_dir(d.path());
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
    use provision::{Answer, analytics_answer_of};
    assert_eq!(analytics_answer_of(b"{}\n200", KEY), Answer::Taken);
    assert_eq!(analytics_answer_of(b"\n200", KEY), Answer::Taken);
    assert_eq!(
        analytics_answer_of(b"bad\n422", KEY),
        Answer::Refused("422: bad".to_owned())
    );
    assert_eq!(
        analytics_answer_of(b"not a key here\n\n401", KEY),
        Answer::Refused("401: not a key here".to_owned())
    );
    assert_eq!(
        analytics_answer_of(b"busy; try again\n503", KEY),
        Answer::Down("503: busy; try again".to_owned())
    );
    assert!(matches!(analytics_answer_of(b"", KEY), Answer::Down(_)));
    // A reason that echoes the key never carries it on.
    let echoed = format!("no {KEY}\n403");
    let Answer::Refused(r) = analytics_answer_of(echoed.as_bytes(), KEY) else {
        panic!()
    };
    assert!(!r.contains(KEY), "{r}");
    // Bounded, as a command's answer is.
    let long = format!("{}\n422", "x".repeat(1000));
    let Answer::Refused(r) = analytics_answer_of(long.as_bytes(), KEY) else {
        panic!()
    };
    assert!(
        r.len() <= provision::ANALYTICS_REASON_MAX + 5,
        "{}",
        r.len()
    );
}

#[test]
fn a_pending_name_is_the_project_and_ten_digits() {
    assert_eq!(
        provision::pending_name("acme-web", 5),
        "acme-web-0000000005.db"
    );
    assert_eq!(
        provision::pending_at("acme-web", "acme-web-0000000005.db"),
        Some(5)
    );
    assert_eq!(
        provision::pending_at("acme", "acme-web-0000000005.db"),
        None
    );
    assert_eq!(provision::pending_at("acme-web", "acme-web-5.db"), None);
    assert_eq!(
        provision::pending_at("acme-web", "acme-web-000000000x.db"),
        None
    );
}

// --- What status says of it ------------------------------------------------

const DAY: u64 = 24 * 60 * 60;

#[test]
fn status_says_nothing_while_the_copies_are_fresh() {
    use provision::note;
    assert_eq!(note(None, None, &[], true, NOW), None, "never copied");
    assert_eq!(note(Some(NOW - DAY), None, &[], true, NOW), None);
    let fresh = [(NOW - DAY, "acme-web-x.db".to_owned())];
    assert_eq!(note(Some(NOW - DAY), None, &fresh, true, NOW), None);
}

#[test]
fn status_shows_a_copy_older_than_seven_days() {
    let n = provision::note(Some(NOW - 8 * DAY), None, &[], true, NOW).unwrap();
    assert_eq!(n, "analytics: last copied 8 days ago");
    assert_eq!(
        provision::note(Some(NOW - 7 * DAY), None, &[], true, NOW),
        None
    );
}

#[test]
fn status_shows_copies_that_wait_longer_than_seven_days() {
    let w = [(NOW - 9 * DAY, "a".to_owned()), (NOW - DAY, "b".to_owned())];
    let n = provision::note(Some(NOW - DAY), None, &w, true, NOW).unwrap();
    assert_eq!(
        n,
        "analytics: 2 copies have waited 9 days for the warehouse"
    );
}

#[test]
fn status_shows_that_nothing_takes_the_copies_without_a_warehouse() {
    let w = [(NOW - DAY, "a".to_owned())];
    let n = provision::note(Some(NOW - DAY), None, &w, false, NOW).unwrap();
    assert_eq!(
        n,
        "analytics: 1 copy waits in the archive; no [warehouse] takes them"
    );
}

#[test]
fn status_shows_a_refusal_only_while_its_file_waits() {
    let r = provision::AnalyticsRefusal {
        file: "a".to_owned(),
        reason: "422: unknown schema version 9".to_owned(),
    };
    let w = [(NOW - DAY, "a".to_owned())];
    assert_eq!(
        provision::note(Some(NOW), Some(&r), &w, true, NOW).unwrap(),
        "analytics: the warehouse refused a: 422: unknown schema version 9"
    );
    assert_eq!(provision::note(Some(NOW), Some(&r), &[], true, NOW), None);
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
        &format!("OTHER=1\n{}={KEY}\n", provision::KEY_ENV),
        0o600,
    );
    assert_eq!(provision::key(Some(&s)).unwrap(), KEY);
}

#[test]
fn a_missing_or_open_key_is_refused_without_its_value() {
    let d = dir();
    assert!(provision::key(None).unwrap_err().contains("--secrets"));
    let s = secrets(d.path(), "OTHER=1\n", 0o600);
    let e = provision::key(Some(&s)).unwrap_err();
    assert!(e.contains("has no INDUSTRY_WAREHOUSE_ARCHIVE_KEY"), "{e}");
    let s = secrets(d.path(), &format!("{}={KEY}\n", provision::KEY_ENV), 0o644);
    let e = provision::key(Some(&s)).unwrap_err();
    assert!(e.contains("readable by others"), "{e}");
    assert!(!e.contains(KEY), "{e}");
}
