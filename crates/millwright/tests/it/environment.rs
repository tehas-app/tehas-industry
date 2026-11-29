//! A variable whose name or value is not Unicode: the verbs that read the
//! whole environment (`factory`, `industry`, `audit-agent`) leave it out, so
//! they run as they would without it. `std::env::vars` panicked on one and
//! printed the value in the panic message, where a pass's transcript keeps it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Output};

use testing::TestDir;

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");

/// The bytes no output may hold: the tail of each value below.
const MARKS: [&[u8]; 2] = [b"value-not-unicode-0123", b"name-not-unicode-4567"];

/// A secret-named variable whose value is not Unicode, and one whose name
/// is not.
fn not_unicode(cmd: &mut Command) -> &mut Command {
    cmd.env(
        "MW_SECRET_TOKEN",
        OsStr::from_bytes(b"ghs_\xff\xfevalue-not-unicode-0123"),
    )
    .env(
        OsStr::from_bytes(b"HARNESS_\xff_TOKEN"),
        "ghs_name-not-unicode-4567",
    )
}

fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The run with the two variables did not panic, printed neither, and ended
/// as the run without them did.
fn same_without_the_value(with: &Output, without: &Output) {
    let err = String::from_utf8_lossy(&with.stderr);
    assert!(!err.contains("panicked"), "no panic: {with:?}");
    for m in MARKS {
        assert!(!holds(&with.stderr, m), "stderr holds a value: {with:?}");
        assert!(!holds(&with.stdout, m), "stdout holds a value: {with:?}");
    }
    assert_eq!(with.status.code(), without.status.code(), "{with:?}");
    assert_eq!(with.stderr, without.stderr, "{with:?}");
}

fn base(args: &[&str], env: &[(&str, &OsStr)]) -> Command {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(env.iter().copied());
    cmd
}

#[test]
fn a_factory_verb_reads_its_settings_past_a_variable_that_is_not_unicode() {
    let env: [(&str, &OsStr); 4] = [
        ("MW_FACTORY", "f1".as_ref()),
        ("MW_REPO", "o/r".as_ref()),
        ("MW_ADAPTER", "tehas".as_ref()),
        ("MW_DISK_FLOOR_BYTES", "1".as_ref()),
    ];
    let args = ["factory", "no-such-verb"];
    let without = base(&args, &env).output().unwrap();
    // Past the settings check, so the Unicode settings were read.
    assert_eq!(without.status.code(), Some(64), "{without:?}");
    let with = not_unicode(&mut base(&args, &env)).output().unwrap();
    same_without_the_value(&with, &without);
}

#[test]
fn the_industry_sweep_reads_its_settings_past_a_variable_that_is_not_unicode() {
    let dir = TestDir::new("mw-env-industry");
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts");
    let conf = dir.join("conf");
    std::fs::create_dir_all(&conf).unwrap();
    let env: [(&str, &OsStr); 2] = [
        ("MW_SCRIPTS_DIR", scripts.as_os_str()),
        ("MW_CONFIG_DIR", conf.as_os_str()),
    ];
    let args = ["industry", "status", "i1"];
    let without = base(&args, &env).output().unwrap();
    // Past MW_SCRIPTS_DIR (78 without it) to an empty folder: no factory read.
    assert_eq!(without.status.code(), Some(1), "{without:?}");
    let with = not_unicode(&mut base(&args, &env)).output().unwrap();
    same_without_the_value(&with, &without);
}

/// The audit reads the whole environment for the paths it covers over. One
/// that is not Unicode is still covered: a clone that holds it is refused.
#[test]
fn an_audit_covers_a_path_that_is_not_unicode_and_prints_no_value() {
    let dir = TestDir::new("mw-env-audit");
    let home = dir.join("home");
    let clone = dir.join("clone");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(clone.join(".git")).unwrap();
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    let mut key = clone.as_os_str().as_bytes().to_vec();
    key.extend_from_slice(b"/key-\xff");
    let env: [(&str, &OsStr); 2] = [
        ("HOME", home.as_os_str()),
        ("MW_AUDIT_AGENT", "true".as_ref()),
    ];
    let args = [
        "audit-agent",
        clone.to_str().unwrap(),
        brief.to_str().unwrap(),
    ];

    let out = base(&args, &env)
        .env("MW_CHAT_KEY_FILE", OsStr::from_bytes(&key))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("an audit reads a clone of its own"),
        "{out:?}"
    );

    // A clone that holds the home is refused before anything starts, with
    // or without the two variables.
    let args = [
        "audit-agent",
        home.to_str().unwrap(),
        brief.to_str().unwrap(),
    ];
    std::fs::create_dir_all(home.join(".git")).unwrap();
    let without = base(&args, &env).output().unwrap();
    assert_eq!(without.status.code(), Some(64), "{without:?}");
    let with = not_unicode(&mut base(&args, &env)).output().unwrap();
    same_without_the_value(&with, &without);
}

#[test]
fn only_pairs_whose_name_and_value_are_unicode_are_kept() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let os = |b: &[u8]| OsString::from_vec(b.to_vec());
    let kept: Vec<(String, String)> = millwright::environment::unicode([
        (os(b"MW_FACTORY"), os(b"f1")),
        (os(b"MW_SECRET_TOKEN"), os(b"ghs_\xff")),
        (os(b"BAD_\xff"), os(b"v")),
        (os(b"LANG"), os("C.UTF-8 \u{e4}".as_bytes())),
    ])
    .collect();
    assert_eq!(
        kept,
        [
            ("MW_FACTORY".to_owned(), "f1".to_owned()),
            ("LANG".to_owned(), "C.UTF-8 \u{e4}".to_owned()),
        ]
    );
}
