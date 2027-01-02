//! `industry factory archive <project>` against a fake runner: the cursor
//! moves only once the copy has come down, a failure leaves it where it was,
//! and an archive directory that is not there stops the command before a
//! machine is touched.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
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

use crate::common::ended as out;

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
    /// The host's command that an interrupt meets, by a part of its line.
    cut_at: RefCell<Option<&'static str>>,
}

/// What the host says of its Incus client.
fn incus(major: u32, minor: u32) -> Option<Version> {
    Some(Version { major, minor })
}

fn acme() -> Target {
    Target::Factory(MachineName::new("acme-web").unwrap())
}

/// What follows the command in a run of the export, or None for another run.
fn export_args(words: &str) -> Option<&str> {
    let (_, args) = words.split_once("tehas export")?;
    Some(args.trim_start())
}

/// Where a run of the export or of the analytics copy writes, from its
/// words: the last quoted word of the export, the quoted word after `--to`.
fn written(words: &str) -> Option<String> {
    let quoted = |w: &str| w.strip_prefix('\'')?.strip_suffix('\'').map(str::to_owned);
    if export_args(words).is_some() {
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
        let empty = r#"{"api":1,"runs":[],"next":null}"#;
        answers.lock().unwrap().containing = vec![
            (history_cmd(), out(0, empty, "")),
            (api_cmd(), api(&["status"])),
            ("du -lsk".to_owned(), sizes(4096, 4096)),
            (HOST_DF.to_owned(), df(100 * GIB)),
        ];
        Fake {
            answers,
            port,
            host: RefCell::default(),
            said: RefCell::default(),
            stdin: RefCell::default(),
            bounds: RefCell::default(),
            cut_at: RefCell::default(),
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

    /// The exports that were run.
    fn exports(&self) -> Vec<Run> {
        let is_export = |run: &Run| export_args(&words(run)).is_some();
        self.runs().into_iter().filter(is_export).collect()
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
    fn interrupted(&self) -> bool {
        self.cut_at.borrow().is_some_and(|part| self.ran(part))
    }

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
    run_archive_at(f, dir, NOW)
}

/// The clock of a run: the analytics copy is named for it.
const NOW: u64 = 1_792_800_000;

/// A run at `now`.
fn run_archive_at(f: &Fake, dir: &Path, now: u64) -> Result<(), String> {
    let mut said = f.said.borrow_mut();
    let job = provision::Job {
        dir: dir.to_owned(),
        factories: ["acme-web", "acme-site"].map(str::to_owned).into(),
    };
    archive(f, &machine(), &job, now, &mut |line: &str| {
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

/// `tehas history --json`, every line, as factory-api names it.
fn history_cmd() -> String {
    factory_api::factory::shown(&factory_api::history_all())
}

/// `tehas api --json` of a factory, naming `features`.
fn api(features: &[&str]) -> Output {
    api_of(Some(ID), features)
}

/// The same, of a factory whose store has the id `store`.
fn api_of(store: Option<&str>, features: &[&str]) -> Output {
    let api = serde_json::json!({
        "api": 1, "tehas": "v0.21.0", "repo": "acme/web", "features": features, "store": store,
    });
    out(0, &api.to_string(), "")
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

/// `project`'s cursor written by hand, to set where a run starts, with the id
/// of the fakes' store beside it.
fn put_cursor(dir: &Path, project: &str, text: &str) {
    let path = provision::cursor_path(dir, project);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{text}\n")).unwrap();
    std::fs::write(path.with_file_name("store"), format!("{ID}\n")).unwrap();
}

/// The id of the store that the fakes' factory has, and one of another.
const ID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_ID: &str = "fedcba9876543210fedcba9876543210";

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
        "",
        "1-1",
        "1-1-1-1",
        "a-1-1",
        "1--1",
        "0-1-1 ",
        "$(x)",
        "1-1-\n",
        // The start of a first archive is a constant, and no cursor that is
        // read from anywhere.
        FIRST_CURSOR,
    ] {
        let e = provision::Cursor::parse(bad).unwrap_err();
        assert!(e.contains("is not a cursor"), "{bad}: {e}");
    }
    assert_eq!(provision::Cursor::first().to_string(), FIRST_CURSOR);
}

#[test]
fn a_cursor_file_is_the_first_line_of_the_file() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "1731-4-9");
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "1731-5-1");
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
    steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");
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
    steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");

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
    steps(&f, "/var/tmp/industry-archive.exp", "1731-5-1");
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
    for bad in ["garbage", "1-1", FIRST_CURSOR, "a-1-1", "0-1-1; rm -rf /"] {
        let d = dir();
        put_cursor(d.path(), "acme-web", bad);
        let f = Fake::new();
        steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");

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
    steps(&f, "/var/tmp/industry-archive.one", "1-1-1");
    run_archive(&f, d.path()).unwrap();
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.two", "2-1-1");
    run_archive(&f, d.path()).unwrap();

    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "2-1-1");
    let mut left: Vec<String> = std::fs::read_dir(d.path().join("history/acme-web"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    // The cursor, the copies and the store's id, and no staging file or folder left behind.
    assert_eq!(left, ["cursor", "cycles", "store"]);
}

/// The staging file is this process's own, so two runs of one project never
/// write the same temporary name.
#[test]
fn the_cursor_is_staged_under_a_name_of_its_own() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");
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
    steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");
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
        steps_plain(&f, "/var/tmp/industry-archive.exp", bad);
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
    steps(&f, "/var/tmp/industry-archive.abc", "41-2-3");

    run_archive(&f, d.path()).unwrap();

    let calls = f.calls();
    let at = |t: &str| {
        calls
            .iter()
            .filter(|c| Fake::how(c).is_some())
            .position(|c| c.contains(t))
            .unwrap_or_else(|| panic!("no line with {t:?}: {calls:#?}"))
    };
    let export = at("tehas export --json --after '0-1' '/var/tmp/industry-archive.abc'");
    let pull = at("pull: --recursive acme-web/var/tmp/industry-archive.abc/cycles");
    let rm = at("rm -rf -- /var/tmp/industry-archive.abc");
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
    steps(&f, "/var/tmp/industry-archive.exp", "7-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f
        .runs()
        .into_iter()
        .find(|r| words(r).contains("tehas export"))
        .expect("the export ran");
    let said = words(&export);
    assert!(
        said.contains(
            "/home/tehas/tehas/current/bin/tehas export --json --after '0-1' '/var/tmp/industry-archive.exp'"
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
    steps(&f, "/var/tmp/industry-archive.exp", "7-1-1");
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
            GuestPath::new("/var/tmp/industry-archive.exp/cycles").unwrap(),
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
    steps(&f, "/var/tmp/industry-archive.exp", "99-1-1");
    f.port
        .lose_answer(Op::Pull, Times::Always, provision::LostAs::NoAnswer);
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.starts_with("copy the cycles to ") && e.ends_with(": no answer in 25s"),
        "{e}"
    );
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "10-1-1");
    assert!(
        f.removed("/var/tmp/industry-archive.exp"),
        "{:?}",
        f.calls()
    );
}

/// The point of the cursor: a copy that did not arrive must be copied again.
#[test]
fn a_failed_copy_leaves_the_cursor_as_it_was() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "99-1-1");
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
        f.removed("/var/tmp/industry-archive.exp"),
        "the export's directory is taken back: {:?}",
        f.calls()
    );
}

#[test]
fn a_failed_export_leaves_the_cursor_and_removes_its_directory() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "10-1-1");
    let f = Fake::new();
    mktemp_answers(&f, "/var/tmp/industry-archive.exp\n");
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
        f.lines("rm -rf -- /var/tmp/industry-archive.exp").len(),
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
    steps_plain(
        &f,
        "/var/tmp/industry-archive.exp",
        &export_answer("10-1-1"),
    );

    run_archive(&f, d.path()).unwrap();

    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "10-1-1");
    assert!(
        f.said().iter().any(|l| l.contains("the cursor stays")),
        "{:?}",
        f.said()
    );
}

/// The first run of a factory the archive has never seen asks for everything
/// from the start of its history.
#[test]
fn no_cursor_file_sends_the_start_of_the_history() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "1-1-1");
    run_archive(&f, d.path()).unwrap();

    let export = f.lines("tehas export").into_iter().next().unwrap();
    assert!(export.contains("--after '0-1'"), "{export}");
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "1-1-1");
}

#[test]
fn a_second_run_asks_for_only_what_the_cursor_misses() {
    let d = dir();
    put_cursor(d.path(), "acme-web", "20-3-2");
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "35-1-1");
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
            "/var/tmp/industry-archive.abc/../../etc",
            "a path below its own name",
        ),
        ("/tmp/industry-archive.abcdefghij\n", "a name in the memory"),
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
            !f.calls()
                .iter()
                .any(|c| c.contains("rm -rf") && !c.contains("find /var/tmp")),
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
    mktemp_answers(&f, "/var/tmp/industry-archive.AbCdEfGh\n");
    f.as_user_answer(&["bash", "-c"], exported("1-1-1"));
    no_analytics(&f);

    run_archive(&f, d.path()).unwrap();
    assert!(
        f.ran("pull: --recursive acme-web/var/tmp/industry-archive.AbCdEfGh/cycles"),
        "{:?}",
        f.calls()
    );
    assert!(
        f.removed("/var/tmp/industry-archive.AbCdEfGh"),
        "{:?}",
        f.calls()
    );
}

