//! One scan, end to end, with a stand-in scanner and a stand-in sandbox that
//! only runs what it is given. Every way it can fail stops it before it
//! reports anything.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{NOW, synced};
use patrol::sandbox::Sandbox;
use patrol::scan::{self, Options, lockfiles, newest_release};
use patrol::{Binary, MAX_AGE, sha256_hex};
use testing::TestDir;

const OUTPUT: &str = include_str!("fixtures/osv-scanner-output.json");

/// Runs what follows `--`, with the environment it was given: the shell's
/// own PWD is taken out again, as bubblewrap adds none.
const PASS_THROUGH: &str = "#!/bin/sh\nunset PWD OLDPWD\nwhile [ \"$#\" -gt 0 ] && [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n";

struct Setup {
    dir: TestDir,
    clone: PathBuf,
    scanner: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let dir = TestDir::new("patrol-scan");
        let clone = dir.join("clone");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q", "-b", "main"]);
        synced(&dir.join("patrol"), NOW - 3600);
        testing::write_exe(&dir.join("sandbox"), PASS_THROUGH);
        let scanner = dir.join("patrol/bin/osv-scanner");
        let s = Setup {
            dir,
            clone,
            scanner,
        };
        s.scanner_says(&format!(
            "cat <<'JSON' | sed \"s#@SRC@#$last#g\"\n{OUTPUT}\nJSON\nexit 1"
        ));
        s
    }

    /// The stand-in scanner: it keeps its environment and arguments as it
    /// got them, then runs `body`, with `$last` its last argument.
    fn scanner_says(&self, body: &str) {
        let kept = self.dir.join("kept");
        testing::write_exe(
            &self.scanner,
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do last=$a; done\nmkdir -p {k}\ntr '\\0' '\\n' < /proc/$$/environ > {k}/env\nprintf '%s\\n' \"$@\" > {k}/args\n{body}\n",
                k = kept.display()
            ),
        );
    }

    fn commit(&self, files: &[(&str, &str)], tag: Option<&str>) {
        for (p, text) in files {
            let at = self.clone.join(p);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        git(&self.clone, &["add", "-A"]);
        git(
            &self.clone,
            &["commit", "-q", "--allow-empty", "-m", "change"],
        );
        if let Some(t) = tag {
            git(&self.clone, &["tag", t]);
        }
    }

    fn options(&self) -> Options {
        Options {
            dir: self.dir.join("patrol"),
            scanner: Binary {
                path: self.scanner.clone(),
                sha256: patrol::sha256_file(&self.scanner).unwrap(),
            },
            sandbox: Sandbox {
                program: self.dir.join("sandbox"),
                hide: Vec::new(),
            },
            now: NOW,
        }
    }

    fn ran(&self) -> bool {
        self.dir.join("kept/args").exists()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=tehas",
            "-c",
            "user.email=tehas@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

const LOCKS: [(&str, &str); 4] = [
    ("Cargo.lock", "version = 4\n"),
    ("host/package-lock.json", "{\"lockfileVersion\": 3}\n"),
    ("pi/bun.lockb", "binary\n"),
    ("host/node_modules/x/package-lock.json", "{}\n"),
];

#[test]
fn an_unread_lockfile_is_not_covered() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    let r = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap();
    let read: Vec<&str> = r.lockfiles.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(read, ["Cargo.lock", "host/package-lock.json"]);
    assert_eq!(r.lockfiles[0].sha256, sha256_hex(b"version = 4\n"));
    assert_eq!(r.not_covered, ["pi/bun.lockb"]);
    assert_eq!(r.copy_synced_at, NOW - 3600);

    let c = &r.candidates;
    assert_eq!(c.len(), 2);
    assert_eq!(
        (c[0].advisory.as_str(), c[0].lockfile.as_str()),
        ("RUSTSEC-2024-0421", "Cargo.lock")
    );
    assert_eq!(
        (c[1].advisory.as_str(), c[1].lockfile.as_str()),
        ("GHSA-xvch-5gv4-984h", "host/package-lock.json")
    );
    // CVE-2021-44906 is in the copy's KEV.
    assert!(!c[0].severity_inputs.kev);
    assert!(c[1].severity_inputs.kev);
}

#[test]
fn the_scan_reads_the_newest_tag() {
    let s = Setup::new();
    s.commit(&[("Cargo.lock", "at 0.9\n")], Some("v0.9.0"));
    s.commit(&[("Cargo.lock", "at 0.10\n")], Some("v0.10.0"));
    s.commit(&[("Cargo.lock", "after 0.10\n")], Some("v0.11.0-rc.1"));
    s.commit(&[("Cargo.lock", "on main\n")], None);
    let tagged = git(&s.clone, &["rev-parse", "v0.10.0^{commit}"]);
    let before = (
        git(&s.clone, &["show-ref"]),
        git(&s.clone, &["rev-parse", "HEAD"]),
    );
    s.scanner_says("echo '{\"results\": [{\"source\": {\"path\": \"'$last'/Cargo.lock\"}}]}'");

    let r = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap();
    assert_eq!(r.reference, "v0.10.0");
    assert_eq!(r.commit, tagged.trim());
    assert_eq!(r.lockfiles[0].sha256, sha256_hex(b"at 0.10\n"));
    assert!(r.candidates.is_empty());
    // It never writes to the clone: the files, refs and HEAD are as they were.
    assert_eq!(
        std::fs::read_to_string(s.clone.join("Cargo.lock")).unwrap(),
        "on main\n"
    );
    assert_eq!(git(&s.clone, &["status", "--porcelain"]), "");
    assert_eq!(
        (
            git(&s.clone, &["show-ref"]),
            git(&s.clone, &["rev-parse", "HEAD"])
        ),
        before
    );
}

#[test]
fn without_a_release_tag_the_scan_reads_the_default_branch() {
    let s = Setup::new();
    s.commit(&[("Cargo.lock", "on main\n")], Some("nightly"));
    s.scanner_says("echo '{\"results\": [{\"source\": {\"path\": \"'$last'/Cargo.lock\"}}]}'");
    let r = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap();
    assert_eq!(r.reference, "HEAD");
    assert_eq!(r.commit, git(&s.clone, &["rev-parse", "HEAD"]).trim());
}

#[test]
fn newest_release_picks_by_version() {
    assert_eq!(
        newest_release(&[
            "v0.9.0",
            "v0.10.0",
            "v0.11.0-rc.1",
            "nightly",
            "v1.0",
            "0.2.0"
        ]),
        Some("v0.10.0".to_owned())
    );
    assert_eq!(newest_release(&["nightly", "release-1"]), None);
    assert_eq!(newest_release(&[]), None);
}

#[test]
fn lockfiles_are_found_by_name() {
    assert_eq!(
        lockfiles(&[
            "Cargo.lock",
            "Cargo.toml",
            "console/Cargo.lock",
            "host/web/package-lock.json",
            "host/node_modules/a/package-lock.json",
            "bun.lock",
            "old/bun.lockb",
            "yarn.lock",
            "x/pnpm-lock.yaml",
            "npm-shrinkwrap.json",
            "docs/Cargo.lock.md",
        ]),
        [
            "Cargo.lock",
            "console/Cargo.lock",
            "host/web/package-lock.json",
            "bun.lock",
            "old/bun.lockb",
            "yarn.lock",
            "x/pnpm-lock.yaml",
            "npm-shrinkwrap.json",
        ]
    );
}

#[test]
fn no_lockfile_stops_the_scan() {
    let s = Setup::new();
    s.commit(
        &[
            ("README.md", "no lockfile\n"),
            ("node_modules/a/package-lock.json", "{}\n"),
        ],
        Some("v1.0.0"),
    );
    let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
    assert!(why.contains("no lockfile at v1.0.0"), "{why}");
    assert!(!s.ran());
}

/// The scanner read nothing it was given: no lockfile it reads.
#[test]
fn no_lockfile_the_scanner_reads_stops_the_scan() {
    let s = Setup::new();
    s.commit(&[("bun.lockb", "binary\n")], Some("v1.0.0"));
    s.scanner_says("echo '{\"results\": []}'");
    let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
    assert!(
        why.contains("read none of tehas/tools's lockfiles (bun.lockb)"),
        "{why}"
    );
}

#[test]
fn the_scan_environment_is_empty() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    scan::scan("tehas/tools", &s.clone, &s.options()).unwrap();
    let env = std::fs::read_to_string(s.dir.join("kept/env")).unwrap();
    let mut names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "HOME",
            "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
            "PATH",
            "TMPDIR"
        ],
        "{env}"
    );
    let value = |k: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .unwrap()
            .to_owned()
    };
    assert_eq!(value("PATH"), "/usr/bin:/bin");
    assert_eq!(
        value("OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY"),
        s.dir.join("patrol/copy/osv").display().to_string()
    );
    assert!(value("HOME").ends_with("/scratch/home"));
    assert!(value("TMPDIR").ends_with("/scratch/tmp"));

    let args = std::fs::read_to_string(s.dir.join("kept/args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(
        args[..7],
        [
            "scan",
            "source",
            "--offline",
            "--all-packages",
            "--format",
            "json",
            "--recursive"
        ]
    );
    // The scan's own folder, gone once the scan is done.
    assert!(args[7].ends_with("/src"));
    assert!(!Path::new(args[7]).exists());
}

