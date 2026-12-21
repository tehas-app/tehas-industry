//! Loading the settings as root (`provision::layout::load_settings`). The host is
//! in a folder of the test's, whose owner stands in for root: a test cannot
//! be root, and the load takes the owner of the host's folder as root.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use provision::layout::Layout;
use provision::layout::{load_settings as load, load_settings_each as load_each};

/// A host under a folder of the test's, its settings checkout a copy of
/// `example/`.
fn host() -> (testing::TestDir, Layout, PathBuf) {
    let root = testing::TestDir::new("industry-root-settings");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    (root, l, repo)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let at = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &at);
        } else {
            std::fs::copy(e.path(), &at).unwrap();
        }
    }
}

/// What root's folder holds: none of the copies is left once each load
/// is done with.
fn left(l: &Layout) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(l.upgrade())
        .map(|it| it.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default()
}

#[test]
fn root_loads_the_settings_from_a_copy_of_its_own_kept_while_they_are() {
    let (_root, l, repo) = host();
    let loaded = load(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    let dir = loaded.dir().to_owned();
    assert_eq!(loaded.checkout(), repo);
    assert!(dir.starts_with(l.upgrade()), "{}", dir.display());
    assert!(dir.join("industry.toml").is_file());
    // What a command reads of a factory's folder afterwards is the copy's.
    assert!(!loaded.settings.factories.is_empty());
    for f in loaded.settings.factories.values() {
        assert!(f.dir.starts_with(&dir), "{}", f.dir.display());
    }
    let mode = std::fs::metadata(l.upgrade()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "root's alone");
    // Two loads at once have a copy each.
    let again = load_each(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    assert_ne!(again.dir(), dir);
    drop(again);
    drop(loaded);
    assert!(!dir.exists(), "the copy goes with the settings");
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn a_link_in_the_checkout_is_refused_and_no_copy_is_left() {
    let (root, l, repo) = host();
    let outside = root.join("elsewhere.toml");
    std::fs::rename(repo.join("industry.toml"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("industry.toml")).unwrap();
    for e in [
        load(&l, &repo).unwrap_err(),
        load_each(&l, &repo).unwrap_err(),
    ] {
        let e = e.to_string();
        assert!(
            e.contains("cannot copy the settings: industry.toml is a symbolic link"),
            "{e}"
        );
    }
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn a_link_to_a_folder_in_place_of_a_factory_is_refused() {
    let (root, l, repo) = host();
    let factories = repo.join("factories");
    let name = std::fs::read_dir(&factories)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let outside = root.join("elsewhere");
    std::fs::rename(factories.join(&name), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, factories.join(&name)).unwrap();
    let e = load(&l, &repo).unwrap_err().to_string();
    assert!(e.contains("is a symbolic link"), "{e}");
    assert!(e.contains(&*name.to_string_lossy()), "{e}");
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn the_checkout_itself_as_a_link_is_refused() {
    let (root, l, repo) = host();
    let outside = root.join("elsewhere");
    std::fs::rename(&repo, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &repo).unwrap();
    let e = load(&l, &repo).unwrap_err().to_string();
    assert!(e.contains("is a symbolic link"), "{e}");
}

/// Another user than root loads the checkout itself: it reads nothing
/// there its user could not. On the host, `/` is root's, and the tests are
/// not root.
#[test]
fn another_user_loads_the_checkout_itself() {
    let (root, _, repo) = host();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    if provision::layout::effective_uid(&status) == Some(0) {
        eprintln!("run as root: nothing to show");
        return;
    }
    let outside = root.join("elsewhere.toml");
    std::fs::rename(repo.join("industry.toml"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("industry.toml")).unwrap();
    let loaded = load(&Layout::system(), &repo).unwrap_or_else(|p| panic!("{p}"));
    assert_eq!(loaded.dir(), repo);
}

/// Set to a host's folder, the holder below loads that host's settings and
/// holds them until it is killed; unset, it does nothing.
const HOLD: &str = "INDUSTRY_TEST_HOLD_SETTINGS";

/// The command a test kills: run as a child of the test, it loads the
/// settings of the host its parent names in [`HOLD`] as root, says the copy
/// it holds, and holds it until it is killed.
#[test]
fn holder() {
    let Some(root) = std::env::var_os(HOLD) else {
        return;
    };
    let l = Layout::under(Path::new(&root));
    let loaded = load(&l, &l.settings()).unwrap_or_else(|p| panic!("{p}"));
    println!("holds {}", loaded.dir().display());
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

/// Set to a lock's path, the lock holder below takes that lock and holds
/// it until it is killed; unset, it does nothing.
const HOLD_LOCK: &str = "INDUSTRY_TEST_HOLD_LOCK";

/// A running command's lock, taken in a process of its own: a lock this
/// process took would be shared with the children other tests start, until
/// they run their program, and so held a moment after this let it go.
#[test]
fn lock_holder() {
    let Some(lock) = std::env::var_os(HOLD_LOCK) else {
        return;
    };
    let file = std::fs::File::open(&lock).unwrap();
    file.try_lock().unwrap();
    println!("holds {}", Path::new(&lock).display());
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

/// A child of the test that holds something until it is killed: when this
/// is dropped, also when an assertion fails before, so none is left behind.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A child that runs the test `test` with `var` set to `value`, and what it
/// says it holds.
fn child(test: &str, var: &str, value: &Path) -> (Child, PathBuf) {
    use std::io::BufRead;
    let mut child = Child(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(var, value)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let out = std::io::BufReader::new(child.0.stdout.take().unwrap());
    for line in out.lines() {
        if let Some(held) = line.unwrap().strip_prefix("holds ") {
            return (child, PathBuf::from(held));
        }
    }
    panic!("{test} said nothing it holds: {:?}", child.0.wait());
}

/// A child that holds a copy of the settings of the host under `root`, and
/// that copy.
fn holding(root: &Path) -> (Child, PathBuf) {
    child("root_settings::holder", HOLD, root)
}

/// The number of a process that is gone.
fn gone() -> u32 {
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// A copy named `name` in root's folder of `l`, with its lock beside it, as
/// a command that was killed leaves them: no process holds the lock.
fn left_behind(l: &Layout, name: &str) -> PathBuf {
    let copy = l.upgrade().join(name);
    std::fs::create_dir_all(copy.join("factories")).unwrap();
    std::fs::write(copy.join("industry.toml"), "").unwrap();
    std::fs::write(l.upgrade().join(format!("{name}.lock")), "").unwrap();
    copy
}

/// A copy named `name` in root's folder of `l`, its lock taken by a child,
/// as a command that runs holds it, and that child.
fn held_by_a_child(l: &Layout, name: &str) -> (Child, PathBuf) {
    let copy = left_behind(l, name);
    let (child, _) = child(
        "root_settings::lock_holder",
        HOLD_LOCK,
        &l.upgrade().join(format!("{name}.lock")),
    );
    (child, copy)
}

/// Root's folder of `l`, as a load makes it.
fn roots_folder(l: &Layout, repo: &Path) {
    drop(load(l, repo).unwrap_or_else(|p| panic!("{p}")));
    assert!(left(l).is_empty(), "{:?}", left(l));
}

/// The number a load of this process's put last in its copy's name: the
/// loads after it take greater ones.
fn number(dir: &Path) -> usize {
    let name = dir.file_name().unwrap().to_str().unwrap();
    name.rsplit('-').next().unwrap().parse().unwrap()
}

/// Root's folder of `l`, as a load makes it, and the number that load put
/// in its copy's name: the names this process's loads take next are past
/// it, however many loads other tests made before.
fn roots_folder_at(l: &Layout, repo: &Path) -> usize {
    let loaded = load(l, repo).unwrap_or_else(|p| panic!("{p}"));
    let n = number(loaded.dir());
    drop(loaded);
    assert!(left(l).is_empty(), "{:?}", left(l));
    n
}

/// A root command killed with SIGKILL leaves its copy, and the next load as
/// root clears it (#2357).
#[test]
fn a_copy_a_killed_command_left_is_cleared_by_the_next_load() {
    let (root, l, repo) = host();
    let (child, copy) = holding(&root);
    assert!(copy.join("industry.toml").is_file(), "{}", copy.display());
    drop(child);
    assert!(copy.exists(), "a killed command takes nothing away");
    assert!(!left(&l).is_empty());
    let loaded = load(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    assert!(!copy.exists(), "the killed command's copy is still there");
    drop(loaded);
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

/// A copy a running command holds is never cleared, whatever its name says
/// of the process that made it; a copy no command holds is, in the same
/// load (#2357).
#[test]
fn a_copy_a_running_command_holds_survives_another_load() {
    let (root, l, repo) = host();
    roots_folder(&l, &repo);
    let (child, theirs) = holding(&root);
    // Named as made by a process that is gone, though one runs that holds it.
    let (other, named_dead) = held_by_a_child(&l, &format!("settings-read-{}-0", gone()));
    let stale = left_behind(&l, &format!("settings-read-{}-0", gone()));
    let loaded = load_each(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    assert!(
        theirs.join("industry.toml").is_file(),
        "a running command's copy was taken"
    );
    assert!(
        named_dead.join("industry.toml").is_file(),
        "a held copy was taken"
    );
    assert!(!stale.exists(), "a copy no command holds is still there");
    drop(loaded);
    drop(child);
    drop(other);
    drop(load(&l, &repo).unwrap_or_else(|p| panic!("{p}")));
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

/// `industry settings check`'s copy in root's folder is cleared as the
/// load's own are: a killed check's at the next load, a running one's never.
#[test]
fn a_settings_check_copy_is_cleared_once_no_check_holds_it() {
    let (_root, l, repo) = host();
    roots_folder(&l, &repo);
    let (check, running) = held_by_a_child(&l, &format!("industry-settings-check-{}", gone()));
    let stale = left_behind(&l, &format!("industry-settings-check-{}", gone()));
    drop(load(&l, &repo).unwrap_or_else(|p| panic!("{p}")));
    assert!(
        running.join("industry.toml").is_file(),
        "a running check's copy was taken"
    );
    assert!(!stale.exists(), "a killed check's copy is still there");
    drop(check);
    drop(load(&l, &repo).unwrap_or_else(|p| panic!("{p}")));
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

/// What the clearing finds in root's folder in a copy's or a lock's place
/// that is not a folder or a file of root's is left as it is: no link is
/// followed, and nothing is taken away through one. Only the copy no
/// command holds goes (#2357).
#[test]
fn a_link_or_a_file_named_as_a_copy_is_not_followed() {
    let (root, l, repo) = host();
    roots_folder(&l, &repo);
    let up = l.upgrade();
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("kept"), "root's own").unwrap();
    std::fs::write(root.join("outside.lock"), "").unwrap();
    // A lock that is a link, beside a copy that is a link.
    std::os::unix::fs::symlink(root.join("outside.lock"), up.join("settings-read-1-0.lock"))
        .unwrap();
    std::os::unix::fs::symlink(&outside, up.join("settings-read-1-0")).unwrap();
    // A lock no one holds, beside a copy that is a link or a file.
    std::fs::write(up.join("settings-read-2-0.lock"), "").unwrap();
    std::os::unix::fs::symlink(&outside, up.join("settings-read-2-0")).unwrap();
    std::fs::write(up.join("settings-read-3-0.lock"), "").unwrap();
    std::fs::write(up.join("settings-read-3-0"), "a file").unwrap();
    // A lock that is a folder.
    std::fs::create_dir(up.join("industry-settings-check-4.lock")).unwrap();
    // Names that are no copy's.
    std::fs::create_dir(up.join("settings")).unwrap();
    std::fs::write(up.join("settings.lock"), "").unwrap();
    std::fs::create_dir(up.join("settings-read-x-0")).unwrap();
    std::fs::write(up.join("settings-read-x-0.lock"), "").unwrap();
    let mut before = left(&l);
    before.sort();
    let stale = left_behind(&l, &format!("settings-read-{}-0", gone()));
    drop(load(&l, &repo).unwrap_or_else(|p| panic!("{p}")));
    assert!(!stale.exists(), "a copy no command holds is still there");
    let mut after = left(&l);
    after.sort();
    assert_eq!(after, before, "what is not a copy of root's is left");
    assert_eq!(
        std::fs::read_to_string(outside.join("kept")).unwrap(),
        "root's own"
    );
    assert!(root.join("outside.lock").is_file());
    assert!(
        std::fs::symlink_metadata(up.join("settings-read-2-0"))
            .unwrap()
            .is_symlink()
    );
}

/// A load whose process has the number of a dead one never takes away a
/// lock already at the name it would use: another load's clearing may hold
/// that lock, past its checks, and would then clear the new load's copy
/// and its lock. The load moves on to a name of its own (#2357).
#[test]
fn a_clearing_in_another_load_never_takes_a_name_a_running_load_reused() {
    use std::os::unix::fs::MetadataExt;
    let (_root, l, repo) = host();
    let from = roots_folder_at(&l, &repo) + 1;
    let up = l.upgrade();
    let owner = std::fs::symlink_metadata(&up).unwrap().uid();
    let me = std::process::id();
    // Copies a dead process left whose number this process now has, each
    // lock taken by the clearing, which has made its checks: at the names
    // this process's loads take next.
    let names = from..from + 256;
    let mut clearing = Vec::new();
    for n in names.clone() {
        let name = format!("settings-read-{me}-{n}");
        left_behind(&l, &name);
        let lock = up.join(format!("{name}.lock"));
        let file = std::fs::File::open(&lock).unwrap();
        file.try_lock().unwrap();
        let (a, b) = (
            file.metadata().unwrap(),
            std::fs::symlink_metadata(&lock).unwrap(),
        );
        assert!(a.is_file() && b.is_file() && a.ino() == b.ino());
        clearing.push((name, lock, file));
    }
    // This process's load runs in that moment.
    let loaded = load(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    let mine = loaded.dir().to_owned();
    assert!(mine.join("industry.toml").is_file());
    assert!(
        number(&mine) >= names.end,
        "the load took {}, a name whose lock the clearing holds",
        mine.display()
    );
    // The clearing goes on, as it does after its checks.
    for (name, lock, file) in clearing {
        let at = up.join(&name);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() && m.uid() == owner => {
                if std::fs::remove_dir_all(&at).is_err() {
                    continue;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => continue,
        }
        let _ = std::fs::remove_file(&lock);
        let _ = file.unlock();
    }
    let mut lock = mine.as_os_str().to_owned();
    lock.push(".lock");
    let lock = PathBuf::from(lock);
    assert!(
        mine.join("industry.toml").is_file() && lock.is_file(),
        "the held copy {} was removed by a clearing; its lock is there: {}",
        mine.display(),
        lock.exists()
    );
    drop(loaded);
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

/// A copy an older release left with no lock beside it stays as it is,
/// though it is at a name a load of this process would take: the load
/// passes over the name, as over one whose lock is there, and takes
/// nothing away at it, then or when it is done (#2357).
#[test]
fn a_copy_an_older_release_left_with_no_lock_stays_at_a_name_a_load_would_take() {
    let (_root, l, repo) = host();
    let from = roots_folder_at(&l, &repo) + 1;
    let up = l.upgrade();
    let me = std::process::id();
    let names = from..from + 512;
    for n in names.clone() {
        let c = up.join(format!("settings-read-{me}-{n}"));
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("older-release-marker"), "").unwrap();
    }
    let loaded = load(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    let at = loaded.dir().to_owned();
    assert!(
        number(&at) >= names.end,
        "the load took {}, a name an older release's copy is at",
        at.display()
    );
    drop(loaded);
    let gone: Vec<_> = names
        .clone()
        .map(|n| up.join(format!("settings-read-{me}-{n}")))
        .filter(|c| !c.join("older-release-marker").exists())
        .collect();
    assert!(
        gone.is_empty(),
        "copies an older release left were taken away: {gone:?}; the load used {}",
        at.display()
    );
    assert!(!at.exists(), "the load's own copy is still there");
    for n in names {
        std::fs::remove_dir_all(up.join(format!("settings-read-{me}-{n}"))).unwrap();
    }
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}