#[test]
fn an_answer_that_is_not_json_stops_the_run_before_the_copy() {
    let d = dir();
    let f = Fake::new();
    steps_plain(
        &f,
        "/var/tmp/industry-archive.exp",
        "tehas: written 3 cycles\n",
    );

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
    steps(&f, "/var/tmp/industry-archive.exp", "8-1-1");
    f.refuse(
        "rm -rf -- /var/tmp/industry-archive.exp",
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
    steps(&f, "/var/tmp/industry-archive.exp", "8-1-1");
    run_archive(&f, d.path()).unwrap();

    // The export is asked for its answer, within a bound of its own;
    // the copy is a copy down, not a run.
    let export = f
        .runs()
        .into_iter()
        .find(|r| words(r).contains("tehas export"))
        .expect("the export ran");
    // Its size grows with the factory: a bound of its own, 64 MiB.
    assert_eq!(export.keep, Keep::UpTo(64 << 20));
    assert_eq!(export.within, Bound::Within(provision::EXPORT_BOUND));
    assert!(f.ran("pull: --recursive"), "{:?}", f.calls());
}

// --- The copy's arrival -----------------------------------------------------

/// What stands under `at`, each name once and sorted: a folder with a `/`, a
/// file with its text, a link with where it leads. The id of the fakes' store
/// ([`ID`]) is left out: each archive that a run went over has it.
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
    all.retain(|line| !line.ends_with(&format!("store = {ID}")));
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
    let tmp = "/var/tmp/industry-archive.exp";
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
        assert!(
            f.removed("/var/tmp/industry-archive.exp"),
            "{:?}",
            f.calls()
        );
    }
    for (what, kind) in [
        (Holds::Link("nowhere".into()), "a link"),
        (Holds::File("x"), "a file"),
    ] {
        let d = dir();
        let f = holding("1-1-1", &[]);
        let cycles = GuestPath::new("/var/tmp/industry-archive.exp/cycles").unwrap();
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
    let cycles = GuestPath::new("/var/tmp/industry-archive.exp/cycles").unwrap();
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
    let cycles = GuestPath::new("/var/tmp/industry-archive.exp/cycles").unwrap();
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
    put_cursor(d.path(), "acme-web", "3-1-1");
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
    let cycles = GuestPath::new("/var/tmp/industry-archive.exp/cycles").unwrap();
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
        // The try is on record, since doctor counts from it.
        assert_eq!(first_try(d.path()), Some(NOW));
        std::fs::remove_dir_all(d.path().join("analytics")).unwrap();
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
        let tmp = "/var/tmp/industry-archive.exp";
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
        assert_eq!(provision::copies(dir, "acme-web").unwrap().len(), 1);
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

#[test]
fn the_analytics_are_fetched_into_the_archive_after_the_export() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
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
        "/home/tehas/tehas/current/bin/tehas analytics copy --to '/var/tmp/industry-archive.exp/analytics.db' --json",
    );
    let pull = at("pull: acme-web/var/tmp/industry-archive.exp/analytics.db");
    let rm = at("rm -rf -- /var/tmp/industry-archive.exp");
    assert!(
        api < export && export < fetch && fetch < pull && pull < rm,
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
    assert_eq!(provision::copy_name("acme-web", NOW), name);
    let copy = provision::copies_dir(d.path()).join(name);
    assert!(copy.is_file(), "the copy is in the archive");
    assert!(
        !provision::copies_dir(d.path())
            .join(format!("{name}.part"))
            .exists(),
        "no partial copy is left"
    );
    let state = provision::read_state(d.path(), "acme-web").unwrap();
    assert_eq!(state.fetched, Some(NOW));
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640, "the folder's group reads it");
    assert!(!f.ran("curl"), "it is sent nowhere: {calls:#?}");
}

#[test]
fn a_factory_without_the_analytics_feature_is_skipped() {
    let d = dir();
    let f = Fake::new();
    steps(&f, "/var/tmp/industry-archive.exp", "5-1-1");
    run_archive(&f, d.path()).unwrap();
    assert!(!f.ran("analytics copy"), "{:?}", f.calls());
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
    assert!(provision::copies(d.path(), "acme-web").unwrap().is_empty());
    assert_eq!(
        provision::read_state(d.path(), "acme-web").unwrap().fetched,
        None
    );
}

/// tehas 1.x's words for `TEHAS_ANALYTICS=off`, from its
/// `console/src/commands.rs`, with exit 78.
const SAYS_OFF: &str =
    "tehas analytics: analytics is off on this host (TEHAS_ANALYTICS=off); nothing is recorded";

/// Two copies of one month, the first of them past the bound at [`NOW`]: a run
/// that brings no new copy deletes neither.
fn two_old_copies(dir: &Path) -> [PathBuf; 2] {
    let at = provision::copies_dir(dir);
    std::fs::create_dir_all(&at).unwrap();
    [53, 52].map(|days| {
        let file = at.join(provision::copy_name("acme-web", NOW - days * DAY));
        std::fs::write(&file, "x").unwrap();
        file
    })
}

/// The runner may keep a line that tehas said before it, too.
#[test]
fn analytics_switched_off_is_not_a_failure() {
    let behind = format!("tehas: TEHAS_ENERGY is no longer read: it left core / {SAYS_OFF}");
    for said in [SAYS_OFF, &behind] {
        let d = dir();
        let old = two_old_copies(d.path());
        let f = Fake::new();
        analytics_steps(&f, "/var/tmp/industry-archive.exp");
        f.containing("tehas analytics copy", out(78, "", said));
        run_archive(&f, d.path()).unwrap();
        assert!(
            !f.ran("analytics.db to /"),
            "nothing is pulled: {:?}",
            f.calls()
        );
        let kept = provision::copies(d.path(), "acme-web").unwrap();
        assert!(kept.iter().map(|(_, file)| file).eq(&old), "{kept:?}");
        assert!(f.said().iter().any(|l| l.contains("off on the factory")));
    }
}

/// 78 is also settings that are missing or malformed: only the words of
/// analytics off skip the copy, and any other 78 fails the run and names
/// both causes.
#[test]
fn another_settings_exit_from_the_copy_fails_the_run() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    f.containing(
        "tehas analytics copy",
        out(78, "", "tehas: TEHAS_REPO: not owner/name"),
    );
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.contains(
            "copy the analytics: exit 78: the machine said \"tehas: TEHAS_REPO: not owner/name\""
        ),
        "{e}"
    );
    assert!(e.contains("analytics are off"), "{e}");
    assert!(e.contains("`tehas analytics` as the factory"), "{e}");
    assert!(
        !f.ran("analytics.db to /"),
        "nothing is pulled: {:?}",
        f.calls()
    );
    assert!(provision::copies(d.path(), "acme-web").unwrap().is_empty());
    assert!(!f.said().iter().any(|l| l.contains("off on the factory")));
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
}

/// No 1.x tehas exits 69 for analytics: it is a failure like any other.
#[test]
fn the_old_exit_for_analytics_off_fails_the_run() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    f.containing("tehas analytics copy", out(69, "", SAYS_OFF));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics: exit 69"), "{e}");
    assert!(provision::copies(d.path(), "acme-web").unwrap().is_empty());
}

/// `upgrade` stops on a fetch that fails, so the run fails; the cycles are
/// copied and the cursor moves all the same.
#[test]
fn a_failed_analytics_export_fails_the_run_after_the_cursor_moves() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    f.containing("tehas analytics copy", out(1, "", "disk full"));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.contains("copy the analytics: exit 1: the machine said \"disk full\""),
        "{e}"
    );
    assert!(
        !f.ran("analytics export"),
        "no old form is asked: {:?}",
        f.calls()
    );
    assert_eq!(cursor_file(d.path(), "acme-web").unwrap(), "5-1-1");
    assert!(
        f.removed("/var/tmp/industry-archive.exp"),
        "{:?}",
        f.calls()
    );
}

/// tehas 1.x answers the old `analytics export` with usage, and industry
/// asks only `analytics copy`: usage from it is a failure, not a way back.
#[test]
fn usage_from_the_copy_fails_the_run_and_asks_no_export() {
    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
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
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    f.containing(&api_cmd(), out(0, "not json", ""));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("tehas api printed no answer"), "{e}");
    assert!(!f.ran("analytics export"), "{:?}", f.calls());
}

#[test]
fn a_failed_analytics_pull_leaves_no_copy() {
    let d = dir();
    let old = two_old_copies(d.path());
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    // The copy of the cycles comes down; the analytics' does not.
    f.refuse_pull(Times::After(1));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(e.contains("copy the analytics"), "{e}");
    let mut left: Vec<_> = std::fs::read_dir(provision::copies_dir(d.path()))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    left.sort();
    assert_eq!(left, old);
    assert_eq!(
        provision::read_state(d.path(), "acme-web").unwrap().fetched,
        None
    );
}

/// A copy whose sync to the disk fails gets no copy's name and deletes none: older
/// ones go only once the new one is safe. One that its owner may not open stands in
/// for the failing sync; root opens it all the same, so root has nothing to show.
#[test]
fn a_copy_that_is_not_synced_gets_no_name() {
    let d = dir();
    let old = two_old_copies(d.path());
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    let file = GuestPath::new("/var/tmp/industry-archive.exp/analytics.db").unwrap();
    let opened = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&opened);
    f.port.lays(&file, move |to| {
        std::fs::write(to, "x").unwrap();
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o000)).unwrap();
        seen.store(std::fs::File::open(to).is_ok(), Ordering::Relaxed);
    });
    let done = run_archive(&f, d.path());
    if opened.load(Ordering::Relaxed) {
        return eprintln!("run as root: nothing to show");
    }
    let e = done.unwrap_err();
    assert!(e.contains("copy the analytics to"), "{e}");
    let left = provision::copies(d.path(), "acme-web").unwrap();
    let left: Vec<_> = left.into_iter().map(|(_, file)| file).collect();
    assert_eq!(left, old);
}

/// The analytics come down as a plain file or not at all, and a waiting copy
/// is one.
#[test]
fn a_copy_of_the_analytics_is_a_plain_file() {
    let d = dir();
    let (_, other) = history_and_other(d.path());
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    let file = GuestPath::new("/var/tmp/industry-archive.exp/analytics.db").unwrap();
    let kept = other.join("kept");
    f.port
        .lays(&file, move |to| lay(to, &Holds::Link(kept.clone())));
    let pending = provision::copies_dir(d.path());
    std::fs::create_dir_all(&pending).unwrap();
    let older = pending.join(provision::copy_name("acme-web", 1_792_000_000));
    lay(&older, &Holds::Link(other.join("kept")));
    let before = tree(&pending);

    let done = run_archive_at(&f, d.path(), NOW);
    let e = done.unwrap_err();
    assert!(e.contains("what arrived is a link, not a file"), "{e}");
    assert_eq!(tree(&pending), before);
    assert_eq!(tree(&other), ["kept = as it was"]);
}

/// What 2.3 left for its post, one copy of `project` fetched at `at`.
fn left_by_2_3(dir: &Path, project: &str, at: u64) -> PathBuf {
    let from = dir.join("analytics/pending");
    std::fs::create_dir_all(&from).unwrap();
    let file = from.join(provision::copy_name(project, at));
    std::fs::write(&file, format!("{project} {at}")).unwrap();
    file
}