#[test]
fn a_wrong_sha256_stops_the_scan() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    let mut o = s.options();
    o.scanner.sha256 = sha256_hex(b"another build");
    let why = scan::scan("tehas/tools", &s.clone, &o).unwrap_err();
    assert!(why.contains("is not the pinned"), "{why}");
    assert!(!s.ran());
}

#[test]
fn a_missing_scanner_stops_the_scan() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    let o = s.options();
    std::fs::remove_file(&s.scanner).unwrap();
    let why = scan::scan("tehas/tools", &s.clone, &o).unwrap_err();
    assert!(why.contains("osv-scanner: missing"), "{why}");
}

#[test]
fn a_copy_over_seven_days_stops() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    synced(&s.dir.join("patrol"), NOW - MAX_AGE - 1);
    let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
    assert!(why.contains("over the limit of 7"), "{why}");
    assert!(why.contains("industry-patrol sync"), "{why}");
    assert!(!s.ran());

    synced(&s.dir.join("patrol"), NOW - MAX_AGE);
    assert!(scan::scan("tehas/tools", &s.clone, &s.options()).is_ok());
}

#[test]
fn a_missing_copy_stops_the_scan() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    std::fs::remove_dir_all(s.dir.join("patrol/copy")).unwrap();
    let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
    assert!(why.contains("no advisory copy"), "{why}");
    assert!(!s.ran());
}

