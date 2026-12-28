use std::os::unix::fs::{PermissionsExt, symlink};

use testing::TestDir;

use super::*;

const FILE: &str = "acme-web.watch.0a1b2c3d";

fn key(id: &str) -> String {
    format!("tehasr_{id}_{}key", "made-up_".repeat(5))
}

fn folder() -> TestDir {
    let dir = TestDir::new("workshop-read-keys");
    open_to(&dir, 0o700);
    dir
}

fn open_to(at: &Path, mode: u32) {
    fs::set_permissions(at, PermissionsExt::from_mode(mode)).unwrap();
}

fn run(dir: &Path, step: &str, name: &str, input: &str) -> Result<String, PlaceFault> {
    let words = [step, "--folder", dir.to_str().unwrap(), name];
    let args = parse(&words.map(str::to_owned)).unwrap();
    done(&args, input.as_bytes())
}

#[test]
fn a_key_is_put_shown_and_removed() {
    let dir = folder();
    let text = key("0a1b2c3d");
    assert_eq!(run(&dir, "holds", FILE, ""), Err(PlaceFault::Missing));
    assert_eq!(run(&dir, "put", FILE, &text), Ok(String::new()));
    let about = fs::metadata(dir.join(FILE)).unwrap();
    assert_eq!(about.mode() & 0o7777, 0o600);
    assert_eq!(run(&dir, "holds", FILE, ""), Ok(String::new()));
    assert_eq!(run(&dir, "show", FILE, ""), Ok(format!("{text}\n")));
    let other = "beta.watch.0a1b2c3e";
    run(&dir, "put", other, &key("0a1b2c3e")).unwrap();
    assert_eq!(run(&dir, "list", "acme-web", ""), Ok(format!("{FILE}\n")));
    for _ in 0..2 {
        assert_eq!(run(&dir, "remove", FILE, ""), Ok(String::new()));
    }
    assert_eq!(run(&dir, "list", "acme-web", ""), Ok(String::new()));
    assert!(dir.join(other).exists());
}

/// What a cut `put` left is no key and goes with the next look or `put`.
#[test]
fn a_staged_file_is_cleared() {
    let dir = folder();
    let staged = dir.join(format!("{STAGED}{FILE}"));
    fs::write(&staged, "tehasr_").unwrap();
    assert_eq!(run(&dir, "list", "acme-web", ""), Ok(String::new()));
    assert!(!staged.exists());
    fs::write(&staged, "tehasr_").unwrap();
    run(&dir, "put", FILE, &key("0a1b2c3d")).unwrap();
    assert!(!staged.exists() && dir.join(FILE).exists());
}

/// Two factories are visited at once: a `list` of one may fall between the
/// staging and the rename of the other's `put`.
#[test]
fn a_look_leaves_the_staged_file_of_another_factory() {
    let dir = folder();
    let staged = dir.join(format!("{STAGED}beta.watch.0a1b2c3e"));
    fs::write(&staged, key("0a1b2c3e")).unwrap();
    for step in ["list", "clear"] {
        run(&dir, step, "acme-web", "").unwrap();
        assert!(staged.exists(), "{step}");
    }
}