/// A good fetch deletes what is past the bound, of a project that is no longer
/// in the settings too, and nothing but a copy by its exact name: no folder, no
/// link, no other file and none in another folder. A copy that is being written
/// is neither deleted nor taken for the last one of its month. The copies of
/// another factory of the settings wait for that one's own run.
#[test]
fn a_good_fetch_deletes_the_copies_past_the_bound_and_nothing_else() {
    let d = dir();
    let at = provision::copies_dir(d.path());
    std::fs::create_dir_all(&at).unwrap();
    // The 1st, the 2nd and the 3rd of September, NOW being the 24th of October.
    let [first, second, third] = [53, 52, 51].map(|days| NOW - days * DAY);
    let put = |name: &str| std::fs::write(at.join(name), name).unwrap();
    for project in ["acme-web", "acme-gone", "acme-site"] {
        put(&provision::copy_name(project, first));
        put(&provision::copy_name(project, second));
    }
    put(&provision::copy_name("acme-web", NOW - DAY));
    // Names a copy has, on things that are none.
    let folder = provision::copy_name("gone-folder", first);
    std::fs::create_dir(at.join(&folder)).unwrap();
    std::fs::write(at.join(&folder).join("kept"), "x").unwrap();
    put(&provision::copy_name("gone-folder", second));
    std::fs::create_dir(at.join(provision::copy_name("gone-folder", third))).unwrap();
    let link = provision::copy_name("gone-link", first);
    std::os::unix::fs::symlink(d.path().join("outside.db"), at.join(link)).unwrap();
    std::fs::write(d.path().join("outside.db"), "x").unwrap();
    put(&provision::copy_name("gone-link", second));
    // Written now, and left by a run that was cut.
    put(&format!("{}.part", provision::copy_name("acme-web", third)));
    let odd = [
        "acme-web-1.db",
        "acme-web-17882208000.db",
        "acme-web-1788220800.db.bak",
        "Acme-1788220800.db",
        "1788220800.db",
        "notes.txt",
    ];
    odd.iter().for_each(|name| put(name));
    let elsewhere = at.join("old");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join(provision::copy_name("acme-web", first)), "x").unwrap();
    let mut left = tree(d.path().join("analytics").as_path());

    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    run_archive(&f, d.path()).unwrap();

    let gone = ["acme-web", "acme-gone"].map(|p| provision::copy_name(p, first));
    left.retain(|line| !gone.iter().any(|g| *line == format!("copies/{g} = {g}")));
    let mut now = tree(d.path().join("analytics").as_path());
    let new = format!("copies/{} = ", provision::copy_name("acme-web", NOW));
    assert!(now.iter().any(|line| line.starts_with(&new)), "{now:#?}");
    now.retain(|line| !line.starts_with(&new) && !line.starts_with("acme-web.json = "));
    assert_eq!(now, left);
    assert!(d.path().join("outside.db").exists());
    for name in gone {
        let said = format!("analytics: deleted {name}: ");
        assert!(f.said().iter().any(|l| l.starts_with(&said)), "{name}");
    }
}

/// A run that moved copies which waited for a post deletes none, so that their
/// reader finds each of them: the bound begins with that factory's next run.
#[test]
fn the_run_that_moves_the_waiting_copies_deletes_none() {
    let d = dir();
    let [first, second] = [NOW - 53 * DAY, NOW - 52 * DAY];
    left_by_2_3(d.path(), "acme-web", first);
    left_by_2_3(d.path(), "acme-web", second);
    let times = || -> Vec<u64> {
        let kept = provision::copies(d.path(), "acme-web").unwrap();
        kept.iter().map(|(t, _)| *t).collect()
    };
    let run = |now| {
        let f = Fake::new();
        analytics_steps(&f, "/var/tmp/industry-archive.exp");
        run_archive_at(&f, d.path(), now).unwrap();
    };
    run(NOW);
    assert_eq!(times(), [first, second, NOW], "each one is there");
    run(NOW + DAY);
    assert_eq!(times(), [second, NOW, NOW + DAY], "the bound holds");
}

/// The copies that waited for a project which is no longer in the settings stay
/// where they are, and each run names their folder, once. Those of a factory of
/// the settings wait for its own run and are not named.
#[test]
fn a_run_names_the_folder_of_the_copies_that_no_factory_moves() {
    let d = dir();
    let left = [
        left_by_2_3(d.path(), "acme-gone", NOW - 53 * DAY),
        left_by_2_3(d.path(), "acme-gone", NOW - 52 * DAY),
        left_by_2_3(d.path(), "acme-old", NOW - DAY),
    ];
    left_by_2_3(d.path(), "acme-site", NOW - DAY);
    let from = d.path().join("analytics/pending");
    let line = format!("no longer in the settings stay in {}: 3", from.display());
    for now in [NOW, NOW + DAY] {
        let f = Fake::new();
        analytics_steps(&f, "/var/tmp/industry-archive.exp");
        run_archive_at(&f, d.path(), now).unwrap();
        let said = f.said();
        let named = said.iter().filter(|l| l.ends_with(&line)).count();
        assert_eq!(named, 1, "{said:#?}");
        assert!(left.iter().all(|file| file.exists()));
    }
}

/// A factory that is refused for its own files is still one of the settings, so
/// no other factory's run holds its copies to the bound.
#[test]
fn the_job_knows_the_factories_of_the_settings_with_the_refused_ones() {
    let d = dir();
    let mut s = crate::common::loaded();
    s.archive = Some(settings::view::ArchiveSection {
        dir: d.path().to_owned(),
    });
    s.refused = [("acme-refused".to_owned(), Vec::new())].into();
    let job = provision::Job::new(&s).unwrap().unwrap();
    assert!(job.factories.contains("acme-refused"));
    assert!(!s.factories.is_empty() && s.factories.keys().all(|f| job.factories.contains(f)));
    assert_eq!(job.factories.len(), s.factories.len() + 1);
}

/// A copy whose name is taken, as after a clock that went back, gets the name
/// of the next second: a copy with its name is never changed.
#[test]
fn a_new_copy_is_written_over_none() {
    let d = dir();
    let at = provision::copies_dir(d.path());
    std::fs::create_dir_all(&at).unwrap();
    let taken = at.join(provision::copy_name("acme-web", NOW));
    std::fs::write(&taken, "kept").unwrap();
    let f = Fake::new();
    analytics_steps(&f, "/var/tmp/industry-archive.exp");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "kept");
    let kept = provision::copies(d.path(), "acme-web").unwrap();
    let times: Vec<u64> = kept.iter().map(|(t, _)| *t).collect();
    assert_eq!(times, [NOW, NOW + 1]);
}

/// What waited for a post that no longer comes is kept, as it was, beside the
/// new copies: also when this run's own copy fails.
#[test]
fn the_copies_that_waited_for_a_post_are_kept() {
    let d = dir();
    let old = [NOW - 9 * DAY, NOW - DAY];
    for t in old {
        left_by_2_3(d.path(), "acme-web", t);
    }
    let f = Fake::new();
    mktemp_answers(&f, "");
    run_archive(&f, d.path()).unwrap_err();
    let kept = provision::copies(d.path(), "acme-web").unwrap();
    assert_eq!(kept.len(), 2);
    for ((t, file), was) in kept.iter().zip(old) {
        assert_eq!(*t, was);
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            format!("acme-web {was}")
        );
    }
    assert!(!d.path().join("analytics/pending").exists());
    assert!(
        f.said()
            .iter()
            .any(|l| l.ends_with("copies from before: 2")),
        "{:?}",
        f.said()
    );
}

/// A waiting copy whose name is taken moves under the next second that is free,
/// so none is dropped and none written over. Nothing but a copy of this project
/// moves.
#[test]
fn a_waiting_copy_whose_name_is_taken_moves_beside_the_one_that_is_there() {
    let d = dir();
    let at = 1_792_000_000;
    let twin = left_by_2_3(d.path(), "acme-web", at);
    left_by_2_3(d.path(), "acme-web", at + 1);
    let other = left_by_2_3(d.path(), "acme-site", at);
    let kept = provision::copies_dir(d.path()).join("acme-web-1792000000.db");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, "kept").unwrap();
    let from = d.path().join("analytics/pending");
    let junk = [
        "acme-web-123.db",
        "acme-web-1792000000.db.part",
        "acme-web-web-1792000000.db",
        "notes.txt",
    ];
    for j in junk {
        std::fs::write(from.join(j), b"x").unwrap();
    }
    std::os::unix::fs::symlink("notes.txt", from.join("acme-web-1792000009.db")).unwrap();
    let keep = |project| provision::keep_waiting(d.path(), project, &mut |l: &str| panic!("{l}"));
    assert_eq!(keep("acme-web"), Ok(2));
    let held: Vec<(u64, String)> = provision::copies(d.path(), "acme-web")
        .unwrap()
        .into_iter()
        .map(|(t, file)| (t, std::fs::read_to_string(file).unwrap()))
        .collect();
    let of = |t: u64| format!("acme-web {t}");
    assert_eq!(
        held,
        [
            (at, "kept".to_owned()),
            (at + 1, of(at)),
            (at + 2, of(at + 1))
        ]
    );
    assert!(!twin.exists() && other.exists());
    for j in junk {
        assert!(from.join(j).exists(), "{j}");
    }
    assert_eq!(keep("acme-site"), Ok(1));
    assert_eq!(keep("acme-api"), Ok(0));
}

/// The state 2.3 wrote, with the refusal of a post in it, still reads.
#[test]
fn a_state_with_a_refusal_of_2_3_reads() {
    let d = dir();
    let at = provision::state_path(d.path(), "acme-web");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(
        &at,
        r#"{"fetched":5,"refused":{"file":"a","reason":"422"},"archived":7}"#,
    )
    .unwrap();
    let state = provision::read_state(d.path(), "acme-web").unwrap();
    assert_eq!((state.fetched, state.archived), (Some(5), Some(7)));
}

#[test]
fn a_copys_name_is_the_project_and_ten_digits() {
    assert_eq!(
        provision::copy_name("acme-web", 5),
        "acme-web-0000000005.db"
    );
    assert_eq!(
        provision::copy_at("acme-web", "acme-web-0000000005.db"),
        Some(5)
    );
    assert_eq!(provision::copy_at("acme", "acme-web-0000000005.db"), None);
    assert_eq!(provision::copy_at("acme-web", "acme-web-5.db"), None);
    assert_eq!(
        provision::copy_at("acme-web", "acme-web-000000000x.db"),
        None
    );
}

