//! archive and adopt as they asked and said at a5044f55, before IND-G1
//! slice 7 moved their questions to the machine and their copies down onto
//! the port: each line, the runner method it went through, each line said
//! and each error, written out, so the callers are held to them whichever
//! way they ask. One change, on purpose: the removal of the export's
//! directory, unbounded at a5044f55, is ended at 1800 s (`STEP_BOUND`).
//! And since #1850, each run with a bound is also ended in the machine 90 s
//! before it (`timeout --kill-after=30s <bound - 90>`, `guest_limit`), so
//! those lines carry that prefix. And since #1836 the host ends a copy's
//! pull 90 s past its own `timeout` of 4 h (`GUEST_KILL_AFTER` and
//! `GUEST_MARGIN`), where it waited with no bound of its own: those lines
//! go through `run_env_within` ([`PULL`]). adopt's move of the state, which
//! had no bound, ends at 7200 s (`INSTALL_BOUND`) through
//! `run_last_error_within`. And the copy of the cycles goes to a folder of
//! the run's own beside them, and from there into them ([`pull_cycles`]). And
//! an archive asks the host's Incus client first ([`VERSION`]).

use std::io;
use std::path::Path;

use super::parity::{Asked, BOOM, Rec, by, m};
use testing::TestDir;

const NOW: u64 = 1_792_800_000;
const TMP: &str = "/tmp/industry-archive.x";
const VERSION: &str = "incus --version";
const ID_U: &str = "incus exec a -- id -u tehas";
const ID_G: &str = "incus exec a -- id -g tehas";
/// How a copy's pull is run: within its `timeout` of 4 h, its kill after
/// 30 s and the 60 s margin for the answer.
const PULL: &str = "run_env_within 14490s";

/// A command as the factory's user in `cwd`, as create's `user_run` writes it.
fn user(cwd: &str, cmd: &str) -> String {
    // A limit in the machine comes first, the user's environment after it.
    let (limit, cmd) = match cmd.strip_prefix("timeout ") {
        Some(rest) => {
            let mut w = rest.splitn(3, ' ');
            let (kill, secs) = (w.next().unwrap(), w.next().unwrap());
            (format!("timeout {kill} {secs} "), w.next().unwrap())
        }
        None => (String::new(), cmd),
    };
    format!(
        "incus exec a --cwd {cwd} -- /usr/sbin/runuser -u tehas -- {limit}/usr/bin/env \
         XDG_RUNTIME_DIR=/run/user/1001 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus \
         PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
         /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin {cmd}"
    )
}

/// [`user`], ended in the machine 90 s before the host's `bound` in
/// seconds, as #1850's `guest_limit` does for a run with a bound.
fn limited(cwd: &str, cmd: &str, bound: u64) -> String {
    user(
        cwd,
        &format!("timeout --kill-after=30s {} {cmd}", bound - 90),
    )
}

fn tehas_script(args: &str) -> String {
    user(
        "/home/tehas",
        &format!(
            "bash -c . /home/tehas/tehas/env.sh; exec /home/tehas/tehas/current/bin/tehas {args}"
        ),
    )
}

fn mktemp() -> String {
    user("/", "mktemp -d -- /tmp/industry-archive.XXXXXXXXXX")
}

fn export() -> String {
    tehas_script(&format!("export --json --after '0-1-1' '{TMP}'"))
}

fn api() -> String {
    tehas_script("api --json")
}

fn copy() -> String {
    tehas_script(&format!("analytics copy --to '{TMP}/analytics.db' --json"))
}

fn pull_cycles(d: &Path) -> String {
    let fresh = format!("history/a/.cycles.new.{}/cycles", std::process::id());
    format!(
        "timeout --kill-after=30s 4h incus file pull --recursive a{TMP}/cycles {}",
        d.join(fresh).display()
    )
}

fn part(d: &Path) -> std::path::PathBuf {
    provision::pending_dir(d).join(format!("{}.part", provision::pending_name("a", NOW)))
}

fn whole(d: &Path) -> std::path::PathBuf {
    provision::pending_dir(d).join(provision::pending_name("a", NOW))
}

fn pull_analytics(d: &Path) -> String {
    format!(
        "timeout --kill-after=30s 4h incus file pull a{TMP}/analytics.db {}",
        part(d).display()
    )
}

fn remove() -> String {
    limited("/", &format!("rm -rf -- {TMP}"), 1800)
}

/// tehas's export answer, its vendored sample, naming `next` as the cursor
/// to keep.
fn export_answer(next: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../vendor/tehas/api/export.empty.json"
    ))
    .unwrap();
    v["next"] = serde_json::json!(next);
    v.to_string()
}

