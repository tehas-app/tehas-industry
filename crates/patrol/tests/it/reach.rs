//! Reach (#678): the scanner's call analysis read into each candidate, the
//! build it makes given the crates the sync fetched and nothing else, and
//! every way the analysis can be missing or wrong leaving reach unknown.
//!
//! The recorded output is fixtures/osv-scanner-reach.json, from a real run
//! (fixtures/SOURCE). The build tests run the build the scanner runs, on a
//! probe crate whose `build.rs` says what it can see, through the scan and
//! the stand-in sandbox. The real sandbox needs root and the `patrol-scan`
//! user, which a test does not have; the stand-in gives the same
//! environment, and a network namespace of its own where this machine lets
//! a user make one. Where it does not, the test says the live network
//! check was skipped and checks the command the sandbox is given.

use crate::common;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::setup::Setup;
use patrol::crates::{self, Fetched};
use patrol::sandbox::{self, Spec};
use patrol::scan::{self, RUSTFLAGS, build_trouble};
use patrol::{Reach, parse};

const REACH: &str = include_str!("../fixtures/osv-scanner-reach.json");
const BUILD_FAILED: &str = include_str!("../fixtures/osv-scanner-build-failed.txt");
const PART_ONE: &str = include_str!("../fixtures/osv-scanner-output.json");