// --- What status says of it ------------------------------------------------

const DAY: u64 = 24 * 60 * 60;

#[test]
fn status_says_nothing_while_the_last_copy_is_fresh() {
    use provision::note;
    assert_eq!(note(None, NOW), None, "never copied");
    assert_eq!(note(Some(NOW - DAY), NOW), None);
    assert_eq!(note(Some(NOW + DAY), NOW), None, "a clock that went back");
}

#[test]
fn status_shows_a_copy_older_than_seven_days() {
    assert_eq!(
        provision::note(Some(NOW - 8 * DAY), NOW).unwrap(),
        "analytics: last copied 8 days ago"
    );
    assert_eq!(provision::note(Some(NOW - 7 * DAY), NOW), None);
}

/// A factory's store of history lines: each its seconds, its issue and its
/// place, as its cursor has them.
type Line = (u64, u64, u64);

fn named((seconds, issue, place): Line) -> String {
    format!("{seconds}-{issue}-{place}")
}

/// Whether tehas lists `line` after `cursor`, as `Cursor` of its
/// `console/src/history.rs` compares them: by the third number alone, and
/// where there is none by the seconds and then the issue. None for a cursor
/// it exits 64 on.
fn listed(cursor: &str, line: Line) -> Option<bool> {
    let number = |s: &str, most: usize| {
        let digits = s.len() <= most && s.bytes().all(|b| b.is_ascii_digit());
        (digits && !s.starts_with('0')).then(|| s.parse::<u64>().ok())?
    };
    let parts: Vec<&str> = cursor.split('-').collect();
    let (seconds, issue, place) = match parts[..] {
        [s, i] => (s, i, None),
        [s, i, p] => (s, i, Some(number(p, 15)?)),
        _ => return None,
    };
    if seconds.len() > 10 || !seconds.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (seconds, issue) = (seconds.parse::<u64>().ok()?, number(issue, 9)?);
    Some(match place {
        Some(place) => line.2 > place,
        None => (line.0, line.1) > (seconds, issue),
    })
}

/// The export's directory of every run of [`factory`].
const TMP: &str = "/var/tmp/industry-archive.exp";

/// What `df -Pk` prints of a file system with `free` bytes left.
fn df(free: u64) -> Output {
    let text = format!(
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
         /dev/sda2 104857600 1 {} 1% /\n",
        free / 1024
    );
    out(0, &text, "")
}

const GIB: u64 = 1 << 30;

/// What the host is asked of the archive's disk.
const HOST_DF: &str = "df -Pk -- /";

/// What a machine says of the size of a folder: as it lies on its disk, and by
/// what its files hold.
fn sizes(lies: u64, holds: u64) -> Output {
    let text = format!("{}\t/x\n{}\t/x\n", lies / 1024, holds / 1024);
    out(0, &text, "")
}

/// Whether a line that was said has `text` in it.
fn says(f: &Fake, text: &str) -> bool {
    f.said().iter().any(|l| l.contains(text))
}

/// The folder an export wrote its cycles to, and their names.
type Export = (String, Vec<String>);

/// A factory that holds `store` and answers `tehas history` and `tehas
/// export` from it as tehas does. A cycle it exports is a folder with one
/// file, which holds `text`.
fn factory(store: &[Line], text: &'static str) -> Fake {
    let f = Fake::new();
    steps(&f, TMP, "9-9-9");
    f.containing("df -Pk -- /var", df(100 * GIB));
    let lines = store.to_vec();
    let exports: Arc<Mutex<Vec<Export>>> = Arc::default();
    let wrote = Arc::clone(&exports);
    f.port.guest(move |_, run, _, files| {
        let words = words(run);
        let after = |cursor: &str| -> Option<Vec<Line>> {
            let mut of = Vec::new();
            for line in &lines {
                if listed(cursor, *line)? {
                    of.push(*line);
                }
            }
            Some(of)
        };
        let answer = |of: &[Line], next: Option<String>| {
            let runs: Vec<_> = of
                .iter()
                .map(|l| {
                    serde_json::json!({
                        "cursor": named(*l), "kind": "work", "issue": l.1, "outcome": "merged",
                    })
                })
                .collect();
            let next = of.last().map(|l| named(*l)).or(next);
            Some(Ran {
                ended: Ended::Exit(0),
                stdout: serde_json::json!({"api": 1, "version": 1, "runs": runs, "next": next})
                    .to_string()
                    .into_bytes(),
                said: String::new(),
            })
        };
        if words.ends_with(&history_cmd()) {
            return answer(&lines, None);
        }
        let asked = export_args(&words)?.strip_prefix("--json --after ");
        let (cursor, to) = asked.unwrap().split_once(' ').unwrap();
        let (cursor, to) = (cursor.trim_matches('\''), to.trim_matches('\''));
        let Some(of) = after(cursor) else {
            return Some(Ran {
                ended: Ended::Exit(64),
                stdout: Vec::new(),
                said: "usage: tehas export [--json] --after CURSOR <dir>".to_owned(),
            });
        };
        let cycles = format!("{to}/cycles");
        let names: Vec<String> = of.iter().map(|l| named(*l)).collect();
        for at in names.iter().map(|n| format!("{cycles}/{n}")) {
            files.insert(GuestPath::new(&at).unwrap(), Vec::new());
        }
        files.insert(GuestPath::new(&cycles).unwrap(), Vec::new());
        wrote.lock().unwrap().push((cycles, names));
        answer(&of, Some(cursor.to_owned()))
    });
    let one = move |to: &Path| {
        lay(to, &Holds::Folder);
        lay(&to.join("log"), &Holds::File(text));
    };
    for top in [TMP.to_owned(), format!("{TMP}/first")] {
        let cycles = format!("{top}/cycles");
        for line in store {
            let at = GuestPath::new(&format!("{cycles}/{}", named(*line))).unwrap();
            f.port.lays(&at, one);
        }
        let exports = Arc::clone(&exports);
        f.port
            .lays(&GuestPath::new(&cycles.clone()).unwrap(), move |to| {
                lay(to, &Holds::Folder);
                for (_, names) in exports
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(at, _)| *at == cycles)
                {
                    for name in names {
                        one(&to.join(name));
                    }
                }
            });
    }
    f
}

/// What the archive of acme-web in `d` holds, each cycle by its file.
fn kept(d: &Path) -> Vec<String> {
    tree(&provision::history_dir(d, "acme-web"))
        .into_iter()
        .filter(|l| !l.ends_with('/') && !l.starts_with("store = "))
        .collect()
}

/// A history of three lines. The second ended before the first in time, as a
/// line written late does.
const STORE: [Line; 3] = [
    (1_760_700_060, 12, 1),
    (1_760_700_000, 9, 2),
    (1_760_700_300, 7, 3),
];

/// The archive an earlier release made of [`STORE`]: all but the first cycle.
fn archived_without_the_first(d: &Path) {
    put_cursor(d, "acme-web", "1760700300-7-3");
    for line in &STORE[1..] {
        let at = provision::cycles_dir(d, "acme-web").join(named(*line));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("log"), "as it was").unwrap();
    }
}

const REPAIRED: [&str; 4] = [
    "cursor = 1760700300-7-3",
    "cycles/1760700000-9-2/log = as it was",
    "cycles/1760700060-12-1/log = today's",
    "cycles/1760700300-7-3/log = as it was",
];

/// The law the cure rests on, by the comparison tehas makes: the start of a
/// first archive leaves out no line, and a cursor of three numbers always
/// leaves out one.
#[test]
fn every_line_of_a_store_comes_after_the_start() {
    for line in [(1, 1, 1), (1_760_700_000, 1, 1), (9_999_999_999, 999, 7)] {
        assert_eq!(listed(FIRST_CURSOR, line), Some(true), "{line:?}");
    }
    assert_eq!(listed("0-1-1", (1_760_700_000, 12, 1)), Some(false));
    assert_eq!(listed("0-1-0", (1_760_700_000, 12, 1)), None);
}

#[test]
fn the_first_archive_of_one_cycle_holds_it() {
    let d = dir();
    let f = factory(&STORE[..1], "today's");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(
        kept(d.path()),
        [
            "cursor = 1760700060-12-1",
            "cycles/1760700060-12-1/log = today's"
        ]
    );
}

/// The first archive of several cycles holds each of them, and the next one
/// copies nothing: no cycle twice, and one export for each run.
#[test]
fn the_first_archive_of_several_cycles_holds_them_all_and_the_next_copies_none() {
    let d = dir();
    let f = factory(&STORE, "today's");
    run_archive(&f, d.path()).unwrap();
    let all = [
        "cursor = 1760700300-7-3",
        "cycles/1760700000-9-2/log = today's",
        "cycles/1760700060-12-1/log = today's",
        "cycles/1760700300-7-3/log = today's",
    ];
    assert_eq!(kept(d.path()), all);

    let f = factory(&STORE, "copied again");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), all);
    assert_eq!(f.said().last().unwrap(), "nothing new; the cursor stays");
    assert_eq!(f.exports().len(), 1, "{:?}", f.calls());
}

/// tehas gives back the cursor it was asked from, which is the start: that is
/// no cursor to keep, and the first cycle comes once there is one.
#[test]
fn an_empty_store_leaves_no_cursor_and_its_first_cycle_comes_later() {
    let d = dir();
    let f = factory(&[], "today's");
    run_archive(&f, d.path()).unwrap();
    assert!(kept(d.path()).is_empty(), "{:?}", kept(d.path()));
    assert_eq!(f.said().last().unwrap(), "nothing new; the cursor stays");

    run_archive(&factory(&STORE[..1], "today's"), d.path()).unwrap();
    assert_eq!(kept(d.path()).len(), 2, "{:?}", kept(d.path()));
}

/// An archive that lacks the first cycle gets that one and no other, its
/// cursor and its copies as they were, and the run after asks for nothing.
#[test]
fn an_archive_that_lacks_the_first_cycle_gets_it_once() {
    let d = dir();
    archived_without_the_first(d.path());
    let f = factory(&STORE, "today's");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), REPAIRED);
    assert!(f.removed(TMP), "{:?}", f.calls());

    let f = factory(&STORE, "copied again");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), REPAIRED);
    assert_eq!(f.exports().len(), 1, "{:?}", f.calls());
}