/// A machine whose user is 1001:1002, an export that moved to `1-2-3` and a
/// tehas with analytics, on a host with Incus 7.7.
fn machine() -> Rec {
    Rec::default()
        .with(VERSION, 0, "7.7\n", "")
        .with(ID_U, 0, "1001\n", "")
        .with(ID_G, 0, "1002\n", "")
        .with(&mktemp(), 0, &format!("{TMP}\n"), "")
        .with(&export(), 0, &export_answer("1-2-3"), "")
        .with(
            &api(),
            0,
            &format!(
                r#"{{"api":1,"tehas":"v0.21.0","repo":"acme/web","features":["{}"]}}"#,
                provision::FEATURE
            ),
            "",
        )
}

fn run(r: &Rec, d: &Path) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = provision::archive(r, &m(), d, NOW, None, &mut |l: &str| {
        said.push(l.to_owned())
    });
    (done, said)
}

/// The pull of one file the fake runs no `incus` for: what it would make.
fn pulled(d: &Path) {
    std::fs::create_dir_all(provision::pending_dir(d)).unwrap();
    std::fs::write(part(d), b"SQLite format 3\0").unwrap();
}

fn the_run(d: &Path) -> Vec<Asked> {
    by(&[
        ("ask", VERSION),
        ("ask", ID_U),
        ("ask", ID_G),
        ("ask", &mktemp()),
        // Read up to a size of its own.
        ("ask_within 25s", &export()),
        (PULL, &pull_cycles(d)),
        ("ask", &api()),
        ("ask", &copy()),
        (PULL, &pull_analytics(d)),
        ("run_env_within 1800s", &remove()),
    ])
}

#[test]
fn an_archive_asks_and_says_as_at_a5044f55() {
    let d = TestDir::new("parity-archive");
    pulled(d.path());
    let r = machine();
    let (done, said) = run(&r, d.path());
    done.unwrap();
    assert_eq!(r.take(), the_run(d.path()));
    assert_eq!(
        said,
        [
            format!(
                "copy the cycles to {}",
                d.path().join("history/a").display()
            ),
            format!("copy the analytics to {}", whole(d.path()).display()),
            format!("analytics: copied to {}", whole(d.path()).display()),
            "cursor 1-2-3".to_owned(),
            format!(
                "analytics: 1 copy waits in {}; no [warehouse] takes them",
                provision::pending_dir(d.path()).display()
            ),
        ]
    );
}

/// The copy of the cycles failing, in each way: the run stops in the words
/// of a5044f55, the directory still comes off the machine, and the cursor
/// stays.
#[test]
fn the_copy_of_the_cycles_fails_as_at_a5044f55() {
    let d = TestDir::new("parity-archive-copy");
    let pull = pull_cycles(d.path());
    let to = d.path().join("history/a").display().to_string();
    for (r, e) in [
        (
            machine().with(&pull, 1, "", BOOM),
            format!("copy the cycles to {to}: exit 1: {BOOM}"),
        ),
        (
            machine().with(&pull, 124, "", ""),
            format!("copy the cycles to {to}: exit 124"),
        ),
        (
            machine().with(&pull, 137, "", ""),
            format!("copy the cycles to {to}: exit 137"),
        ),
        (
            machine().failing(&pull, io::ErrorKind::TimedOut, "incus: no answer in 4h"),
            format!("copy the cycles to {to}: incus: no answer in 4h"),
        ),
    ] {
        let (done, said) = run(&r, d.path());
        assert_eq!(done.unwrap_err(), e);
        assert_eq!(said, [format!("copy the cycles to {to}")]);
        let asked = r.take();
        assert_eq!(asked[5], (PULL.to_owned(), pull.clone(), None));
        assert_eq!(
            asked[6],
            ("run_env_within 1800s".to_owned(), remove(), None)
        );
        assert_eq!(asked.len(), 7);
        assert!(!provision::cursor_path(d.path(), "a").exists());
    }
}