#[test]
fn a_scanner_error_reports_nothing() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    for (body, says) in [
        (
            "echo 'could not load db for npm ecosystem' >&2\nexit 127",
            "exit 127",
        ),
        ("echo 'No package sources found' >&2\nexit 128", "exit 128"),
        ("kill -9 $$", "killed"),
    ] {
        s.scanner_says(body);
        let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
        assert!(why.contains(says), "{body}: {why}");
    }
}

#[test]
fn an_unparsed_output_stops_the_scan() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    for body in [
        "echo 'no issues found'\nexit 0",
        "exit 0",
        "echo '{\"results\": {}}'\nexit 1",
    ] {
        s.scanner_says(body);
        let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
        assert!(why.contains("does not read"), "{body}: {why}");
    }
}

#[test]
fn a_sandbox_that_cannot_be_made_stops_the_scan() {
    let s = Setup::new();
    s.commit(&LOCKS, Some("v1.0.0"));
    let mut o = s.options();
    o.sandbox.program = s.dir.join("no-such-sandbox");
    let why = scan::scan("tehas/tools", &s.clone, &o).unwrap_err();
    assert!(why.contains("the sandbox cannot be made"), "{why}");

    // bubblewrap that cannot make its namespaces exits 1 with nothing on
    // its output, which is not "nothing found".
    testing::write_exe(
        &s.dir.join("sandbox"),
        "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n",
    );
    let why = scan::scan("tehas/tools", &s.clone, &s.options()).unwrap_err();
    assert!(why.contains("does not read"), "{why}");
    assert!(why.contains("uid map"), "{why}");
    assert!(!s.ran());
}

#[test]
fn the_sandbox_hides_before_it_shows_the_inputs() {
    let d = TestDir::new("patrol-sandbox");
    let hidden = d.join("home");
    std::fs::create_dir_all(&hidden).unwrap();
    let sb = Sandbox {
        program: PathBuf::from("/usr/bin/bwrap"),
        hide: vec![hidden.clone(), d.join("not-there")],
    };
    let input = hidden.join("work/src");
    let scratch = d.join("scratch");
    let run = patrol::sandbox::Run {
        program: Path::new("/usr/bin/true"),
        args: vec!["x".into()],
        read_only: vec![&input],
        scratch: &scratch,
        env: vec![("OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY", "/db".into())],
    };
    let c = sb.command(&run);
    let args: Vec<String> = c
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let at = |s: &str| args.iter().position(|a| a == s).unwrap();
    assert!(args.starts_with(&["--unshare-all".to_owned()]), "{args:?}");
    assert!(args.contains(&"--die-with-parent".to_owned()));
    let hide = args
        .iter()
        .position(|a| *a == hidden.display().to_string())
        .unwrap();
    assert_eq!(args[hide - 1], "--tmpfs");
    assert!(!args.contains(&d.join("not-there").display().to_string()));
    assert!(hide < at("--ro-bind") || args[at("--ro-bind") + 1] == "/");
    let shown = args
        .iter()
        .position(|a| *a == input.display().to_string())
        .unwrap();
    assert!(shown > hide, "{args:?}");
    assert_eq!(&args[at("--") + 1..], ["/usr/bin/true", "x"]);
}