/// Both exports are given the time a long history takes, and are ended in the
/// machine before the host stops waiting, so none writes on there. Each has a
/// folder of its own.
#[test]
fn each_export_has_its_bound_its_limit_and_its_folder() {
    let d = dir();
    archived_without_the_first(d.path());
    let f = factory(&STORE, "today's");
    run_archive(&f, d.path()).unwrap();
    let exports = f.exports();
    let to: Vec<_> = exports.iter().filter_map(|r| written(&words(r))).collect();
    assert_eq!(to, [format!("{TMP}/cycles"), format!("{TMP}/first/cycles")]);
    assert_eq!(provision::EXPORT_BOUND, Duration::from_secs(2 * 60 * 60));
    for run in exports {
        assert_eq!(run.within, Bound::Within(provision::EXPORT_BOUND));
        assert_eq!(run.guest_limit, Some(Duration::from_secs(7110)));
    }
}

/// Answers of `df` that say nothing of the room, which no reader takes for
/// plenty: failing, printing nothing, and printing something odd.
fn no_room_told() -> [Output; 4] {
    [
        out(1, "", "Input/output error"),
        out(0, "", ""),
        out(0, "- - -\n- - - - - /\n", ""),
        out(0, "Filesystem\n/dev/x 9 1 -8 1% /\n", ""),
    ]
}

/// One more export of the whole history is begun only where 10 GiB are free,
/// and not where the room is not known. The run goes on either way.
#[test]
fn the_first_cycle_is_fetched_only_where_there_is_room() {
    let short = df(10 * GIB - 1024);
    let mut cases = vec![(df(10 * GIB), true), (df(15 * GIB), true), (short, false)];
    cases.extend(no_room_told().map(|o| (o, false)));
    for (answer, fetched) in cases {
        let d = dir();
        archived_without_the_first(d.path());
        let before = kept(d.path());
        let f = factory(&STORE, "today's");
        f.containing("df -Pk -- /var", answer.clone());
        run_archive(&f, d.path()).unwrap();
        assert_eq!(kept(d.path()) == before, !fetched, "{answer:?}");
        assert_eq!(f.exports().len(), 1 + usize::from(fetched), "{answer:?}");
        assert_eq!(says(&f, "the next archive tries again"), !fetched);
        assert!(f.removed(TMP), "{answer:?}");
    }
}

/// A first archive and a daily one ask for no room beforehand: a small export
/// goes through however little is free.
#[test]
fn no_export_of_new_cycles_is_refused_beforehand() {
    let d = dir();
    for store in [&STORE[..1], &STORE[..]] {
        let f = factory(store, "today's");
        f.containing("df -Pk -- /var", df(0));
        run_archive(&f, d.path()).unwrap();
        assert!(!f.ran("df -Pk -- /var"), "{:?}", f.calls());
    }
    assert_eq!(kept(d.path()).len(), 4, "{:?}", kept(d.path()));
}

/// What the watch over every run's export is called with ([`TMP`]).
const WATCHED: &str = " watch /var/tmp/industry-archive.exp ";

/// An export that the watch ended, for room or because the room could not be
/// measured, fails with the watch's words, also where tehas had a word of its
/// own before; its directory goes and the cursor stays.
#[test]
fn an_export_the_watch_ended_leaves_the_archive_as_it_was() {
    for (code, words) in [
        (108, "directory held 812 MiB, and 10200 MiB were free"),
        (109, "the free room of /var/tmp/x could not be measured"),
    ] {
        let d = dir();
        run_archive(&factory(&STORE[..1], "today's"), d.path()).unwrap();
        let before = kept(d.path());
        let f = Fake::new();
        steps(&f, TMP, "9-9-9");
        let own = "tehas export: the site cannot be reached: the store alone is printed.";
        f.containing(WATCHED, out(code, &format!("{{\"half\":\n{words}\n"), own));
        let e = run_archive(&f, d.path()).unwrap_err();
        for part in ["export the cycles: ended", words] {
            assert!(e.contains(part), "{e}");
        }
        // Only an upgrade is told how to go on without an archive.
        assert!(!e.contains("[archive]") && !e.contains("half\""), "{e}");
        assert_eq!(kept(d.path()), before);
        assert!(f.removed(TMP), "{:?}", f.calls());
        assert!(!f.ran("pull: "), "{:?}", f.calls());
    }
}

/// A room the watch could not read is said once, and any other word of an
/// export that did well is not.
#[test]
fn a_room_the_watch_could_not_read_is_said() {
    for (word, told) in [
        (
            "the free room was not read each time while the export ran",
            true,
        ),
        ("a word of tehas's own", false),
    ] {
        let d = dir();
        let f = Fake::new();
        steps(&f, TMP, "9-9-9");
        let mut answer = exported("9-9-9");
        if told {
            answer
                .stdout
                .extend_from_slice(format!("\n{word}\n").as_bytes());
        }
        answer.stderr = "a word of tehas's own".to_owned();
        f.containing(WATCHED, answer);
        run_archive(&f, d.path()).unwrap();
        assert_eq!(says(&f, word), told, "{:?}", f.said());
    }
}

/// The watch looks at the run's own directory, which is there from the start,
/// and never at the one the second export makes itself.
#[test]
fn both_exports_are_watched_at_the_run_s_directory() {
    let d = dir();
    archived_without_the_first(d.path());
    let f = factory(&STORE, "today's");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(f.exports().len(), 2);
    for run in f.exports() {
        let words = words(&run);
        assert!(
            words.contains(&format!(" watch {TMP} . /home/tehas")),
            "{words}"
        );
    }
}

/// Each export says before it that it runs, and for how long it may.
#[test]
fn each_export_is_said_before_it_runs() {
    let d = dir();
    archived_without_the_first(d.path());
    let f = factory(&STORE, "today's");
    run_archive(&f, d.path()).unwrap();
    let line = "export the cycles on the machine; this may take up to 2 hours";
    let said = f.said();
    assert_eq!(said.iter().filter(|l| *l == line).count(), 2, "{said:?}");
    assert_eq!(said[0], line);
}

/// What cut runs left goes first, by the exact shape of the name, the owner
/// and an age past the export's bound. `find` says what goes, on the terminal,
/// and a failure of it stops nothing.
#[test]
fn what_cut_runs_left_on_the_machine_is_removed() {
    for (status, stderr) in [(0, ""), (1, "find: Permission denied")] {
        let d = dir();
        let f = factory(&STORE, "today's");
        f.containing("find /var/tmp", out(status, "", stderr));
        run_archive(&f, d.path()).unwrap();
        assert_eq!(kept(d.path()).len(), 4);
        assert_eq!(says(&f, "Permission denied"), status != 0);
        let runs: Vec<String> = f.runs().iter().map(words).collect();
        let at = |text: &str| runs.iter().position(|l| l.contains(text)).unwrap();
        assert!(at("find /var/tmp") < at("mktemp -d"));
        assert!(
            runs[at("find /var/tmp")].ends_with(
                "find /var/tmp /tmp -mindepth 1 -maxdepth 1 -regextype posix-extended -type d \
                 -user 1000 -regex (/var)?/tmp/industry-archive\\.[A-Za-z0-9]{10} -mmin +120 \
                 -printf remove %p, left by a run that was cut\\n -exec rm -rf -- {} +"
            ),
            "{runs:?}"
        );
        assert_eq!(f.runs()[at("find /var/tmp")].keep, Keep::Stream);
    }
}

/// A file or a link at the first cycle's name is no copy of it: it stays, and
/// the run says that it is in the way.
#[test]
fn what_is_no_folder_at_the_first_cycle_s_name_is_not_its_copy() {
    for (what, kind) in [
        (Holds::File("not a copy"), "a file"),
        (Holds::Link("nowhere".into()), "a link"),
    ] {
        let d = dir();
        archived_without_the_first(d.path());
        lay(
            &provision::cycles_dir(d.path(), "acme-web").join(named(STORE[0])),
            &what,
        );
        let before = kept(d.path());
        let f = factory(&STORE, "today's");
        run_archive(&f, d.path()).unwrap();
        assert_eq!(kept(d.path()), before);
        let said = format!("{}\" is {kind}, where a folder", named(STORE[0]));
        assert!(f.said().iter().any(|l| l.contains(&said)), "{:?}", f.said());
    }
}

/// The first cycle and the new ones come in one run, and the cursor is the
/// newest one's.
#[test]
fn the_first_cycle_comes_beside_the_new_ones() {
    let d = dir();
    archived_without_the_first(d.path());
    let mut store = STORE.to_vec();
    store.push((1_760_700_400, 12, 4));
    run_archive(&factory(&store, "today's"), d.path()).unwrap();
    let mut all = REPAIRED.map(str::to_owned).to_vec();
    all[0] = "cursor = 1760700400-12-4".to_owned();
    all.push("cycles/1760700400-12-4/log = today's".to_owned());
    assert_eq!(kept(d.path()), all);
}

/// A first cycle that the factory trimmed is said, and nothing is exported
/// for it.
#[test]
fn a_first_cycle_that_the_factory_no_longer_holds_is_said() {
    let d = dir();
    archived_without_the_first(d.path());
    let before = kept(d.path());
    let f = factory(&STORE[1..], "today's");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), before);
    assert!(
        f.said().iter().any(|l| l.ends_with("no longer holds it")),
        "{:?}",
        f.said()
    );
    assert_eq!(f.exports().len(), 1, "{:?}", f.calls());
}

/// A first cycle that does not come is said, never the run's failure, so it
/// stops no upgrade: the new cycles and the cursor are kept, and the next run
/// fetches it.
#[test]
fn a_first_cycle_that_does_not_come_is_said_and_tried_again() {
    let d = dir();
    archived_without_the_first(d.path());
    let f = factory(&STORE, "today's");
    f.port.guest(|_, run, _, _| {
        words(run).ends_with(&history_cmd()).then(|| Ran {
            ended: Ended::Exit(1),
            stdout: Vec::new(),
            said: "ERROR: the state store is busy".to_owned(),
        })
    });
    let before = kept(d.path());
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), before);
    assert!(
        f.said()
            .iter()
            .any(|l| l.contains("could not be compared") && l.contains("store is busy")),
        "{:?}",
        f.said()
    );

    assert!(says(&f, "the next archive tries again"), "{:?}", f.said());

    run_archive(&factory(&STORE, "today's"), d.path()).unwrap();
    assert_eq!(kept(d.path()), REPAIRED);
}