/// The copy of the analytics failing: the part is removed, and the run
/// fails in the words of a5044f55 after its cursor moved.
#[test]
fn the_copy_of_the_analytics_fails_as_at_a5044f55() {
    // Each run has its own archive: a run that fails here has moved its
    // cursor already.
    let fresh = || TestDir::new("parity-archive-analytics");
    for (status, stderr) in [(1, BOOM), (124, "")] {
        let d = fresh();
        pulled(d.path());
        let r = machine().with(&pull_analytics(d.path()), status, "", stderr);
        let (done, _) = run(&r, d.path());
        let failure = if stderr.is_empty() {
            format!("exit {status}")
        } else {
            format!("exit {status}: {stderr}")
        };
        assert_eq!(
            done.unwrap_err(),
            format!(
                "copy the analytics to {}: {failure}",
                whole(d.path()).display()
            )
        );
        assert!(!part(d.path()).exists());
        assert_eq!(r.take().len(), 10);
    }
    let d = fresh();
    let off = machine().with(&copy(), provision::SETTINGS, "", provision::SAYS_OFF);
    let (done, said) = run(&off, d.path());
    done.unwrap();
    assert!(said.contains(&"analytics: off on the factory; not copied".to_owned()));
    let d = fresh();
    let failed = machine().with(&copy(), 2, "", BOOM);
    let (done, _) = run(&failed, d.path());
    assert_eq!(
        done.unwrap_err(),
        format!("copy the analytics: exit 2: {BOOM}")
    );
    let d = fresh();
    let broken = machine().failing(&copy(), io::ErrorKind::BrokenPipe, "incus: broken");
    let (done, _) = run(&broken, d.path());
    assert_eq!(done.unwrap_err(), "copy the analytics: incus: broken");
}

/// The client's version is the one that counts, and an answer that is no
/// version or does not come is too old: nothing more is asked.
#[test]
fn an_archive_goes_by_the_version_of_the_incus_client() {
    let d = TestDir::new("parity-archive-version");
    let says = |text: &str| machine().with(VERSION, 0, text, "");
    for (r, stands) in [
        (
            says("Client version: 7.6\nServer version: 7.8\n"),
            "Incus is 7.6; ",
        ),
        (says("seven\n"), "the version of Incus could not be read; "),
        (
            machine().with(VERSION, 1, "", BOOM),
            "the version of Incus could not be read; ",
        ),
        (
            machine().failing(VERSION, io::ErrorKind::TimedOut, "incus: no answer in 25s"),
            "the version of Incus could not be read; ",
        ),
    ] {
        let (done, said) = run(&r, d.path());
        let e = done.unwrap_err();
        assert!(e.starts_with(stands), "{e}");
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(r.take(), by(&[("ask", VERSION)]));
    }
    let r = says("Client version: 7.7\nServer version: 7.6\n");
    pulled(d.path());
    run(&r, d.path()).0.unwrap();
}

/// The questions before the copy failing, in the words of a5044f55.
#[test]
fn the_questions_fail_as_at_a5044f55() {
    for (r, e) in [
        (
            machine().with(&mktemp(), 1, "", BOOM),
            format!("make a directory for the export: exit 1: {BOOM}"),
        ),
        (
            machine().with(&export(), 1, "", "Error: Instance not found"),
            "export the cycles: exit 1: Error: Instance not found".to_owned(),
        ),
        (
            machine().failing(&export(), io::ErrorKind::BrokenPipe, "incus: broken"),
            "export the cycles: incus: broken".to_owned(),
        ),
        (
            machine().with(&api(), 1, "", BOOM),
            format!("ask what the factory speaks: exit 1: {BOOM}"),
        ),
    ] {
        let d = TestDir::new("parity-archive-ask");
        let (done, _) = run(&r, d.path());
        assert_eq!(done.unwrap_err(), e);
    }
    let d = TestDir::new("parity-archive-ask");
    let gone = machine().with(&remove(), 1, "", BOOM);
    pulled(d.path());
    let (done, said) = run(&gone, d.path());
    done.unwrap();
    assert!(
        said.contains(&format!("remove the export's directory: exit 1: {BOOM}")),
        "{said:?}"
    );
}

const FROM: &str = "tehas@old";
const TREE: &str = "/home/tehas/tehas/current";
const UNITS: &str = "ssh -o BatchMode=yes -- tehas@old . ~/tehas/env.sh && systemctl --user \
                     list-unit-files --state=enabled --plain --no-legend 'tehas-*'";
/// The store check over ssh on the source.
fn source_store() -> String {
    let args = factory_api::store::store_check_args().join(" ");
    format!("ssh -o BatchMode=yes -- tehas@old . ~/tehas/env.sh && ~/tehas/bin/tehas {args}")
}
const STORE: &str =
    r#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"issues":3}}"#;

/// The machine's `tehas api --json` answer: every feature industry needs,
/// and the `state-check` adopt compares the stores with.
fn api_adopt() -> String {
    let mut api: serde_json::Value = serde_json::from_str(&crate::common::api_needed(&[])).unwrap();
    api["features"]
        .as_array_mut()
        .unwrap()
        .push(factory_api::STORE_CHECK.into());
    api.to_string()
}