/// One step takes away all of a factory's, more than `list` can name, and
/// nothing of another's. A folder that is not there has nothing.
#[test]
fn all_files_of_a_factory_go_in_one_step() {
    let dir = folder();
    let other = "acme-web-two.watch.0a1b2c3e";
    for n in 0..3000 {
        fs::write(dir.join(format!("acme-web.session.{n:08x}")), "").unwrap();
    }
    for name in [
        FILE,
        ".new-acme-web.console.0a1b2c3d",
        other,
        "acme-web.txt",
    ] {
        fs::write(dir.join(name), "").unwrap();
    }
    assert_eq!(run(&dir, "list", "acme-web", ""), Err(PlaceFault::Failed));
    assert_eq!(run(&dir, "clear", "acme-web", ""), Ok(String::new()));
    let left = |dir: &Path| {
        let names = fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = names.map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(left(&dir), [other, "acme-web.txt"]);
    // One that cannot go is told, and the others go, in whatever order the
    // folder names them.
    for n in 0..50 {
        if n == 25 {
            fs::create_dir(dir.join(FILE)).unwrap();
        }
        fs::write(dir.join(format!("acme-web.watch.{n:08x}")), "").unwrap();
    }
    assert_eq!(run(&dir, "clear", "acme-web", ""), Err(PlaceFault::Failed));
    assert_eq!(left(&dir), [other, "acme-web.txt", FILE]);
    let gone = dir.join("gone");
    assert_eq!(run(&gone, "clear", "acme-web", ""), Ok(String::new()));
    let at = ["factories", "--folder", gone.to_str().unwrap()].map(str::to_owned);
    assert_eq!(done(&parse(&at).unwrap(), &b""[..]), Ok(String::new()));
}

#[test]
fn a_folder_says_whose_keys_it_has() {
    let dir = folder();
    for name in [
        FILE,
        "acme-web.console.0a1b2c3e",
        "beta.watch.0a1b2c3f",
        "x",
    ] {
        fs::write(dir.join(name), "").unwrap();
    }
    let at = ["factories", "--folder", dir.to_str().unwrap()].map(str::to_owned);
    let said = done(&parse(&at).unwrap(), &b""[..]);
    assert_eq!(said, Ok("acme-web\nbeta\n".to_owned()));
}

/// The old key is removed at the factory once `put` has ended, so the new one
/// must be on the disk by then: the whole file before it has its name, and the
/// name after it.
#[test]
fn a_key_is_on_the_disk_before_put_ends() {
    let dir = folder();
    let whole = format!("{}\n", key("0a1b2c3d"));
    let key = read_key(whole.as_bytes(), FILE).unwrap();
    let mut synced = Vec::new();
    let sync = |file: &File| {
        let named = fs::read_to_string(dir.join(FILE)).ok();
        synced.push((file.metadata()?.is_dir(), named));
        file.sync_all()
    };
    let opened = Folder::open(&dir).unwrap();
    opened.put(FILE, &key, sync).unwrap();
    assert_eq!(synced, [(false, None), (true, Some(whole))]);
}

/// A link is followed nowhere: not at the file, not at the folder, and not at
/// the staged file, whose target is written by nobody.
#[test]
fn no_link_is_followed() {
    let (dir, other) = (folder(), folder());
    let theirs = other.join("theirs");
    fs::write(&theirs, key("0a1b2c3e")).unwrap();
    open_to(&theirs, 0o600);
    symlink(&theirs, dir.join(FILE)).unwrap();
    for step in ["show", "holds"] {
        assert_eq!(run(&dir, step, FILE, ""), Err(PlaceFault::Open), "{step}");
    }
    symlink(&theirs, dir.join(format!("{STAGED}{FILE}"))).unwrap();
    run(&dir, "put", FILE, &key("0a1b2c3d")).unwrap();
    assert!(fs::symlink_metadata(dir.join(FILE)).unwrap().is_file());
    assert_eq!(fs::read_to_string(&theirs).unwrap(), key("0a1b2c3e"));

    let way = other.join("way");
    symlink(&*dir, &way).unwrap();
    for step in ["show", "holds", "put", "remove"] {
        let said = run(&way, step, FILE, &key("0a1b2c3d"));
        assert_eq!(said, Err(PlaceFault::Failed), "{step}");
    }
    assert!(dir.join(FILE).exists());
}

#[test]
fn what_is_not_the_readers_own_whole_key_is_refused() {
    let dir = folder();
    let at = dir.join(FILE);
    for (text, mode, fault) in [
        (key("0a1b2c3d"), 0o640, PlaceFault::Open),
        (key("0a1b2c3d"), 0o604, PlaceFault::Open),
        (key("0a1b2c3e"), 0o600, PlaceFault::Damaged),
        (format!("{} ", key("0a1b2c3d")), 0o600, PlaceFault::Damaged),
        (String::new(), 0o600, PlaceFault::Damaged),
        ("a".repeat(1 << 20), 0o600, PlaceFault::Damaged),
    ] {
        fs::write(&at, &text).unwrap();
        open_to(&at, mode);
        for step in ["show", "holds"] {
            assert_eq!(run(&dir, step, FILE, ""), Err(fault), "{mode:o}");
        }
    }
    // A folder and a pipe are no files, and the pipe holds nobody up.
    fs::remove_file(&at).unwrap();
    fs::create_dir(&at).unwrap();
    assert_eq!(run(&dir, "show", FILE, ""), Err(PlaceFault::Open));
    fs::remove_dir(&at).unwrap();
    let mut pipe = std::process::Command::new("mkfifo");
    let made = pipe.args(["-m", "600"]).arg(&at).status();
    assert!(made.unwrap().success());
    assert_eq!(run(&dir, "show", FILE, ""), Err(PlaceFault::Open));
    fs::remove_file(&at).unwrap();

    // What comes in is held to the name too, and leaves nothing.
    for text in [key("0a1b2c3e"), String::new(), "a".repeat(1 << 20)] {
        assert_eq!(run(&dir, "put", FILE, &text), Err(PlaceFault::Damaged));
    }
    assert_eq!(fs::read_dir(&*dir).unwrap().count(), 0);

    open_to(&dir, 0o750);
    let said = run(&dir, "put", FILE, &key("0a1b2c3d"));
    assert_eq!(said, Err(PlaceFault::Open));
}

/// An input without an end, such as a file that somebody in the container goes
/// on writing.
struct Endless(u64);

impl Read for Endless {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.0 += into.len() as u64;
        assert!(self.0 < 1 << 16, "it is read on and on");
        into.fill(b'a');
        Ok(into.len())
    }
}

#[test]
fn a_key_without_an_end_is_read_to_the_bound() {
    let read = read_key(Endless(0), FILE);
    assert_eq!(read.unwrap_err(), PlaceFault::Damaged);
}

#[test]
fn the_names_are_bounded() {
    let dir = folder();
    for n in 0..300 {
        fs::write(dir.join(format!("{n:0>250}")), "").unwrap();
    }
    assert_eq!(run(&dir, "list", "acme-web", ""), Err(PlaceFault::Failed));
}

/// Only the names that the host gives are taken: none leads out of the folder.
#[test]
fn a_name_is_a_key_files_or_a_factorys() {
    let words = |step: &str, folder: &str, name: &str| {
        parse(&[step, "--folder", folder, name].map(str::to_owned))
    };
    assert!(words("show", "/keys", FILE).is_ok());
    for name in [
        "../acme-web.watch.0a1b2c3d",
        "acme-web.watch",
        "acme-web.watch.0a1b2c3d.",
        "acme-web.other.0a1b2c3d",
        "acme/web.watch.0a1b2c3d",
        "acme-web.watch.0A1B2C3D",
        "",
    ] {
        for step in ["show", "holds", "put", "remove"] {
            assert!(words(step, "/keys", name).is_err(), "{step} {name:?}");
        }
    }
    assert!(words("list", "/keys", "../acme").is_err());
    assert!(words("clear", "/keys", "../acme").is_err());
    assert!(words("factories", "/keys", "acme").is_err());
    assert!(words("list", "keys", "acme").is_err());
    assert!(words("move", "/keys", FILE).is_err());
    assert!(parse(&[]).is_err());
}