/// A store laid after [`STORE`] was archived: its places begin at 1 again.
const LATER: [Line; 5] = [
    (1_760_800_000, 3, 1),
    (1_760_800_100, 4, 2),
    (1_760_800_200, 3, 3),
    (1_760_800_300, 5, 4),
    (1_760_800_400, 6, 5),
];

/// The factory that holds `store`, whose id tehas gives as `id`.
fn factory_of(id: Option<&str>, store: &[Line], text: &'static str) -> Fake {
    let f = factory(store, text);
    f.containing(&api_cmd(), api_of(id, &["status"]));
    f
}

/// The archive of a factory with [`STORE`], as an earlier release left it where
/// `with_id` is false. What it holds, by its files.
fn old_archive(d: &Path, with_id: bool) -> Vec<String> {
    run_archive(&factory(&STORE, "of the old store"), d).unwrap();
    if !with_id {
        std::fs::remove_file(store_file(d)).unwrap();
    }
    all_of(&provision::history_dir(d, "acme-web"))
}

fn store_file(d: &Path) -> PathBuf {
    provision::history_dir(d, "acme-web").join("store")
}

fn all_of(at: &Path) -> Vec<String> {
    tree(at).into_iter().filter(|l| !l.ends_with('/')).collect()
}

/// What an archive of `store` alone holds, by its files.
fn archive_of(store: &[Line], text: &str) -> Vec<String> {
    let mut all: Vec<String> = store
        .iter()
        .map(|l| format!("cycles/{}/log = {text}", named(*l)))
        .collect();
    all.extend(store.last().map(|l| format!("cursor = {}", named(*l))));
    all.sort();
    all
}

const ASIDE: &str = "history/acme-web.until-1760700300-7-3";

/// A factory made again under its name, whether its store is empty, shorter
/// than the old one, as long or longer, and whether either id is known: the old
/// history stands beside as it was, and the new one is copied whole by one
/// export from the start.
#[test]
fn another_store_is_archived_whole_and_the_old_archive_kept() {
    for ends in [0, 1, 3, 4, 5] {
        for (on_record, now) in [
            (true, Some(OTHER_ID)),
            (false, Some(OTHER_ID)),
            (true, None),
            (false, None),
        ] {
            let case = format!("{ends} lines, {on_record}, {now:?}");
            let d = dir();
            let old = old_archive(d.path(), on_record);
            let f = factory_of(now, &LATER[..ends], "of the new store");
            run_archive(&f, d.path()).unwrap();
            let aside = d.path().join(ASIDE);
            assert_eq!(all_of(&aside), old, "{case}");
            assert_eq!(aside.join("store").exists(), on_record, "{case}");
            let mut new = kept(d.path());
            new.sort();
            assert_eq!(
                new,
                archive_of(&LATER[..ends], "of the new store"),
                "{case}"
            );
            assert!(says(&f, ASIDE), "{case}: {:?}", f.said());
            assert_eq!(f.exports().len(), 1, "{case}");
            assert!(words(&f.exports()[0]).contains("--after '0-1' "), "{case}");
            let id = std::fs::read_to_string(store_file(d.path())).ok();
            assert_eq!(id, now.map(|id| format!("{id}\n")), "{case}");

            // The run after goes on, and moves nothing.
            let f = factory_of(now, &LATER[..ends], "again");
            run_archive(&f, d.path()).unwrap();
            let mut after = kept(d.path());
            after.sort();
            assert_eq!(after, new, "{case}");
            assert!(!says(&f, ".until-"), "{case}: {:?}", f.said());
        }
    }
}

/// An archive that an earlier release went on with after its factory was made
/// again: the old store's first three places, and the new one's fourth, which
/// is its cursor. The places tell it.
#[test]
fn an_archive_that_mixed_two_stores_is_moved_aside_whole() {
    let d = dir();
    old_archive(d.path(), false);
    let at = provision::cycles_dir(d.path(), "acme-web").join(named(LATER[3]));
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("log"), "of the new store").unwrap();
    std::fs::write(
        provision::cursor_path(d.path(), "acme-web"),
        format!("{}\n", named(LATER[3])),
    )
    .unwrap();
    let mixed = all_of(&provision::history_dir(d.path(), "acme-web"));
    run_archive(&factory_of(Some(OTHER_ID), &LATER, "whole"), d.path()).unwrap();
    let aside = d.path().join("history/acme-web.until-1760800300-5-4");
    assert_eq!(all_of(&aside), mixed);
    let mut new = kept(d.path());
    new.sort();
    assert_eq!(new, archive_of(&LATER, "whole"));
}

/// Lines that the factory cleaned away are no sign of another store, with the
/// id on record or without it.
#[test]
fn a_history_whose_old_lines_were_cleaned_goes_on() {
    let newer = (1_760_700_400, 12, 4);
    for on_record in [true, false] {
        for left in [&[STORE[2], newer][..], &[newer][..]] {
            let d = dir();
            let old = old_archive(d.path(), on_record);
            let f = factory(left, "new");
            run_archive(&f, d.path()).unwrap();
            assert!(!says(&f, ".until-"), "{:?}", f.said());
            assert_eq!(kept(d.path()).len(), archive_of(&STORE, "").len() + 1);
            assert!(kept(d.path()).contains(&old[1]), "{old:?}");
            let id = std::fs::read_to_string(store_file(d.path())).unwrap();
            assert_eq!(id, format!("{ID}\n"));
        }
    }
}

/// A store brought back from an older copy keeps its id. While it is shorter
/// the archive stays as it is and says so; once it gives a place out again, the
/// archive is moved aside and the store copied whole.
#[test]
fn a_store_from_an_older_copy_loses_nothing() {
    let d = dir();
    let old = old_archive(d.path(), true);
    let f = factory(&STORE[..2], "again");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(all_of(&provision::history_dir(d.path(), "acme-web")), old);
    assert!(
        says(&f, "ends before the archive's cursor"),
        "{:?}",
        f.said()
    );

    let store = [STORE[0], STORE[1], LATER[2]];
    run_archive(&factory(&store, "again"), d.path()).unwrap();
    assert_eq!(all_of(&d.path().join(ASIDE)), old);
    let mut new = kept(d.path());
    new.sort();
    assert_eq!(new, archive_of(&store, "again"));
}

