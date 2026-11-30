//! A variable whose name or value is not Unicode, read by the verbs that
//! read the whole environment (`factory`, `industry`, `audit-agent`).
//! `std::env::vars` panicked on one and printed its name or value in the
//! panic message, where a pass's transcript keeps it. One that is not the
//! millwright's is left out, so they run as they would without it. One whose
//! name starts with `MW_` is a setting that would read as unset, so it stops
//! the verb with 78, naming the variable but never printing a value.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Output};

use testing::TestDir;

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");

/// The bytes no output may hold: the tail of the first value below, and a
/// part of the second name, which std printed for a name that is not
/// Unicode.
const MARKS: [&[u8]; 2] = [b"value-not-unicode-0123", b"name-not-unicode-4567"];

/// A secret-named variable whose value is not Unicode, and one whose name
/// is not, neither of them the millwright's.
fn not_unicode(cmd: &mut Command) -> &mut Command {
    cmd.env(
        "HARNESS_SECRET_TOKEN",
        OsStr::from_bytes(b"ghs_\xff\xfevalue-not-unicode-0123"),
    )
    .env(
        OsStr::from_bytes(b"HARNESS_\xff_name-not-unicode-4567"),
        "ghs_name-value",
    )
}

fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The run with the two variables did not panic, printed neither, and ended
/// as the run without them did.
fn same_as_without_them(with: &Output, without: &Output) {
    let err = String::from_utf8_lossy(&with.stderr);
    assert!(!err.contains("panicked"), "no panic: {with:?}");
    for m in MARKS {
        assert!(
            !holds(&with.stderr, m),
            "stderr holds a name or value: {with:?}"
        );
        assert!(
            !holds(&with.stdout, m),
            "stdout holds a name or value: {with:?}"
        );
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
    same_as_without_them(&with, &without);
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
    same_as_without_them(&with, &without);
}

/// The audit reads the whole environment for the paths it covers over. One
/// that is not Unicode, in a variable that is not the millwright's, is still
/// covered: a clone that holds it is refused.
#[test]
fn an_audit_covers_a_path_that_is_not_unicode_and_prints_no_name_or_value() {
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
        .env("HARNESS_KEY_FILE", OsStr::from_bytes(&key))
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
    same_as_without_them(&with, &without);
}

/// The run stopped with 78 on a setting that is not Unicode: stderr names
/// it, holds no byte of its value, and the run did not panic.
fn stopped_naming(verb: &str, out: &Output, name: &str, value_mark: &[u8]) {
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{verb}: {out:?}");
    assert!(!err.contains("panicked"), "{verb}: no panic: {out:?}");
    assert!(err.contains(name), "{verb}: stderr names {name}: {out:?}");
    assert!(err.contains("not UTF-8"), "{verb}: {out:?}");
    assert!(
        !holds(&out.stderr, value_mark),
        "{verb}: stderr holds a value: {out:?}"
    );
    assert!(
        !holds(&out.stdout, value_mark),
        "{verb}: stdout holds a value: {out:?}"
    );
}

/// The three verbs, each with the settings that take it past its own
/// checks, as in the tests above.
fn each_verb(dir: &TestDir, run: impl Fn(Command, &str)) {
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts");
    let conf = dir.join("conf");
    let home = dir.join("home");
    let clone = dir.join("clone");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(clone.join(".git")).unwrap();
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    let factory: [(&str, &OsStr); 4] = [
        ("MW_FACTORY", "f1".as_ref()),
        ("MW_REPO", "o/r".as_ref()),
        ("MW_ADAPTER", "tehas".as_ref()),
        ("MW_DISK_FLOOR_BYTES", "1".as_ref()),
    ];
    run(base(&["factory", "no-such-verb"], &factory), "factory");
    let industry: [(&str, &OsStr); 2] = [
        ("MW_SCRIPTS_DIR", scripts.as_os_str()),
        ("MW_CONFIG_DIR", conf.as_os_str()),
    ];
    run(base(&["industry", "status", "i1"], &industry), "industry");
    let audit: [(&str, &OsStr); 2] = [
        ("HOME", home.as_os_str()),
        ("MW_AUDIT_AGENT", "true".as_ref()),
    ];
    let args = [
        "audit-agent",
        clone.to_str().unwrap(),
        brief.to_str().unwrap(),
    ];
    run(base(&args, &audit), "audit-agent");
}

/// A key that is not UTF-8, read as unset, would let ssh run without it:
/// each verb that reads the whole environment stops instead.
#[test]
fn a_setting_whose_value_is_not_unicode_stops_each_verb_naming_it() {
    let dir = TestDir::new("mw-env-mw-value");
    each_verb(&dir, |mut cmd, verb| {
        let out = cmd
            .env(
                "MW_SSH_KEY",
                OsStr::from_bytes(b"/k/\xff\xfevalue-not-unicode-0123"),
            )
            .output()
            .unwrap();
        stopped_naming(verb, &out, "MW_SSH_KEY", MARKS[0]);
    });
}

#[test]
fn a_setting_whose_name_is_not_unicode_stops_each_verb_naming_it() {
    let dir = TestDir::new("mw-env-mw-name");
    each_verb(&dir, |mut cmd, verb| {
        let out = cmd
            .env(
                OsStr::from_bytes(b"MW_REACH_\xff"),
                "value-of-a-bad-name-89",
            )
            .output()
            .unwrap();
        stopped_naming(verb, &out, "MW_REACH_", b"value-of-a-bad-name-89");
    });
}

/// The pure part: a pair that is not the millwright's is left out, one
/// that is stops the read with its name, read lossily.
#[test]
fn only_pairs_whose_name_and_value_are_unicode_are_kept() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let os = |b: &[u8]| OsString::from_vec(b.to_vec());
    let kept = millwright::unicode_vars([
        (os(b"MW_FACTORY"), os(b"f1")),
        (os(b"HARNESS_SECRET_TOKEN"), os(b"ghs_\xff")),
        (os(b"BAD_\xff"), os(b"v")),
        (os(b"LANG"), os("C.UTF-8 \u{e4}".as_bytes())),
    ])
    .unwrap();
    assert_eq!(
        kept,
        [
            ("MW_FACTORY".to_owned(), "f1".to_owned()),
            ("LANG".to_owned(), "C.UTF-8 \u{e4}".to_owned()),
        ]
    );
    let stop = millwright::unicode_vars([
        (os(b"MW_FACTORY"), os(b"f1")),
        (os(b"MW_SSH_KEY"), os(b"/k/\xffsecret")),
    ])
    .unwrap_err();
    assert_eq!(stop.name(), "MW_SSH_KEY");
    let said = stop.to_string();
    assert!(said.contains("\"MW_SSH_KEY\" is not UTF-8"), "{said}");
    assert!(!said.contains("secret"), "{said}");
    let stop = millwright::unicode_vars([(os(b"MW_\xff\nX"), os(b"v"))]).unwrap_err();
    assert_eq!(stop.name(), "MW_\u{fffd}\nX");
    // The name is quoted with its line break escaped, so it cannot forge a
    // line of its own.
    assert!(!stop.to_string().contains('\n'), "{stop}");
    // Only a name that starts with MW_ in capitals is the millwright's.
    assert!(millwright::unicode_vars([(os(b"mw_x"), os(b"\xff"))]).is_ok());
}