/// The demo's files, as the recorded run had them.
const DEMO: [(&str, &str); 3] = [
    (
        "demo/Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    ),
    ("demo/Cargo.lock", "version = 4\n"),
    ("demo/src/main.rs", "fn main() {}\n"),
];

fn reach_of(c: &[patrol::Candidate], advisory: &str) -> Reach {
    c.iter()
        .find(|c| c.advisory == advisory)
        .unwrap_or_else(|| panic!("no {advisory} in {c:#?}"))
        .reach
}

/// A toolchain folder that has a cargo and a rustc, which the stand-in
/// scanner never runs.
fn fake_toolchain(s: &Setup) -> PathBuf {
    let t = s.dir.join("toolchain");
    for p in ["cargo", "rustc"] {
        testing::write_exe(&t.join("bin").join(p), "#!/bin/sh\nexit 0\n");
    }
    t
}

/// The record a sync leaves after fetching the crates at `commit`.
fn fetched_at(s: &Setup, target: &str, commit: &str) {
    let at = crates::folder(&s.dir.join("patrol"), target);
    std::fs::create_dir_all(&at).unwrap();
    let f = Fetched {
        commit: commit.to_owned(),
        reference: "v1.0.0".to_owned(),
        config: "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"/var/lib/industry-patrol/crates/tehas/tools/vendor\"\n\n[net]\noffline = true\n".to_owned(),
    };
    std::fs::write(at.join("fetched.json"), serde_json::to_string(&f).unwrap()).unwrap();
}

fn head(s: &Setup) -> String {
    common::setup::git(&s.clone, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

#[test]
fn call_analysis_marks_not_reached() {
    // The recorded run: the demo calls smallvec's insert_many, uses lru
    // but not its iterators, and idna's advisory names no function.
    let c = parse::candidates(REACH.as_bytes()).unwrap();
    assert_eq!(reach_of(&c, "RUSTSEC-2021-0003"), Reach::Reached);
    assert_eq!(reach_of(&c, "RUSTSEC-2021-0130"), Reach::NotReached);
    assert_eq!(reach_of(&c, "RUSTSEC-2024-0421"), Reach::Unknown);
    assert_eq!(reach_of(&c, "RUSTSEC-2026-0253"), Reach::Unknown);

    // Through a scan with a toolchain and the crates fetched for the tag:
    // the scanner is asked for the analysis, and its marks are kept.
    let s = Setup::new();
    s.commit(&DEMO, Some("v1.0.0"));
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_prints(REACH);
    let mut o = s.options();
    o.toolchain = Some(fake_toolchain(&s));
    let r = scan::scan("tehas/tools", &s.clone, &o).unwrap();
    assert_eq!(r.reach_note, None);
    assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0003"), Reach::Reached);
    assert_eq!(
        reach_of(&r.candidates, "RUSTSEC-2021-0130"),
        Reach::NotReached
    );
    assert_eq!(reach_of(&r.candidates, "RUSTSEC-2024-0421"), Reach::Unknown);
    assert!(s.kept("args").lines().any(|a| a == "--call-analysis=rust"));
    // Not reached is reported, not hidden.
    assert_eq!(r.candidates.len(), 4);
    let json = serde_json::to_value(&r).unwrap();
    let marks: Vec<&str> = json["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["reach"].as_str().unwrap())
        .collect();
    assert_eq!(marks, ["unknown", "not_reached", "unknown", "reached"]);
    // The level follows reach: lru's 7.5, not reached and fixed in its own
    // minor line, is filed low.
    let levels: Vec<&str> = json["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["severity"].as_str().unwrap())
        .collect();
    assert_eq!(levels, ["medium", "low", "medium", "critical"]);
}

#[test]
fn no_analysis_is_unknown() {
    // Output without the analysis: every candidate unknown.
    let c = parse::candidates(PART_ONE.as_bytes()).unwrap();
    assert!(c.iter().all(|c| c.reach == Reach::Unknown), "{c:#?}");

    let s = Setup::new();
    s.commit(&DEMO, Some("v1.0.0"));
    s.scanner_prints(REACH);
    let unknown = |o: &scan::Options, says: &str| {
        let r = scan::scan("tehas/tools", &s.clone, o).unwrap();
        let note = r.reach_note.clone().unwrap_or_default();
        assert!(note.contains(says), "{says:?} not in {note:?}");
        // Even when the scanner's output marks one not reached.
        assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0130"), Reach::Unknown);
        assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0003"), Reach::Reached);
    };

    // No toolchain: no build, and the scanner is not asked for one.
    unknown(&s.options(), "[patrol] toolchain is not set");
    assert!(!s.kept("args").contains("--call-analysis"));

    // A toolchain without cargo.
    let mut o = s.options();
    o.toolchain = Some(s.dir.join("no-toolchain"));
    unknown(&o, "no-toolchain/bin/cargo is missing");

    // No crates fetched, or fetched for another commit.
    o.toolchain = Some(fake_toolchain(&s));
    unknown(
        &o,
        "no crates fetched for tehas/tools: run industry-patrol sync",
    );
    fetched_at(
        &s,
        "tehas/tools",
        "0123456789abcdef0123456789abcdef01234567",
    );
    unknown(&o, "the crates were fetched for 0123456789ab, not");

    // The build failed: the scanner says so on its error output only.
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_says(&format!(
        "cat <<'ERR' >&2\n{BUILD_FAILED}\nERR\ncat <<'JSON' | sed \"s#@SRC@#$src#g\"\n{REACH}\nJSON\nexit 1"
    ));
    o.scanner = s.options().scanner;
    unknown(
        &o,
        "the build failed: error: no matching package named `idna` found",
    );
    assert!(s.kept("args").lines().any(|a| a == "--call-analysis=rust"));

    assert_eq!(
        build_trouble(BUILD_FAILED).unwrap(),
        "the build failed: error: no matching package named `idna` found"
    );
    assert_eq!(
        build_trouble("failed to analyse '/w/target/release/demo': failed to read binary: EOF\n")
            .unwrap(),
        "a program the build made could not be read: failed to analyse '/w/target/release/demo': failed to read binary: EOF"
    );
    assert_eq!(build_trouble("Begin building rust/cargo project\n"), None);
}

#[test]
fn a_library_only_workspace_is_unknown() {
    // The same recorded output, which marks lru's advisory not called, but
    // the demo builds only a library: its callers may reach lru.
    let s = Setup::new();
    s.commit(
        &[
            DEMO[0],
            DEMO[1],
            ("demo/src/lib.rs", "pub fn f() {}\n"),
            ("demo/examples/e.rs", "fn main() {}\n"),
        ],
        Some("v1.0.0"),
    );
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_prints(REACH);
    let mut o = s.options();
    o.toolchain = Some(fake_toolchain(&s));
    let r = scan::scan("tehas/tools", &s.clone, &o).unwrap();
    assert_eq!(
        r.reach_note.as_deref(),
        Some(
            "demo/Cargo.lock: the workspace has no binary, and a library's callers can reach what it does not call"
        )
    );
    assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0130"), Reach::Unknown);
    // Called is still reached.
    assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0003"), Reach::Reached);

    // A workspace the scan cannot read is unknown too, and says why.
    s.commit(
        &[(
            "demo/Cargo.toml",
            "[workspace]\nmembers = [\"crates/a*\"]\n",
        )],
        Some("v1.0.1"),
    );
    fetched_at(&s, "tehas/tools", &head(&s));
    let r = scan::scan("tehas/tools", &s.clone, &o).unwrap();
    let note = r.reach_note.unwrap();
    assert!(
        note.starts_with("demo/Cargo.lock: cannot tell whether the workspace has a binary: demo: the workspace member pattern \"crates/a*\" is not followed"),
        "{note}"
    );
    assert_eq!(reach_of(&r.candidates, "RUSTSEC-2021-0130"), Reach::Unknown);
}

#[test]
fn a_workspace_with_a_binary_keeps_not_reached() {
    let s = Setup::new();
    s.commit(
        &[
            ("demo/Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            DEMO[1],
            (
                "demo/crates/lib/Cargo.toml",
                "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n",
            ),
            ("demo/crates/lib/src/lib.rs", "pub fn f() {}\n"),
            (
                "demo/crates/cli/Cargo.toml",
                "[package]\nname = \"cli\"\nversion = \"0.1.0\"\n",
            ),
            ("demo/crates/cli/src/bin/cli.rs", "fn main() {}\n"),
        ],
        Some("v1.0.0"),
    );
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_prints(REACH);
    let mut o = s.options();
    o.toolchain = Some(fake_toolchain(&s));
    let r = scan::scan("tehas/tools", &s.clone, &o).unwrap();
    assert_eq!(r.reach_note, None);
    assert_eq!(
        reach_of(&r.candidates, "RUSTSEC-2021-0130"),
        Reach::NotReached
    );
}

/// Writes `files` under a fresh folder and asks whether it has a binary.
fn binary_in(files: &[(&str, &str)]) -> Result<bool, String> {
    let d = testing::TestDir::new("binaries");
    for (p, body) in files {
        let at = d.path().join(p);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, body).unwrap();
    }
    patrol::binaries::has_binary(d.path())
}

#[test]
fn what_counts_as_a_binary() {
    const PKG: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n";
    let main = ("src/main.rs", "fn main() {}\n");
    let lib = ("src/lib.rs", "");
    assert_eq!(binary_in(&[("Cargo.toml", PKG), main]), Ok(true));
    assert_eq!(binary_in(&[("Cargo.toml", PKG), lib]), Ok(false));
    assert_eq!(
        binary_in(&[("Cargo.toml", PKG), lib, ("src/bin/x/main.rs", "")]),
        Ok(true)
    );
    // An explicit [[bin]] is one; one that needs features is not built.
    let bin = format!("{PKG}[[bin]]\nname = \"x\"\npath = \"x.rs\"\n");
    assert_eq!(binary_in(&[("Cargo.toml", &bin), lib]), Ok(true));
    let gated = format!("{bin}required-features = [\"cli\"]\n");
    assert_eq!(binary_in(&[("Cargo.toml", &gated), main]), Ok(false));
    // Auto discovery turned off.
    let off = PKG.replace("version", "autobins = false\nversion");
    assert_eq!(binary_in(&[("Cargo.toml", &off), main]), Ok(false));
    // An excluded member does not count; a listed one does.
    let ws = "[workspace]\nmembers = [\"a\", \"./b\"]\nexclude = [\"./b/\"]\n";
    assert_eq!(
        binary_in(&[
            ("Cargo.toml", ws),
            ("a/Cargo.toml", PKG),
            ("a/src/lib.rs", ""),
            ("b/Cargo.toml", PKG),
            ("b/src/main.rs", ""),
        ]),
        Ok(false)
    );
    assert_eq!(
        binary_in(&[
            ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
            ("a/Cargo.toml", PKG),
            ("a/src/main.rs", ""),
        ]),
        Ok(true)
    );
    // What it cannot read is an error, never a binary.
    assert!(binary_in(&[("Cargo.toml", "[package")]).is_err());
    assert!(binary_in(&[lib]).is_err());
    assert!(
        binary_in(&[
            ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
            ("a/src/main.rs", ""),
        ])
        .is_err()
    );
    assert!(binary_in(&[("Cargo.toml", "[workspace]\nmembers = [\"**\"]\n")]).is_err());
}

#[test]
fn unknown_counts_as_reached() {
    assert!(Reach::Unknown.counts_as_reached());
    assert!(Reach::Reached.counts_as_reached());
    assert!(!Reach::NotReached.counts_as_reached());
}

/// A crate whose `build.rs` prints every variable it sees and whether it
/// reached a listener on the test's loopback.
fn probe(addr: &str) -> [(String, String); 4] {
    let build = format!(
        r#"use std::net::{{SocketAddr, TcpStream}};
use std::time::Duration;

fn main() {{
    for (k, v) in std::env::vars_os() {{
        println!("cargo:warning=env {{}}={{}}", k.to_string_lossy(), v.to_string_lossy());
    }}
    let addr: SocketAddr = "{addr}".parse().unwrap();
    match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {{
        Ok(_) => println!("cargo:warning=net reached"),
        Err(e) => println!("cargo:warning=net failed: {{e}}"),
    }}
}}
"#
    );
    [
        (
            "probe/Cargo.toml".to_owned(),
            "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_owned(),
        ),
        (
            "probe/Cargo.lock".to_owned(),
            "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"probe\"\nversion = \"0.1.0\"\n".to_owned(),
        ),
        ("probe/src/main.rs".to_owned(), "fn main() {}\n".to_owned()),
        ("probe/build.rs".to_owned(), build),
    ]
}

/// The Rust toolchain the tests run with, or why there is none.
fn toolchain() -> Result<PathBuf, String> {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|e| format!("rustc: {e}"))?;
    let root = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if !out.status.success() || !root.join("bin/cargo").is_file() {
        return Err(format!("no cargo beside rustc in {}", root.display()));
    }
    Ok(root)
}

/// Whether this machine lets a user make a network namespace.
fn netns() -> Result<(), String> {
    let out = Command::new("unshare")
        .args(["-rn", "true"])
        .output()
        .map_err(|e| format!("unshare: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// What one scan's build saw.
struct Built {
    s: Setup,
    /// What cargo printed, the probe's lines among it.
    log: String,
    /// Whether the build ran in a network namespace of its own.
    in_netns: bool,
}

/// A scan of the probe with the build run as the scanner runs it, after
/// the sync fetched its crates with the real cargo. None, with the reason
/// printed, when there is no toolchain to build with.
fn build_probe() -> Option<Built> {
    let toolchain = match toolchain() {
        Ok(t) => t,
        Err(why) => {
            eprintln!("skipped the live build: {why}");
            return None;
        }
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let s = Setup::new();
    let files = probe(&addr);
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    s.commit(&refs, Some("v1.0.0"));

    let f = crates::fetch(
        "tehas/tools",
        &s.clone,
        &s.dir.join("patrol"),
        &toolchain,
        common::NOW,
    )
    .unwrap()
    .unwrap();
    assert_eq!(f.commit, head(&s));

    let in_netns = match netns() {
        Ok(()) => {
            std::fs::write(s.dir.join("netns"), "").unwrap();
            true
        }
        Err(why) => {
            eprintln!(
                "skipped the live network check: this machine does not let a user make a network namespace ({why}); the sandbox's --net is checked on its command"
            );
            false
        }
    };
    // What OSV-Scanner v2.7.0 runs, from the lockfile's folder, with its
    // own RUSTFLAGS added to its environment.
    let log = s.dir.join("kept/build.log");
    s.scanner_says(&format!(
        "cd \"$src/probe\" || exit 2\nRUSTFLAGS='-C opt-level=3 -C debuginfo=1' cargo build --workspace --all-targets --release > {log} 2>&1\necho \"build exit $?\" >> {log}\necho '{{\"results\": [{{\"source\": {{\"path\": \"'$src'/probe/Cargo.lock\"}}}}]}}'",
        log = log.display()
    ));
    let mut o = s.options();
    o.toolchain = Some(toolchain);
    let r = scan::scan("tehas/tools", &s.clone, &o).unwrap();
    assert_eq!(r.reach_note, None);
    drop(listener);
    let log = std::fs::read_to_string(&log).unwrap();
    Some(Built { s, log, in_netns })
}

/// The variables the probe's build script saw.
fn seen(log: &str) -> BTreeMap<String, String> {
    log.lines()
        .filter_map(|l| l.split_once("warning: probe@0.1.0: env ").map(|(_, kv)| kv))
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

#[test]
fn the_build_runs_without_network() {
    let s = Setup::new();
    s.commit(&DEMO, Some("v1.0.0"));
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_prints(REACH);
    let mut o = s.options();
    let toolchain = fake_toolchain(&s);
    o.toolchain = Some(toolchain.clone());
    scan::scan("tehas/tools", &s.clone, &o).unwrap();

    // The scanner, and the build it runs, get the sandbox: sudo for the
    // one rule, the toolchain first on PATH, cargo told it is offline and
    // given a home of the scan's own that builds from the fetched crates.
    let calls = s.sudo_calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let run = &calls[0];
    assert_eq!(run[..3], ["-n", sandbox::PROGRAM, "sandbox"]);
    let spec = Spec::parse(&run[3..].iter().map(OsString::from).collect::<Vec<_>>()).unwrap();
    assert_eq!(spec.path, Some(toolchain.join("bin")));
    let env: BTreeMap<&str, &str> = spec
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(env["CARGO_NET_OFFLINE"], "true");
    assert_eq!(env["CARGO_ENCODED_RUSTFLAGS"], RUSTFLAGS.join("\x1f"));
    assert_eq!(env["RUSTC_BOOTSTRAP"], "1");
    let home = Path::new(env["CARGO_HOME"]);
    assert!(
        home.starts_with(s.dir.join("patrol/work")),
        "{}",
        home.display()
    );
    // Root makes a network of its own before anything runs.
    let ns = sandbox::namespaces(Path::new(sandbox::PROGRAM), &spec);
    assert_eq!(ns.get_program(), "/usr/bin/unshare");
    assert_eq!(ns.get_args().next().unwrap(), "--net");
    // What the build wrote is removed by the sandbox's user, then the
    // scan's folder is gone.
    let cleanup = &calls[1];
    assert_eq!(cleanup[3..5], ["--", "/usr/bin/find"]);
    assert_eq!(cleanup[cleanup.len() - 3..], ["-mindepth", "1", "-delete"]);
    assert!(!home.exists());

    // The build itself, offline from the fetched crates.
    let Some(b) = build_probe() else { return };
    assert!(b.log.contains("build exit 0"), "{}", b.log);
    let env = seen(&b.log);
    assert_eq!(
        env.get("CARGO_NET_OFFLINE").map(String::as_str),
        Some("true")
    );
    let config = std::fs::read_to_string(
        crates::folder(&b.s.dir.join("patrol"), "tehas/tools").join("fetched.json"),
    )
    .unwrap();
    assert!(config.contains("offline = true"), "{config}");
    if b.in_netns {
        assert!(b.log.contains("net failed"), "{}", b.log);
        assert!(!b.log.contains("net reached"), "{}", b.log);
    }
}

/// The variables a build may see: the sandbox's, the build's, those
/// cargo sets for a build script (with where the system keeps its
/// certificates, which cargo looks up for itself), and OLDPWD from the
/// stand-in scanner's `cd`.
fn allowed(name: &str) -> bool {
    const EXACT: [&str; 19] = [
        "SSL_CERT_DIR",
        "SSL_CERT_FILE",
        "OLDPWD",
        "PATH",
        "HOME",
        "TMPDIR",
        "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
        "RUSTFLAGS",
        "RUSTC_BOOTSTRAP",
        "OUT_DIR",
        "TARGET",
        "HOST",
        "NUM_JOBS",
        "OPT_LEVEL",
        "PROFILE",
        "DEBUG",
        "LD_LIBRARY_PATH",
        "CARGO",
        "PWD",
    ];
    EXACT.contains(&name)
        || ["CARGO_", "RUSTC", "RUSTDOC", "DEP_"]
            .iter()
            .any(|p| name.starts_with(p))
}

const SECRET: &str = "patrol-test-secret-678";

#[test]
fn the_build_sees_no_secrets() {
    // The scan is run by a copy of this test with secrets in its
    // environment, as a workshop's session has them.
    if std::env::var_os("PATROL_SECRET_CHILD").is_none() {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "reach::the_build_sees_no_secrets", "--nocapture"])
            .env("PATROL_SECRET_CHILD", "1")
            .env("GH_TOKEN", SECRET)
            .env("ANTHROPIC_API_KEY", SECRET)
            .env("CARGO_REGISTRY_TOKEN", SECRET)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        // A name that matches no test runs none and passes: the copy must run.
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(" 1 passed;"),
            "the copy ran no test: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        return;
    }

    // The scanner's environment is the sandbox's and the build's.
    let s = Setup::new();
    s.commit(&DEMO, Some("v1.0.0"));
    fetched_at(&s, "tehas/tools", &head(&s));
    s.scanner_prints(REACH);
    let mut o = s.options();
    o.toolchain = Some(fake_toolchain(&s));
    scan::scan("tehas/tools", &s.clone, &o).unwrap();
    let env = s.kept("env");
    assert!(!env.contains(SECRET), "{env}");
    let mut names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_HOME",
            "CARGO_NET_OFFLINE",
            "HOME",
            "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
            "PATH",
            "RUSTC_BOOTSTRAP",
            "TMPDIR"
        ],
        "{env}"
    );
    assert_eq!(s.kept("sudo-env").trim(), "PATH=/usr/bin:/bin");

    // The build: no secret, nothing of the caller's, a home of the
    // sandbox's, and a cargo home with no credentials.
    let Some(b) = build_probe() else { return };
    assert!(b.log.contains("build exit 0"), "{}", b.log);
    assert!(!b.log.contains(SECRET), "{}", b.log);
    let env = seen(&b.log);
    assert!(!env.is_empty(), "{}", b.log);
    let other: Vec<&String> = env.keys().filter(|k| !allowed(k)).collect();
    assert!(other.is_empty(), "{other:?}");
    assert!(env["HOME"].ends_with("/scratch/home"), "{}", env["HOME"]);
    let config = std::fs::read_to_string(
        crates::folder(&b.s.dir.join("patrol"), "tehas/tools").join("fetched.json"),
    )
    .unwrap();
    assert!(!config.contains("token"), "{config}");
}