/// A history that does not answer, or whose answer is cut, stops only an
/// archive that nothing else can judge, and changes nothing there. Two ids that
/// differ need no history, and two that are the same go on from the cursor.
#[test]
fn a_history_that_cannot_be_read_stops_only_what_no_id_can_tell() {
    for bad in [
        out(1, "", "ERROR: the state store is busy"),
        out(0, r#"{"api":1,"runs":[{"cur"#, ""),
    ] {
        let refuse = |f: &Fake| {
            let bad = bad.clone();
            f.port.guest(move |_, run, _, _| {
                words(run).ends_with(&history_cmd()).then(|| Ran {
                    ended: Ended::Exit(bad.status.unwrap()),
                    stdout: bad.stdout.clone(),
                    said: bad.stderr.clone(),
                })
            });
        };
        for (on_record, now) in [(false, Some(ID)), (true, None), (false, None)] {
            let d = dir();
            let old = old_archive(d.path(), on_record);
            let f = factory_of(now, &LATER, "new");
            refuse(&f);
            let e = run_archive(&f, d.path()).unwrap_err();
            for part in ["cannot tell whether", "move cycles and cursor out"] {
                assert!(e.contains(part), "{e}");
            }
            assert_eq!(all_of(&provision::history_dir(d.path(), "acme-web")), old);
            assert!(f.exports().is_empty(), "{:?}", f.calls());
            // The way out the words name.
            let home = provision::history_dir(d.path(), "acme-web");
            for name in ["cycles", "cursor"] {
                std::fs::rename(home.join(name), d.path().join(name)).unwrap();
            }
            run_archive(&f, d.path()).unwrap();
            assert_eq!(kept(d.path()).len(), LATER.len() + 1);
        }
        let d = dir();
        old_archive(d.path(), true);
        let f = factory_of(Some(OTHER_ID), &LATER, "new");
        refuse(&f);
        run_archive(&f, d.path()).unwrap();
        assert!(d.path().join(ASIDE).is_dir());
        assert_eq!(kept(d.path()).len(), LATER.len() + 1);

        let d = dir();
        old_archive(d.path(), true);
        let mut store = STORE.to_vec();
        store.push((1_760_700_400, 12, 4));
        let f = factory(&store, "new");
        refuse(&f);
        run_archive(&f, d.path()).unwrap();
        assert!(says(&f, "could not be compared"), "{:?}", f.said());
        assert_eq!(kept(d.path()).len(), store.len() + 1);
    }
}

/// A run cut in its move aside: the next one ends the move before it looks at
/// anything, and copies the new store whole.
#[test]
fn a_move_aside_that_was_cut_is_ended_by_the_next_run() {
    let d = dir();
    let old = old_archive(d.path(), true);
    let home = provision::history_dir(d.path(), "acme-web");
    let aside = d.path().join(ASIDE);
    std::fs::write(home.join("moving"), "acme-web.until-1760700300-7-3\n").unwrap();
    std::fs::create_dir(&aside).unwrap();
    std::fs::rename(home.join("cycles"), aside.join("cycles")).unwrap();
    let f = factory_of(Some(OTHER_ID), &LATER, "new");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(all_of(&aside), old);
    assert_eq!(kept(d.path()).len(), LATER.len() + 1);
    assert!(!home.join("moving").exists());
    assert!(says(&f, "that was cut is done"), "{:?}", f.said());
}

/// The history is read whole, within a bound of its own, and ended in the
/// machine before it. A first archive needs none.
#[test]
fn the_history_is_read_within_its_bound_and_only_where_there_is_an_archive() {
    let d = dir();
    let f = factory(&STORE, "new");
    run_archive(&f, d.path()).unwrap();
    assert!(!f.ran(&history_cmd()), "{:?}", f.calls());
    let f = factory(&STORE, "new");
    run_archive(&f, d.path()).unwrap();
    let runs = f.runs();
    let read = runs.iter().find(|run| words(run).ends_with(&history_cmd()));
    let read = read.unwrap();
    assert_eq!(read.within, Bound::Within(provision::HISTORY_BOUND));
    assert_eq!(read.guest_limit, Some(Duration::from_secs(210)));
}

/// No copy comes down that would leave the archive's disk under the floor: 10
/// GiB, or half of what is free where that is under 20. The larger of the
/// machine's two sizes counts. The run fails with both sizes, and the archive
/// stays as it was.
#[test]
fn a_copy_the_archive_s_disk_has_no_room_for_is_not_begun() {
    for (lies, holds, free, fits) in [
        (35, 35, 60, true),
        (35, 35, 45, true),
        (35, 35, 44, false),
        (1, 35, 44, false),
        (35, 1, 44, false),
        (4, 4, 8, true),
        (5, 5, 8, false),
        (1, 1, 0, false),
        (0, 0, 0, true),
    ] {
        let case = format!("{lies} {holds} {free}");
        let d = dir();
        run_archive(&factory(&STORE[..1], "old"), d.path()).unwrap();
        let before = kept(d.path());
        let f = factory(&STORE, "new");
        f.containing("du -lsk", sizes(lies * GIB, holds * GIB));
        f.containing(HOST_DF, df(free * GIB));
        f.containing("df -Pk -- /var", df(100 * GIB));
        let done = run_archive(&f, d.path());
        assert_eq!(done.is_ok(), fits, "{case}: {done:?}");
        assert_eq!(f.ran("pull: "), fits, "{case}");
        assert!(f.removed(TMP), "{case}");
        if let Err(e) = done {
            let sizes = format!(
                "takes {} MiB, and {} MiB are free",
                lies.max(holds) << 10,
                free << 10
            );
            for part in ["copy the cycles to", &sizes, "10 GiB are to stay"] {
                assert!(e.contains(part), "{case}: {e}");
            }
            assert_eq!(kept(d.path()), before, "{case}");
        }
    }
}

/// A size or a room that cannot be read refuses the copy too.
#[test]
fn a_copy_whose_room_cannot_be_read_is_not_begun() {
    for (what, answer) in [
        ("du -lsk", out(1, "4\t/x\n", "du: cannot read")),
        ("du -lsk", out(0, "4\t/x\n", "")),
        ("du -lsk", out(0, "", "")),
        (HOST_DF, out(1, "", "df: no such file")),
        (HOST_DF, out(0, "odd", "")),
    ] {
        let d = dir();
        let f = Fake::new();
        steps(&f, TMP, "9-9-9");
        f.containing(what, answer);
        let e = run_archive(&f, d.path()).unwrap_err();
        assert!(
            e.contains("read its size") || e.contains("read the free room"),
            "{e}"
        );
        assert!(!f.ran("pull: ") && f.removed(TMP), "{:?}", f.calls());
        assert_eq!(cursor_file(d.path(), "acme-web"), None);
    }
}

/// The copy of a missing first cycle and that of the analytics are held to the
/// same room as any other.
#[test]
fn every_copy_is_held_to_the_archive_s_room() {
    let d = dir();
    run_archive(&factory(&STORE, "old"), d.path()).unwrap();
    let first = provision::cycles_dir(d.path(), "acme-web").join(named(STORE[0]));
    std::fs::remove_dir_all(&first).unwrap();
    let f = factory(&STORE, "new");
    f.containing(&format!("size {TMP}/first/"), sizes(95 * GIB, 0));
    run_archive(&f, d.path()).unwrap();
    assert!(
        says(&f, "first cycle; the next archive tries again: copy the"),
        "{:?}",
        f.said()
    );
    assert!(says(&f, "it takes 97280 MiB"), "{:?}", f.said());
    assert!(!first.exists());

    let d = dir();
    let f = Fake::new();
    analytics_steps(&f, TMP);
    f.containing(&format!("size {TMP}/analytics.db"), sizes(95 * GIB, 0));
    let e = run_archive(&f, d.path()).unwrap_err();
    assert!(
        e.contains("copy the analytics to") && e.contains("97280 MiB"),
        "{e}"
    );
    assert_eq!(f.lines("pull: ").len(), 1, "{:?}", f.calls());
}

/// The machine's two sizes, by its own du: a file that is packed on the disk
/// counts as what it holds, and one with two names twice.
#[test]
fn the_size_of_a_copy_is_the_larger_of_the_two() {
    let d = dir();
    let f = Fake::new();
    steps(&f, TMP, "9-9-9");
    run_archive(&f, d.path()).unwrap();
    let asked = f
        .runs()
        .into_iter()
        .find(|r| words(r).contains("du -lsk"))
        .unwrap();
    let mut args: Vec<String> = asked.cmd.args().iter().map(|a| (*a).to_string()).collect();
    let at = d.path().join("it's a tree");
    std::fs::create_dir(&at).unwrap();
    std::fs::write(at.join("one"), vec![1; 40 << 10]).unwrap();
    std::fs::hard_link(at.join("one"), at.join("two")).unwrap();
    std::fs::File::create(at.join("packed"))
        .unwrap()
        .set_len(8 << 20)
        .unwrap();
    *args.last_mut().unwrap() = at.display().to_string();
    let from = args.iter().position(|a| a == "sh").map_or(0, |i| i + 1);
    let o = std::process::Command::new("sh")
        .args(&args[from..])
        .output()
        .unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    let kib: Vec<u64> = text
        .lines()
        .map(|l| l.split('\t').next().unwrap().parse().unwrap())
        .collect();
    assert!(kib[0] >= 80 && kib[0] < 8 << 10, "{text}");
    assert!(kib[1] >= (8 << 10) + 80, "{text}");
}

/// A copy that ends on its way, as when others fill the archive's disk while it
/// runs, leaves nothing of what it brought, and the next run brings it whole.
#[test]
fn what_a_copy_that_ended_on_its_way_brought_is_not_kept() {
    let d = dir();
    run_archive(&factory(&STORE[..1], "whole"), d.path()).unwrap();
    let home = provision::history_dir(d.path(), "acme-web");
    let before = tree(&home);
    let f = factory(&STORE, "half");
    f.port
        .lose_answer(Op::Pull, Times::Always, provision::LostAs::Lost);
    run_archive(&f, d.path()).unwrap_err();
    assert!(f.ran("pull: ") && f.removed(TMP), "{:?}", f.calls());
    assert_eq!(tree(&home), before);
    run_archive(&factory(&STORE, "whole"), d.path()).unwrap();
    let mut now = kept(d.path());
    now.sort();
    assert_eq!(now, archive_of(&STORE, "whole"));
}

/// What the last good run kept of itself, for `industry doctor`.
fn last_run(d: &Path) -> (Option<u64>, Vec<String>) {
    let state = provision::read_state(d, "acme-web").unwrap();
    (state.archived, state.left)
}

/// When the first run of a release that keeps it began, by the record.
fn first_try(d: &Path) -> Option<u64> {
    provision::read_state(d, "acme-web").unwrap().tried
}

/// The first try is on record once, before anything can end the run. A later
/// run, good or not, and another store under the name leave its time alone, and
/// what an earlier release kept stays beside it.
#[test]
fn the_first_try_is_kept_once() {
    let d = dir();
    std::fs::create_dir_all(d.path().join("analytics")).unwrap();
    let record = provision::state_path(d.path(), "acme-web");
    std::fs::write(&record, r#"{"fetched":7,"refused":null}"#).unwrap();
    let down = Fake::new();
    down.no_machine();
    run_archive_at(&down, d.path(), NOW).unwrap_err();
    assert_eq!(first_try(d.path()), Some(NOW));
    assert_eq!(last_run(d.path()), (None, Vec::new()));
    let state = provision::read_state(d.path(), "acme-web").unwrap();
    assert_eq!(state.fetched, Some(7));

    run_archive_at(&down, d.path(), NOW + 86_400).unwrap_err();
    assert_eq!(first_try(d.path()), Some(NOW));
    let first = factory_of(Some(ID), &STORE, "old");
    run_archive_at(&first, d.path(), NOW + 90_000).unwrap();
    assert_eq!(first_try(d.path()), Some(NOW));
    assert_eq!(last_run(d.path()).0, Some(NOW + 90_000));
    let again = factory_of(Some(OTHER_ID), &LATER, "new");
    run_archive_at(&again, d.path(), NOW + 180_000).unwrap();
    assert!(says(&again, ".until-"), "{:?}", again.said());
    assert_eq!(first_try(d.path()), Some(NOW));
}

/// A first try that is still to come cannot be true, so the next run writes it
/// anew. A record that does not read is left as it is, and stops no archive.
#[test]
fn a_first_try_that_cannot_be_true_is_written_anew() {
    let d = dir();
    for at in [NOW + 1, u64::MAX] {
        let state = provision::ArchiveState {
            tried: Some(at),
            ..Default::default()
        };
        provision::write_state(d.path(), "acme-web", &state).unwrap();
        run_archive(&factory(&STORE, "new"), d.path()).unwrap();
        assert_eq!(first_try(d.path()), Some(NOW));
    }
    let record = provision::state_path(d.path(), "acme-web");
    std::fs::write(&record, "{").unwrap();
    let f = factory(&STORE, "new");
    run_archive(&f, d.path()).unwrap();
    assert!(
        says(&f, "the time of this try is not kept"),
        "{:?}",
        f.said()
    );
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "{");
}

/// A run that did not fail keeps its time and what it left undone, a run after
/// it that has nothing to say clears that, and one that failed changes
/// nothing.
#[test]
fn a_good_run_keeps_its_time_and_what_it_left_undone() {
    let d = dir();
    run_archive(&factory(&STORE, "new"), d.path()).unwrap();
    assert_eq!(last_run(d.path()), (Some(NOW), Vec::new()));

    run_archive(&factory(&STORE[..2], "new"), d.path()).unwrap();
    let (at, left) = last_run(d.path());
    assert_eq!((at, left.len()), (Some(NOW), 1));
    assert!(
        left[0].contains("ends before the archive's cursor"),
        "{left:?}"
    );

    let f = factory(&STORE, "new");
    f.refuse("mktemp -d", "mktemp: no space");
    run_archive(&f, d.path()).unwrap_err();
    assert_eq!(last_run(d.path()), (at, left));

    run_archive(&factory(&STORE, "new"), d.path()).unwrap();
    assert_eq!(last_run(d.path()), (Some(NOW), Vec::new()));

    let first = provision::cycles_dir(d.path(), "acme-web").join(named(STORE[0]));
    std::fs::remove_dir_all(first).unwrap();
    let f = factory(&STORE, "new");
    f.refuse("df -Pk -- /var", "df: no such file");
    run_archive(&f, d.path()).unwrap();
    let (_, left) = last_run(d.path());
    assert!(
        left.len() == 1 && left[0].contains("lacks the factory's first cycle"),
        "{left:?}"
    );
}

/// The factory's cycles that the archive lacks at whichever place come at the
/// next run, which moves nothing aside, and the run after exports once: a
/// restored store that gives out places from before the archive's first one, and
/// copies that a person took out by hand.
#[test]
fn a_held_cycle_that_the_archive_lacks_is_copied_whichever_place_it_has() {
    let d = dir();
    run_archive(&factory(&LATER[2..], "old"), d.path()).unwrap();
    let old = kept(d.path());
    let back = [(1_760_900_000, 3, 1), (1_760_900_100, 4, 2)];
    let f = factory(&back, "restored");
    run_archive(&f, d.path()).unwrap();
    let mut all: Vec<String> = back
        .iter()
        .map(|l| format!("cycles/{}/log = restored", named(*l)))
        .collect();
    all.extend(old);
    all.sort();
    let mut now = kept(d.path());
    now.sort();
    assert_eq!(now, all);
    assert!(
        says(&f, "lacks 2 cycles that the factory holds"),
        "{:?}",
        f.said()
    );
    assert_eq!(f.exports().len(), 2);

    let d = dir();
    run_archive(&factory(&LATER, "old"), d.path()).unwrap();
    let old = kept(d.path());
    std::fs::remove_dir_all(provision::cycles_dir(d.path(), "acme-web").join(named(LATER[1])))
        .unwrap();
    run_archive(&factory(&LATER, "old"), d.path()).unwrap();
    assert_eq!(kept(d.path()), old);
    let f = factory(&LATER, "again");
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()), old);
    assert_eq!(f.exports().len(), 1);
    assert_eq!(f.said().last().unwrap(), "nothing new; the cursor stays");
}

