//! `scripts/pseudonym`, a stable private pseudonym for a real name, run as
//! callers run it. The picks for a fixed salt are what the bash script gave
//! before the move, so a table made then stays right.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use testing::TestDir;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/pseudonym")
}

const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn home() -> TestDir {
    let dir = TestDir::new("mw-pseudonym");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_industry-millwright"),
        dir.join("bin/industry-millwright"),
    )
    .unwrap();
    dir
}

fn salted() -> TestDir {
    let dir = home();
    std::fs::create_dir_all(dir.join(".config/millwright")).unwrap();
    std::fs::write(dir.join(".config/millwright/pseudonym.salt"), SALT).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(script())
        .args(args)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/local/bin:/usr/bin:/bin", dir.join("bin").display()),
        )
        .env("HOME", dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let o = run(dir, args);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn table(dir: &Path) -> PathBuf {
    dir.join(".local/share/millwright/pseudonyms.tsv")
}

#[test]
fn a_name_keeps_the_pseudonym_the_bash_script_gave_it() {
    let dir = salted();
    assert_eq!(ok(&dir, &["tehas"]), "mighty-tiger\n");
    assert_eq!(
        ok(&dir, &["  Tehas", "  Lab "]),
        "vivid-moose\n",
        "case and spaces do not make another name"
    );
    assert_eq!(ok(&dir, &["Acme Corp"]), "eager-heron\n");
    assert_eq!(
        ok(&dir, &["TEHAS"]),
        "mighty-tiger\n",
        "the same name again"
    );
    assert_eq!(
        std::fs::read_to_string(table(&dir)).unwrap(),
        "tehas\tmighty-tiger\ntehas lab\tvivid-moose\nacme corp\teager-heron\n"
    );
    assert_eq!(
        ok(&dir, &["list"]),
        "tehas\tmighty-tiger\ntehas lab\tvivid-moose\nacme corp\teager-heron\n"
    );
}

#[test]
fn the_table_wins_over_the_pick() {
    let dir = salted();
    std::fs::create_dir_all(table(&dir).parent().unwrap()).unwrap();
    std::fs::write(table(&dir), "tehas\tcalm-otter\n").unwrap();
    assert_eq!(ok(&dir, &["tehas"]), "calm-otter\n");
}

#[test]
fn a_pick_another_name_holds_is_numbered() {
    let dir = salted();
    std::fs::create_dir_all(table(&dir).parent().unwrap()).unwrap();
    std::fs::write(table(&dir), "other\tmighty-tiger\nthird\tmighty-tiger-2\n").unwrap();
    assert_eq!(ok(&dir, &["tehas"]), "mighty-tiger-3\n");
}

#[test]
fn the_salt_and_table_are_made_private_on_first_use() {
    let dir = home();
    let first = ok(&dir, &["tehas"]);
    let salt = dir.join(".config/millwright/pseudonym.salt");
    let s = std::fs::read_to_string(&salt).unwrap();
    assert_eq!(s.len(), 64, "{s:?}");
    assert!(
        s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    for p in [&salt, &table(&dir)] {
        let mode = std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{}", p.display());
    }
    assert_eq!(ok(&dir, &["tehas"]), first, "the salt is kept");
}

#[test]
fn the_places_move_with_the_settings() {
    let dir = home();
    let conf = dir.join("conf");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(conf.join("pseudonym.salt"), SALT).unwrap();
    let o = Command::new(script())
        .arg("tehas")
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/local/bin:/usr/bin:/bin", dir.join("bin").display()),
        )
        .env("HOME", &dir)
        .env("MW_CONFIG_DIR", &conf)
        .env("MW_PSEUDONYMS", dir.join("t/names.tsv"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "mighty-tiger\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("t/names.tsv")).unwrap(),
        "tehas\tmighty-tiger\n"
    );
}

#[test]
fn list_with_no_table_prints_nothing() {
    let dir = home();
    assert_eq!(ok(&dir, &["list"]), "");
    assert!(!table(&dir).exists());
}

#[test]
fn no_name_exits_64() {
    let dir = salted();
    assert_eq!(run(&dir, &[]).status.code(), Some(64));
    assert_eq!(run(&dir, &["  ", "\t"]).status.code(), Some(64));
}

#[test]
fn a_salt_that_cannot_be_made_exits_78() {
    let dir = home();
    std::fs::write(dir.join(".config"), "not a folder").unwrap();
    assert_eq!(run(&dir, &["tehas"]).status.code(), Some(78));
}
