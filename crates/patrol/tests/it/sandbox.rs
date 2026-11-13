//! The sandbox's commands, as built. Each step runs as root or makes
//! namespaces, which a test cannot, so the tests read what each would run.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use patrol::sandbox::{self, NOT_MADE, Run, Sandbox, Spec};

fn args(c: &Command) -> Vec<String> {
    c.get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn env(c: &Command) -> Vec<(String, Option<String>)> {
    c.get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect()
}

fn os(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

const DB: &str = "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY=/var/lib/industry-patrol/copy/osv";

#[test]
fn the_scan_asks_sudo_for_the_one_rule() {
    let run = Run {
        program: Path::new("/var/lib/industry-patrol/bin/osv-scanner"),
        args: os(&["scan", "source"]),
        env: vec![(
            "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
            "/var/lib/industry-patrol/copy/osv".into(),
        )],
        path: None,
    };
    let c = Sandbox::workshop().command(&run);
    assert_eq!(c.get_program(), "/usr/bin/sudo");
    assert_eq!(
        args(&c),
        [
            "-n",
            "/usr/local/bin/industry-patrol",
            "sandbox",
            "--env",
            DB,
            "--",
            "/var/lib/industry-patrol/bin/osv-scanner",
            "scan",
            "source"
        ]
    );
    assert_eq!(
        env(&c),
        [("PATH".to_owned(), Some("/usr/bin:/bin".to_owned()))]
    );
}

#[test]
fn the_sudo_rule_is_the_program_and_its_one_verb() {
    let rule = sandbox::sudoers("tehas");
    let lines: Vec<&str> = rule
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    assert_eq!(
        lines,
        ["tehas ALL = (root) NOPASSWD: /usr/local/bin/industry-patrol sandbox *"]
    );
}

#[test]
fn the_request_is_read_strictly() {
    let spec = Spec::parse(&os(&["--env", DB, "--", "/bin/scanner", "a", "--env"])).unwrap();
    assert_eq!(
        spec,
        Spec {
            env: vec![(
                "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY".to_owned(),
                "/var/lib/industry-patrol/copy/osv".to_owned()
            )],
            path: None,
            program: PathBuf::from("/bin/scanner"),
            args: os(&["a", "--env"]),
        }
    );
    for (bad, why) in [
        (&["--", "scanner"][..], "absolute"),
        (&["--", "/bin/a=b"][..], "absolute"),
        (&["--env", "LD_PRELOAD", "--", "/bin/x"][..], "NAME=VALUE"),
        (
            &["--env", "ld_preload=/x", "--", "/bin/x"][..],
            "not a name",
        ),
        (&["--env", "HOME=/root", "--", "/bin/x"][..], "not a name"),
        (&["--env", "PATH=/x", "--", "/bin/x"][..], "not a name"),
        (&["--env", "TMPDIR=/x", "--", "/bin/x"][..], "not a name"),
        (&["--env", "=x", "--", "/bin/x"][..], "not a name"),
        (&["--env", "1A=x", "--", "/bin/x"][..], "not a name"),
        (&["--chdir", "/", "--", "/bin/x"][..], "unknown option"),
        (&["--path", "opt/rust/bin", "--", "/bin/x"][..], "absolute"),
        (&["--path", "/a:/b", "--", "/bin/x"][..], "without :"),
        (
            &["--path", "/a", "--path", "/b", "--", "/bin/x"][..],
            "one absolute",
        ),
        (&["--path"][..], "needs a folder"),
        (&["/bin/x"][..], "unknown option"),
        (&["--env", DB][..], "no -- PROGRAM"),
        (&["--"][..], "no program"),
    ] {
        let e = Spec::parse(&os(bad)).unwrap_err();
        assert!(e.contains(why), "{bad:?}: {e}");
    }
}

/// The toolchain's folder goes before the system's on PATH, and on
/// through the namespaces to the run.
#[test]
fn a_toolchain_folder_goes_first_on_path() {
    let run = Run {
        program: Path::new("/var/lib/industry-patrol/bin/osv-scanner"),
        args: os(&["scan"]),
        env: vec![],
        path: Some(Path::new("/opt/rust/bin")),
    };
    let c = Sandbox::workshop().command(&run);
    assert_eq!(
        args(&c)[3..],
        [
            "--path",
            "/opt/rust/bin",
            "--",
            "/var/lib/industry-patrol/bin/osv-scanner",
            "scan"
        ]
    );
    let raw: Vec<OsString> = c.get_args().skip(3).map(OsString::from).collect();
    let spec = Spec::parse(&raw).unwrap();
    assert_eq!(spec.path, Some(PathBuf::from("/opt/rust/bin")));
    let inside = sandbox::namespaces(Path::new(sandbox::PROGRAM), &spec);
    assert!(
        args(&inside)
            .windows(2)
            .any(|w| w == ["--path", "/opt/rust/bin"])
    );
    let r = sandbox::run(&spec, (998, 997), Path::new(sandbox::HOME));
    assert!(
        args(&r).contains(&"PATH=/opt/rust/bin:/usr/bin:/bin".to_owned()),
        "{:?}",
        args(&r)
    );
}

#[test]
fn root_makes_the_namespaces_with_nothing_of_the_caller() {
    let spec = Spec::parse(&os(&["--env", DB, "--", "/bin/scanner", "x"])).unwrap();
    let c = sandbox::namespaces(Path::new("/usr/local/bin/industry-patrol"), &spec);
    assert_eq!(c.get_program(), "/usr/bin/unshare");
    assert_eq!(
        args(&c),
        [
            "--net",
            "--mount",
            "--propagation",
            "private",
            "--",
            "/usr/local/bin/industry-patrol",
            "sandbox-inside",
            "--env",
            DB,
            "--",
            "/bin/scanner",
            "x"
        ]
    );
    assert_eq!(
        env(&c),
        [("PATH".to_owned(), Some("/usr/bin:/bin".to_owned()))]
    );
}

#[test]
fn only_the_scratch_is_writable() {
    let m = sandbox::mounts(|p| p != Path::new("/run/lock"), (998, 997));
    let m: Vec<Vec<String>> = m
        .iter()
        .map(|a| a.iter().map(|s| s.to_string_lossy().into_owned()).collect())
        .collect();
    let shared = |at: &str| -> Vec<String> {
        [
            "-t",
            "tmpfs",
            "-o",
            "ro,nosuid,nodev,noexec,size=4k",
            "tmpfs",
            at,
        ]
        .map(str::to_owned)
        .to_vec()
    };
    let scratch: Vec<String> = [
        "-t",
        "tmpfs",
        "-o",
        "mode=0700,uid=998,gid=997,nosuid,nodev,noexec,size=256m",
        "tmpfs",
        "/var/lib/patrol-scan",
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(
        m,
        [
            shared("/tmp"),
            shared("/var/tmp"),
            shared("/dev/shm"),
            scratch
        ]
    );
}

#[test]
fn the_run_drops_to_the_user_and_has_four_variables() {
    let spec = Spec::parse(&os(&["--env", DB, "--", "/bin/scanner", "x"])).unwrap();
    let scratch = Path::new(sandbox::HOME);
    let c = sandbox::run(&spec, (998, 997), scratch);
    assert_eq!(c.get_program(), "/usr/bin/setpriv");
    assert_eq!(
        args(&c),
        [
            "--reuid=998",
            "--regid=997",
            "--clear-groups",
            "--inh-caps=-all",
            "--ambient-caps=-all",
            "--bounding-set=-all",
            "--no-new-privs",
            "--",
            "/usr/bin/env",
            "-i",
            "PATH=/usr/bin:/bin",
            "HOME=/var/lib/patrol-scan/home",
            "TMPDIR=/var/lib/patrol-scan/tmp",
            DB,
            "/bin/scanner",
            "x"
        ]
    );
    // setpriv runs as root: it gets no variable at all.
    assert!(env(&c).is_empty(), "{:?}", env(&c));
    assert_eq!(c.get_current_dir(), Some(scratch));
}

#[test]
fn a_bad_request_is_a_sandbox_not_made() {
    assert_eq!(sandbox::outer(&os(&["--", "relative"])), NOT_MADE);
    // Not started through sudo: nothing is run.
    assert_eq!(sandbox::outer(&os(&["--", "/usr/bin/true"])), NOT_MADE);
    assert_eq!(
        sandbox::inside(&os(&["--env", "HOME=/x", "--", "/bin/x"])),
        NOT_MADE
    );
}

#[test]
fn visudo_reads_the_sudo_rule() {
    // visudo comes with sudo; a machine without it has nothing to check.
    let visudo = Path::new("/usr/sbin/visudo");
    if !visudo.exists() {
        return;
    }
    let d = testing::TestDir::new("patrol-sudoers");
    let at = d.join("industry-patrol");
    std::fs::write(&at, sandbox::sudoers("tehas")).unwrap();
    let out = Command::new(visudo).arg("-cf").arg(&at).output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