/// An archive that began after the factory cleaned lines away asks for none of
/// them, and moves nothing aside, however many runs follow.
#[test]
fn an_archive_that_began_after_a_trim_is_whole() {
    let d = dir();
    for _ in 0..3 {
        let f = factory(&LATER[2..], "old");
        run_archive(&f, d.path()).unwrap();
        assert_eq!(f.exports().len(), 1);
        assert!(!says(&f, ".until-"), "{:?}", f.said());
        assert_eq!(kept(d.path()).len(), 4);
    }
}

/// A run that leaves a held cycle out never ends by saying that nothing is new,
/// and what it lacks is kept for the doctor.
#[test]
fn a_run_that_leaves_a_cycle_out_says_so_last() {
    let d = dir();
    run_archive(&factory(&LATER[2..], "old"), d.path()).unwrap();
    let back = [(1_760_900_000, 3, 1), (1_760_900_100, 4, 2)];
    let f = factory(&back, "restored");
    f.containing("df -Pk -- /var", df(9 * GIB));
    run_archive(&f, d.path()).unwrap();
    assert_eq!(kept(d.path()).len(), 4);
    assert_eq!(f.said().last().unwrap(), "the cursor stays");
    let (_, left) = last_run(d.path());
    assert!(
        left.iter()
            .any(|l| l.contains("lacks 2 cycles") && l.contains("tries again")),
        "{left:?}"
    );
}

/// What a run on the old store brought before it was cut may be its only copy:
/// it goes aside with the rest, also where no copy of that store ever ended.
#[test]
fn a_cut_copy_of_the_old_store_goes_aside_with_it() {
    for ended in [true, false] {
        let d = dir();
        let home = provision::history_dir(d.path(), "acme-web");
        if ended {
            old_archive(d.path(), true);
        } else {
            std::fs::create_dir_all(&home).unwrap();
            std::fs::write(home.join("store"), format!("{ID}\n")).unwrap();
        }
        let cut = ".cycles.new.77/cycles/1760700400-12-4";
        std::fs::create_dir_all(home.join(cut)).unwrap();
        std::fs::write(home.join(cut).join("log"), "only copy").unwrap();
        run_archive(&factory_of(Some(OTHER_ID), &LATER, "new"), d.path()).unwrap();
        let aside = match ended {
            true => d.path().join(ASIDE),
            false => d.path().join("history/acme-web.until-0-1"),
        };
        let text = std::fs::read_to_string(aside.join(cut).join("log")).unwrap();
        assert_eq!(text, "only copy");
        assert!(!home.join(".cycles.new.77").exists());
        assert_eq!(kept(d.path()).len(), LATER.len() + 1);
    }
}

/// The cursor counts where a person took the cycles away and left it: the new
/// store holds its place under another cursor.
#[test]
fn the_cursor_alone_tells_another_store() {
    let d = dir();
    old_archive(d.path(), false);
    std::fs::remove_dir_all(provision::cycles_dir(d.path(), "acme-web")).unwrap();
    let f = factory_of(None, &LATER, "new");
    run_archive(&f, d.path()).unwrap();
    assert!(d.path().join(ASIDE).join("cursor").is_file());
    let mut new = kept(d.path());
    new.sort();
    assert_eq!(new, archive_of(&LATER, "new"));
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// The cycles in the folder of each history under `d`, those of acme-web first,
/// then those of all.
fn cycles_of(d: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut own, mut all) = (BTreeSet::new(), BTreeSet::new());
    for history in std::fs::read_dir(d.join("history")).unwrap() {
        let history = history.unwrap();
        let Ok(cycles) = std::fs::read_dir(history.path().join("cycles")) else {
            continue;
        };
        for cycle in cycles {
            let name = cycle.unwrap().file_name().into_string().unwrap();
            if history.file_name() == "acme-web" {
                own.insert(name.clone());
            }
            all.insert(name);
        }
    }
    (own, all)
}

/// Orders of events drawn from fixed seeds: cycles end, lines are cleaned away,
/// the factory is made again, its store is copied and brought back, and the
/// archive runs, with an id that tehas does not give, an id that is not on
/// record and a history that is not read among them. No archived cycle is ever
/// gone; a run that read the history leaves no held cycle out; none says that
/// nothing is new while one is; and a second run copies nothing and moves
/// nothing.
///
/// Half the seeds lean to the order that leaves an archive without the first
/// places of a store brought back, which dice alone seldom throw.
#[test]
fn no_order_of_events_loses_a_cycle() {
    for (hidden, forgotten, unread) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        for seed in 1..=60_u64 {
            let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let d = dir();
            let mut now = 1_760_000_000;
            let mut made = 1_u64;
            let mut store: Vec<Line> = Vec::new();
            let mut lineage: BTreeSet<String> = BTreeSet::new();
            let mut copy: Option<(u64, Vec<Line>)> = None;
            let mut ever: BTreeSet<String> = BTreeSet::new();
            let mut told = format!("hidden {hidden}, forgotten {forgotten}, seed {seed}:");
            let mut lean = [0, 6, 0, 4, 11, 7, 0, 11].into_iter();
            for _ in 0..14 {
                let leans = seed % 2 == 0 && dice.roll(4) > 0;
                let event = leans.then(|| lean.next()).flatten();
                match event.unwrap_or_else(|| dice.roll(12)) {
                    0..=3 => {
                        for _ in 0..=dice.roll(3) {
                            now += 60;
                            let place = store.iter().map(|l| l.2).max().unwrap_or(0) + 1;
                            store.push((now, 1 + dice.roll(3), place));
                            lineage.insert(named(*store.last().unwrap()));
                        }
                        told += " ends";
                    }
                    4 if store.len() > 1 => {
                        // Now one line, now all that are older than one.
                        let last = u64::try_from(store.len()).unwrap() - 1;
                        let at = usize::try_from(dice.roll(last)).unwrap();
                        let from = if dice.roll(2) == 0 { 0 } else { at };
                        store.drain(from..=at);
                        told += " cleaned";
                    }
                    5 => {
                        made += 1;
                        store.clear();
                        lineage.clear();
                        told += " made-again";
                    }
                    6 => {
                        copy = Some((made, store.clone()));
                        told += " copied";
                    }
                    7 => {
                        if let Some((of, lines)) = &copy
                            && *of == made
                        {
                            store.clone_from(lines);
                            told += " brought-back";
                        }
                    }
                    _ => {
                        if forgotten && dice.roll(4) == 0 {
                            let _ = std::fs::remove_file(store_file(d.path()));
                        }
                        let id = format!("{made:032x}");
                        let given = !(hidden && dice.roll(4) == 0);
                        let deaf = unread && dice.roll(4) == 0;
                        let f = factory_of(given.then_some(&id), &store, "x");
                        if deaf {
                            f.port.guest(|_, run, _, _| {
                                words(run).ends_with(&history_cmd()).then(|| Ran {
                                    ended: Ended::Exit(1),
                                    stdout: Vec::new(),
                                    said: "busy".to_owned(),
                                })
                            });
                        }
                        told += &format!(" run(id {given}, deaf {deaf})");
                        let done = run_archive(&f, d.path());
                        let (own, all) = cycles_of(d.path());
                        assert!(ever.is_subset(&all), "an archived cycle is gone; {told}");
                        ever = all;
                        assert!(done.is_ok() || deaf, "{done:?}; {told}");
                        let out = store.iter().any(|l| !own.contains(&named(*l)));
                        if done.is_err() {
                            continue;
                        }
                        let nothing = f.said().iter().any(|l| l.starts_with("nothing new"));
                        assert!(!(out && nothing), "left out and not said; {told}");
                        if deaf {
                            continue;
                        }
                        assert!(!out, "held and not archived; {told}");
                        if !hidden && !forgotten && !unread {
                            assert!(own.is_subset(&lineage), "two stores mixed; {told}");
                        }
                        let f = factory_of(given.then_some(&id), &store, "x");
                        run_archive(&f, d.path()).unwrap();
                        assert_eq!(f.exports().len(), 1, "a second run copies; {told}");
                        assert_eq!(cycles_of(d.path()), (own, ever.clone()), "{told}");
                    }
                }
            }
        }
    }
}