/// The machine's `tehas api --json`, as the factory's user.
fn probe() -> String {
    let api = factory_api::factory::api_args().join(" ");
    user("/home/tehas", &format!("tehas {api}"))
}

fn store_check() -> String {
    user(
        "/home/tehas",
        &factory_api::factory::shown(&factory_api::store::store_check_args()),
    )
}

fn pipe() -> String {
    let words = [
        "exec",
        "a",
        "--cwd",
        "/home/tehas",
        "--",
        "/usr/sbin/runuser",
        "-u",
        "tehas",
        "--",
        "/usr/bin/env",
        "XDG_RUNTIME_DIR=/run/user/1001",
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus",
        "PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
         /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        "tehas",
        "state",
        "unpack",
        "-",
    ];
    let quoted: Vec<String> = words.iter().map(|w| format!("'{w}'")).collect();
    format!(
        "bash -c set -o pipefail; ssh -o BatchMode=yes -- 'tehas@old' \
         '. ~/tehas/env.sh && ~/tehas/bin/tehas state pack -' | incus {}",
        quoted.join(" ")
    )
}

fn source() -> Rec {
    Rec::default()
        .with(ID_U, 0, "1001\n", "")
        .with(ID_G, 0, "1002\n", "")
        .with(&probe(), 0, &api_adopt(), "")
        .with(UNITS, 0, "tehas-dispatch.timer enabled enabled\n", "")
        .with(&store_check(), 0, STORE, "")
        .with(&source_store(), 0, STORE, "")
}

fn adopt_saying(r: &Rec) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = provision::adopt(r, &m(), TREE, FROM, false, &mut |l: &str| {
        said.push(l.to_owned())
    });
    (done, said)
}

#[test]
fn an_adopt_asks_and_says_as_at_a5044f55() {
    let r = source();
    let (done, said) = adopt_saying(&r);
    done.unwrap();
    let docs = limited(
        "/home/tehas",
        "bash -c . /home/tehas/tehas/env.sh && docker compose -f \
         /home/tehas/tehas/edge/docs.compose.yaml up -d --force-recreate",
        1800,
    );
    assert_eq!(
        r.take(),
        by(&[
            ("ask", ID_U),
            ("ask", ID_G),
            ("ask", &probe()),
            ("ask", UNITS),
            (
                "run_env_within 1800s",
                &limited(
                    "/home/tehas",
                    "systemctl --user stop tehas-*.timer tehas-*.path tehas-mcp.service",
                    1800
                )
            ),
            ("run_last_error_within 7200s", &pipe()),
            ("ask", &store_check()),
            ("ask", &source_store()),
            (
                "run_env_within 7200s",
                &limited(TREE, "./bootstrap.sh user", 7200)
            ),
            ("run_env_within 1800s", &docs),
            (
                "run_env_within 1800s",
                &limited(
                    "/home/tehas",
                    "systemctl --user enable tehas-dispatch.timer tehas-clean.timer",
                    1800
                )
            ),
        ])
    );
    assert_eq!(
        said,
        [
            "stop the factory's timers and paths",
            "move the state of tehas@old",
            "the store: integrity ok, schema 9, 3 rows in 1 tables, the same as the source",
            "bring the tools level with the clones (bootstrap.sh user)",
            "recreate the docs server on the new live/",
            "enable the units the source had",
        ]
    );
}

/// The pipe fails in its step's words with the last line it said, and the
/// probe of the machine's tehas in the words of a5044f55.
#[test]
fn an_adopt_fails_as_at_a5044f55() {
    let failed = source().with(&pipe(), 1, "", "unpack: refused");
    assert_eq!(
        adopt_saying(&failed).0.unwrap_err(),
        "move the state of tehas@old: exit 1: unpack: refused"
    );
    let probe = probe();
    for (r, e) in [
        (
            source().with(&probe, 1, "", BOOM),
            format!("tehas api: exit 1: {BOOM}"),
        ),
        (
            source().failing(&probe, io::ErrorKind::BrokenPipe, "incus: broken"),
            "tehas api: incus: broken".to_owned(),
        ),
        (
            source().with(ID_U, 1, "", "Error: Instance not found"),
            "no running machine (run industry factory create first): \
             id -u tehas: exit 1: Error: Instance not found"
                .to_owned(),
        ),
    ] {
        assert_eq!(adopt_saying(&r).0.unwrap_err(), e);
    }
}
