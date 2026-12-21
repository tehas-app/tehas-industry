//! The `MW_*` words the skill's `mw-env.sh` checks against their owners in
//! Rust: settings' `reserved`, the memory's `stale_hours_ok` and the reach
//! words of `LESSON_SETTINGS`. Rust owns the grammar; each case runs through
//! the script and through its owner, which must agree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use millwright::mem;
use testing::TestDir;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/mw-env.sh")
}

/// `bash -c '. mw-env.sh; <line>'` with nothing inherited but `vars`.
fn sourced(dir: &Path, line: &str, vars: &[(&str, &str)]) -> Output {
    Command::new("bash")
        .arg("-c")
        .arg(format!(". \"$0\"; {line}"))
        .arg(script())
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .envs(vars.iter().copied())
        .output()
        .unwrap()
}

/// What `mw_reserved_expand` prints for `words`, or None when it refuses
/// them.
fn expanded(dir: &Path, words: &str) -> Option<BTreeSet<u64>> {
    let o = sourced(dir, "mw_reserved_expand", &[("MW_RESERVED", words)]);
    o.status.success().then(|| {
        String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .map(|l| l.parse().unwrap())
            .collect()
    })
}

#[test]
fn mw_reserved_expand_reads_as_settings_reserved() {
    let dir = TestDir::new("mw-env-reserved");
    // The widest range either takes, and one past it: the cap is the
    // script's and settings', and a case on each side holds the two equal.
    let max = 10_000;
    let mut cases: Vec<String> = [
        "",
        "5",
        "51 250-257",
        "1 2-4 7 3",
        "3-1",
        "4-4",
        "0",
        "01",
        "1-02",
        "123456789",
        "1234567890",
        "1-",
        "-1",
        "1--2",
        "1-2-3",
        "a",
        "5 x",
        "1.5",
    ]
    .map(str::to_owned)
    .into();
    cases.push(format!("1-{max}"));
    cases.push(format!("1-{}", max + 1));
    cases.push(format!("{}-{}", 900_000_000 - max + 1, 900_000_000));
    for words in &cases {
        assert_eq!(
            expanded(&dir, words),
            settings::reserved(words).ok(),
            "MW_RESERVED={words:?}"
        );
    }
}

/// `mw_load` over one factory file holding `lines`: 0, or 78 with what it
/// said.
fn loaded(dir: &Path, lines: &str) -> Output {
    let file = dir.join("factory.env");
    std::fs::write(
        &file,
        format!("MW_INDUSTRY=i\nMW_FACTORY=f\nMW_ADAPTER=tehas\nMW_REPO=o/r\n{lines}"),
    )
    .unwrap();
    sourced(
        dir,
        "mw_load",
        &[("MW_FACTORY_FILE", file.to_str().unwrap())],
    )
}

fn said(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// The chat exports its own factory's repositories. A load of another factory
/// takes none of them: that factory's files alone name its repositories, and a
/// file with no `MW_REPO` is refused.
#[test]
fn mw_load_takes_no_repository_from_the_environment() {
    let dir = TestDir::new("mw-env-repos");
    let file = dir.join("factory.env");
    let load = |lines: &str| {
        std::fs::write(
            &file,
            format!("MW_INDUSTRY=i\nMW_FACTORY=f\nMW_ADAPTER=tehas\n{lines}"),
        )
        .unwrap();
        sourced(
            &dir,
            "mw_load && env | grep -E '^MW_(REPO|BACKLOG|COMPONENTS)=' | sort",
            &[
                ("MW_FACTORY_FILE", file.to_str().unwrap()),
                ("MW_REPO", "chat/r"),
                ("MW_BACKLOG", "chat/backlog"),
                ("MW_COMPONENTS", "a=chat/a"),
            ],
        )
    };
    let o = load("MW_REPO=o/r\n");
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "MW_REPO=o/r\n",
        "{}",
        said(&o)
    );
    let o = load("MW_REPO=o/r\nMW_BACKLOG=o/b\nMW_COMPONENTS=a=o/a\n");
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "MW_BACKLOG=o/b\nMW_COMPONENTS=a=o/a\nMW_REPO=o/r\n"
    );
    let o = load("");
    assert_eq!(o.status.code(), Some(78), "{}", said(&o));
    assert!(said(&o).contains("does not set MW_REPO"), "{}", said(&o));
}

#[test]
fn mw_load_takes_the_stale_hours_stale_hours_ok_takes() {
    let dir = TestDir::new("mw-env-stale");
    for hours in [
        "1", "9", "12", "99", "100", "720", "0", "00", "012", "721", "999", "1000", "-1", "1.5",
        "x", "12h", " 12",
    ] {
        let o = loaded(&dir, &format!("MW_STALE_HOURS='{hours}'\n"));
        let ok = mem::stale_hours_ok(hours);
        assert_eq!(
            o.status.success(),
            ok,
            "MW_STALE_HOURS={hours:?}: {}",
            said(&o)
        );
        if !ok {
            assert_eq!(o.status.code(), Some(78), "{hours:?}");
            assert!(
                said(&o).contains("MW_STALE_HOURS"),
                "{hours:?}: {}",
                said(&o)
            );
        }
    }
    // Unset, both read the same default, and it is one the rule takes.
    assert!(mem::stale_hours_ok(mem::STALE_HOURS));
    let o = loaded(&dir, "");
    assert!(o.status.success(), "{}", said(&o));
    let env = std::fs::read_to_string(script()).unwrap();
    assert!(
        env.contains(&format!("${{MW_STALE_HOURS:-{}}}", mem::STALE_HOURS)),
        "mw-env.sh defaults MW_STALE_HOURS to another value than {}",
        mem::STALE_HOURS
    );
}

#[test]
fn mw_load_takes_the_reach_words_of_lesson_settings() {
    let dir = TestDir::new("mw-env-reach");
    let (_, default, words) = mem::LESSON_SETTINGS
        .iter()
        .find(|(key, _, _)| *key == "MW_REACH")
        .expect("MW_REACH in LESSON_SETTINGS");
    for reach in ["ssh", "mcp", "SSH", "Mcp", "http", "ssh mcp", "x"] {
        let o = loaded(&dir, &format!("MW_REACH='{reach}'\n"));
        let ok = words.contains(&reach);
        assert_eq!(o.status.success(), ok, "MW_REACH={reach:?}: {}", said(&o));
        if !ok {
            assert_eq!(o.status.code(), Some(78), "{reach:?}");
            assert!(said(&o).contains("MW_REACH"), "{reach:?}: {}", said(&o));
        }
    }
    assert!(words.contains(default));
    let o = loaded(&dir, "");
    assert!(o.status.success(), "{}", said(&o));
    let env = std::fs::read_to_string(script()).unwrap();
    assert!(
        env.contains(&format!("${{MW_REACH:-{default}}}")),
        "mw-env.sh defaults MW_REACH to another value than {default}"
    );
}
