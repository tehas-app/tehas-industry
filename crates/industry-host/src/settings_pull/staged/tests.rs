//! The pull on a real git, killed at each of its steps, out of room at each,
//! and with another hand between two of them.

use std::cell::RefCell;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output};
use std::time::Duration;

use provision::create::System;

use super::*;

thread_local! {
    /// What a test does at each step of this thread's pull.
    static AT: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

pub(super) fn step() {
    let act = AT.with_borrow_mut(Option::take);
    if let Some(mut act) = act {
        act();
        AT.with_borrow_mut(|at| *at = Some(act));
    }
}

fn at_each_step(act: impl FnMut() + 'static) {
    AT.with_borrow_mut(|at| *at = Some(Box::new(act)));
}

const SETTINGS: &str = "settings";
const WEB: &str = "settings/factories/acme-web/instance.env";
/// A name that is no text.
const ODD: &[u8] = b"caf\xe9";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_ends(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn git_ends(dir: &Path, args: &[&str]) -> Output {
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.org"];
    let words = [&who[..], args].concat();
    let line = argv_owners::git_argv(&words);
    Command::new(line[0])
        .args(&line[1..])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
}

fn write(at: &Path, text: &str) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(at, text).unwrap();
}

fn add(at: &Path, text: &str) {
    let old = fs::read_to_string(at).unwrap();
    fs::write(at, old + text).unwrap();
}

/// A settings repository and the host's checkout of it, with a merge fetched
/// that changes something of every kind. The settings of before, those of
/// after and any mix of the two load.
struct World {
    root: PathBuf,
    up: PathBuf,
    live: PathBuf,
}

impl World {
    fn at(root: &Path) -> World {
        World {
            root: root.to_owned(),
            up: root.join("up"),
            live: root.join("live"),
        }
    }

    fn new(root: &Path) -> World {
        let w = World::at(root);
        let (up, all) = (&w.up, w.up.join("settings/factories"));
        git(root, &["init", "-q", "-b", "main", "up"]);
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        testing::copy_example(&example, &up.join(SETTINGS), settings::adapter_cert_set);
        testing::copy_tree(&all.join("acme-web"), &all.join("acme-old"));
        write(&up.join("turns/deep/one"), "1\n");
        write(&up.join("file"), "2\n");
        write(&up.join("tool"), "3\n");
        write(&up.join("goes"), "4\n");
        write(&up.join("a"), "7\n");
        symlink("tool", up.join("link")).unwrap();
        w.merge("one");
        git(root, &["clone", "-q", "up", "live"]);
        fs::rename(all.join("acme-old"), all.join("acme-new")).unwrap();
        add(&up.join(WEB), "# two\n");
        add(&up.join(SETTINGS).join(settings::MODELS), "\n");
        fs::remove_dir_all(up.join("turns")).unwrap();
        write(&up.join("turns"), "a file now\n");
        fs::remove_file(up.join("file")).unwrap();
        write(&up.join("file/inside"), "a folder now\n");
        fs::set_permissions(up.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_file(up.join("goes")).unwrap();
        write(&up.join("a"), "8\n");
        fs::remove_file(up.join("link")).unwrap();
        symlink("file", up.join("link")).unwrap();
        fs::write(up.join(OsStr::from_bytes(ODD)), "5\n").unwrap();
        w.merge("two");
        git(&w.live, &["fetch", "-q"]);
        w
    }

    /// The same once more at `root`, with every time as it is.
    fn copy(&self, root: &Path) -> World {
        let from = format!("{}/.", self.root.display());
        let out = Command::new("cp").args(["-a", &from]).arg(root).output();
        assert!(out.unwrap().status.success());
        let w = World::at(root);
        git(
            &w.live,
            &["remote", "set-url", "origin", &w.up.display().to_string()],
        );
        w
    }

    fn merge(&self, what: &str) {
        git(&self.up, &["add", "-A"]);
        git(&self.up, &["commit", "-qm", what]);
    }

    fn head(&self) -> String {
        git(&self.live, &["rev-parse", "HEAD"])
    }

    /// A whole pull but its fetch and the check.
    fn pull(&self, into: &str) -> Result<Vec<String>, String> {
        let work = open(&System, &self.live)?;
        let into = self.root.join(into);
        let _ = fs::remove_dir_all(&into);
        let s = stage(
            &System,
            &self.live,
            Path::new(SETTINGS),
            "@{upstream}",
            &into,
        )?;
        bring(&System, &self.live, &work, &s)
    }

    fn lock(&self) -> PathBuf {
        self.live.join(".git/index.lock")
    }

    fn all(&self) -> Tree {
        everything(&self.live)
    }

    /// The loop's own reading of the settings finds nothing wrong.
    fn loads(&self, when: &str) {
        let host = provision::layout::Layout::under(&self.root);
        let s = provision::layout::load_settings_each(&host, &self.live.join(SETTINGS));
        let s = s.unwrap_or_else(|e| panic!("{when}: {e}"));
        let refused = &s.settings.refused;
        assert!(refused.is_empty(), "{when}: {refused:?}");
    }

    /// One more good commit is merged and goes live, and nothing is left.
    fn goes_on(&self, when: &str) {
        add(&self.up.join(WEB), "# three\n");
        write(&self.up.join("file/more"), "6\n");
        self.merge("three");
        git(&self.live, &["fetch", "-q"]);
        self.pull("again").unwrap_or_else(|e| panic!("{when}: {e}"));
        assert_eq!(self.head(), git(&self.up, &["rev-parse", "HEAD"]), "{when}");
        assert_eq!(git(&self.live, &["status", "--porcelain"]), "", "{when}");
        assert!(same(&self.all(), &everything(&self.up)), "{when}");
        let left = names(&self.live.join(".git").join(WORK), Path::new("")).unwrap();
        assert_eq!(left, [Path::new("lock")], "{when}");
        assert!(!self.lock().exists(), "{when}");
        self.loads(when);
    }
}

fn everything(top: &Path) -> Tree {
    let needs = Needs {
        within: PathBuf::new(),
        touched: BTreeSet::new(),
        apart: BTreeSet::new(),
    };
    let mut all = needs.look(top).unwrap();
    // Git keeps of a mode whether the file may be run.
    for node in all.values_mut() {
        if let Node::File { mode, .. } = node {
            *mode = if *mode & 0o100 == 0 { 0o644 } else { 0o755 };
        }
    }
    all
}

/// This test once more in a process of its own, which does the pull and
/// meets `what` at its `n`th step.
fn alone(name: &str, w: &World, what: &str, n: usize) -> Output {
    let name = format!("settings_pull::staged::tests::{name}");
    Command::new("sh")
        // A write past the limit is an error then, and no signal.
        .args(["-c", "trap '' XFSZ; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env("PULL_ALONE", &w.root)
        .env("PULL_MEETS", format!("{what} {n}"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
}

/// The pull of [`alone`], in that process. False in the test's own.
fn is_alone() -> bool {
    let Some(root) = std::env::var_os("PULL_ALONE") else {
        return false;
    };
    let meets = std::env::var("PULL_MEETS").unwrap();
    let (what, n) = meets.split_once(' ').unwrap();
    let (what, mut left) = (what.to_owned(), n.parse::<usize>().unwrap());
    let me = std::process::id().to_string();
    at_each_step(move || {
        left = left.wrapping_sub(1);
        if left == 0 {
            let done = match what.as_str() {
                "kill" => Command::new("kill").args(["-9", &me]).status(),
                _ => Command::new("prlimit")
                    .args(["--pid", &me, "--fsize=0:0"])
                    .status(),
            };
            assert!(done.unwrap().success());
            if what == "kill" {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    });
    let ended = World::at(Path::new(&root)).pull("staged");
    println!("ended: {ended:?}");
    true
}

/// What `one` says of each step from the first, eight of them at a time, up
/// to the first run that met nothing.
fn every_step<T: Send>(one: impl Fn(usize) -> Option<T> + Sync) -> Vec<T> {
    let mut all = Vec::new();
    for from in (1..).step_by(8) {
        let met: Vec<Option<T>> = std::thread::scope(|s| {
            let runs = (from..from + 8).map(|n| (n, &one));
            let runs: Vec<_> = runs.map(|(n, one)| s.spawn(move || one(n))).collect();
            let ended = runs.into_iter().map(|r| r.join());
            ended
                .map(|r| r.unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        });
        let last = met.iter().any(Option::is_none);
        all.extend(met.into_iter().flatten());
        if last {
            break;
        }
    }
    all
}

/// Killed at each step in turn: every name in the checkout is one of the
/// settings', every file is whole and from the one commit or the other, the
/// loop loads them, and the next good commit goes live.
#[test]
fn a_kill_at_any_step_leaves_settings_that_load_and_the_next_pull_goes_on() {
    if is_alone() {
        return;
    }
    let name = "a_kill_at_any_step_leaves_settings_that_load_and_the_next_pull_goes_on";
    let d = testing::TestDir::new("industry-pull-kill");
    let first = World::new(&d.path().join_made("first"));
    let (before, after) = (first.all(), everything(&first.up));
    let met = every_step(|n| {
        let w = first.copy(&d.path().join_made(&n.to_string()));
        let out = alone(name, &w, "kill", n);
        if out.status.signal() != Some(9) {
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(said.contains("ended: Ok"), "{n}: {out:?}");
            return None;
        }
        let when = format!("killed at step {n}");
        let now = w.all();
        for (path, node) in &now {
            let known = [&before, &after].map(|t| t.get(path));
            let known = known.into_iter().flatten().any(|k| k.is(node));
            assert!(known, "{when}: {} is of neither commit", path.display());
        }
        w.loads(&when);
        let (old, new) = (same(&now, &before), same(&now, &after));
        let plan = w.live.join(".git").join(WORK).join("plan").exists();
        assert!(old || new || plan, "{when}: a mix without its plan");
        if n % 2 == 0 {
            // The next run, with nothing new merged.
            open(&System, &w.live).unwrap_or_else(|e| panic!("{when}: {e}"));
            let is = if plan { &after } else { &now };
            assert!(same(&w.all(), is), "{when}");
        }
        w.goes_on(&when);
        fs::remove_dir_all(&w.root).unwrap();
        Some((plan, !old && !new))
    });
    let mixed = met.iter().filter(|(_, mixed)| *mixed).count();
    let planned = met.iter().filter(|(plan, _)| *plan).count();
    assert!(
        mixed > 8 && planned > mixed && met.len() > planned + 20,
        "{met:?}"
    );
}

/// No byte can be written from some step on: the checkout holds the one
/// commit or the other, whole, and the next pull goes on.
#[test]
fn a_disk_that_is_full_from_any_step_leaves_the_checkout_whole() {
    if is_alone() {
        return;
    }
    let name = "a_disk_that_is_full_from_any_step_leaves_the_checkout_whole";
    let d = testing::TestDir::new("industry-pull-full");
    let first = World::new(&d.path().join_made("first"));
    let (before, after) = (first.all(), everything(&first.up));
    let met = every_step(|n| {
        let w = first.copy(&d.path().join_made(&n.to_string()));
        let out = alone(name, &w, "full", n);
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(said.contains("ended: "), "{n}: {out:?}");
        let when = format!("full from step {n}: {said}");
        let now = w.all();
        let old = same(&now, &before);
        assert!(old || same(&now, &after), "{when}");
        w.loads(&when);
        w.goes_on(&when);
        fs::remove_dir_all(&w.root).unwrap();
        (!said.contains("ended: Ok")).then_some(old)
    });
    assert!(met.iter().filter(|old| **old).count() > 20, "{met:?}");
}

/// A move that fails half way is taken back, but not over what somebody wrote
/// in that moment.
#[test]
fn what_is_taken_back_is_only_what_the_pull_put_there() {
    let d = testing::TestDir::new("industry-pull-back");
    let w = World::new(d.path());
    let before = w.all();
    // A folder that nobody may write in, whose turn comes after others.
    let shut = w.live.join("settings/factories");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o555)).unwrap();
    let said = w.pull("staged").unwrap_err();
    assert!(said.contains("left as it is"), "{said}");
    assert!(same(&w.all(), &before), "{said}");

    let file = w.live.join("a");
    let (at, old) = (file.clone(), fs::read(&file).unwrap());
    let seen = std::rc::Rc::new(std::cell::Cell::new(false));
    let wrote = seen.clone();
    at_each_step(move || {
        if !wrote.get() && fs::read(&at).unwrap() != old {
            fs::write(&at, "a person's\n").unwrap();
            wrote.set(true);
        }
    });
    let said = w.pull("staged").unwrap_err();
    AT.with_borrow_mut(|at| *at = None);
    assert!(seen.get(), "the pull put the file there first: {said}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "a person's\n");
    let mut now = w.all();
    let theirs = PathBuf::from("a");
    now.insert(theirs.clone(), before[&theirs].clone());
    assert!(same(&now, &before), "{said}");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A file that a person writes while the pull is among the files, before its
/// turn: nothing is lost, and nothing moves.
#[test]
fn a_file_written_while_the_pull_moves_stops_it() {
    let d = testing::TestDir::new("industry-pull-hand");
    let w = World::new(d.path());
    let (web, plan) = (
        w.live.join(WEB),
        w.live.join(".git").join(WORK).join("plan"),
    );
    let mut wrote = false;
    let at = web.clone();
    at_each_step(move || {
        if !wrote && plan.exists() {
            fs::write(&at, "a person's\n").unwrap();
            wrote = true;
        }
    });
    let head = w.head();
    let said = w.pull("staged").unwrap_err();
    AT.with_borrow_mut(|at| *at = None);
    assert!(said.contains("changed meanwhile"), "{said}");
    assert_eq!(w.head(), head);
    let status = git(&w.live, &["status", "--porcelain"]);
    assert_eq!(status, format!(" M {WEB}\n"));
    assert_eq!(fs::read_to_string(&web).unwrap(), "a person's\n");
}

/// A machine that lost its power with the plan on its disk and not all that
/// was made for it: the change is taken back whole, and the next pull makes
/// it anew.
#[test]
fn what_was_not_kept_whole_is_not_moved() {
    if is_alone() {
        return;
    }
    let d = testing::TestDir::new("industry-pull-power");
    let first = World::new(&d.path().join_made("first"));
    let before = first.all();
    let mut tried = 0;
    // The steps among the files, found by what stands there after the kill.
    for n in 1.. {
        let w = first.copy(&d.path().join_made(&n.to_string()));
        let out = alone("what_was_not_kept_whole_is_not_moved", &w, "kill", n);
        assert_eq!(out.status.signal(), Some(9), "{n}: {out:?}");
        let own = w.live.join(".git").join(WORK);
        let some = own.join("new/0");
        if own.join("plan").exists() && some.symlink_metadata().is_ok() {
            fs::write(&some, "").unwrap();
            let said = open(&System, &w.live).err().unwrap();
            assert!(said.contains("was not kept whole"), "{said}");
            assert!(same(&w.all(), &before), "{said}");
            w.goes_on(&said);
            tried += 1;
        }
        fs::remove_dir_all(&w.root).unwrap();
        if tried > 0 {
            break;
        }
    }
}

/// A file that a person writes while the pull reads the checkout: it is seen
/// for what it is, and stays.
#[test]
fn a_file_written_while_the_pull_reads_stops_it() {
    let d = testing::TestDir::new("industry-pull-reads");
    let w = World::new(d.path());
    let work = open(&System, &w.live).unwrap();
    let (web, mut wrote) = (w.live.join(WEB), false);
    at_each_step(move || {
        if !wrote {
            add(&web, "# a person's\n");
            wrote = true;
        }
    });
    let into = d.path().join("staged");
    let s = stage(&System, &w.live, Path::new(SETTINGS), "@{upstream}", &into);
    let ended = s.and_then(|s| bring(&System, &w.live, &work, &s));
    AT.with_borrow_mut(|at| *at = None);
    assert!(ended.is_err(), "{ended:?}");
    let text = fs::read_to_string(w.live.join(WEB)).unwrap();
    assert!(text.ends_with("# a person's\n"));
    assert_eq!(
        git(&w.live, &["status", "--porcelain"]),
        format!(" M {WEB}\n")
    );
}

/// Git's folder on another file system than the checkout: no rename leads
/// from the one to the other, so nothing is begun.
#[test]
fn a_git_folder_on_another_file_system_is_refused_in_clear_words() {
    let d = testing::TestDir::new("industry-pull-device");
    let w = World::new(d.path());
    let device = |at: &Path| fs::metadata(at).map(|m| m.dev()).ok();
    let far = Path::new("/dev/shm");
    if device(far).is_none() || device(far) == device(d.path()) {
        eprintln!(
            "NOT RUN: /dev/shm is no other file system than {}",
            d.path().display()
        );
        return;
    }
    let far = far.join(format!("industry-pull-device-{}", std::process::id()));
    let own = w.live.join(".git");
    let moved = Command::new("cp").arg("-a").args([&own, &far]).status();
    assert!(moved.unwrap().success());
    fs::remove_dir_all(&own).unwrap();
    fs::write(&own, format!("gitdir: {}\n", far.display())).unwrap();
    let (head, before) = (w.head(), w.all());
    let said = w.pull("staged");
    let (now, is) = (w.head(), w.all());
    fs::remove_dir_all(&far).unwrap();
    let said = said.unwrap_err();
    assert!(said.contains("is on another file system than"), "{said}");
    assert_eq!(now, head);
    assert!(same(&is, &before), "{said}");
}

/// Settings at the top of their repository, beside a file and a folder that
/// this user cannot read and nobody asked for.
#[test]
fn what_nobody_reads_stops_nothing_beside_settings_at_the_top() {
    let d = testing::TestDir::new("industry-pull-shut");
    let w = World::new(d.path());
    for shut in ["mine", "ours/deep"] {
        write(&w.live.join(shut), "x\n");
    }
    for shut in ["mine", "ours"] {
        fs::set_permissions(w.live.join(shut), fs::Permissions::from_mode(0o000)).unwrap();
    }
    if fs::read(w.live.join("mine")).is_ok() {
        eprintln!("NOT RUN: this user reads every file");
        return;
    }
    let into = d.path().join("staged");
    let work = open(&System, &w.live).unwrap();
    let s = stage(&System, &w.live, Path::new(""), "@{upstream}", &into).unwrap();
    assert!(!into.join("mine").exists() && !into.join("ours").exists());
    bring(&System, &w.live, &work, &s).unwrap();
    assert_eq!(w.head(), git(&w.up, &["rev-parse", "HEAD"]));
    // One the settings are loaded from is not passed over.
    let web = w.live.join(WEB);
    fs::set_permissions(&web, fs::Permissions::from_mode(0o000)).unwrap();
    let said = everything_of(&w).unwrap_err();
    assert!(said.contains("instance.env"), "{said}");
    fs::set_permissions(w.live.join("ours"), fs::Permissions::from_mode(0o755)).unwrap();
}

fn everything_of(w: &World) -> Result<Tree, String> {
    let needs = Needs {
        within: PathBuf::from(SETTINGS),
        touched: BTreeSet::new(),
        apart: BTreeSet::new(),
    };
    needs.look(&w.live)
}

/// A plan reads as it was written, whatever bytes a name has.
#[test]
fn a_plan_reads_as_it_was_written() {
    let one = |path: &[u8], was: Option<&str>, is: Option<&str>, over| Change {
        path: PathBuf::from(OsStr::from_bytes(path)),
        was: was.map(str::to_owned),
        is: is.map(str::to_owned),
        over,
    };
    let mut plan = Plan {
        from: "a".to_owned(),
        to: "b".to_owned(),
        index_was: "c".to_owned(),
        changes: Vec::new(),
    };
    assert_eq!(Plan::read(&plan.text()), Some(plan.clone()));
    plan.changes = vec![
        one(b"new\nline", None, Some("1"), false),
        one(ODD, Some("2"), None, false),
        one(b"-", Some("3"), Some("4"), true),
    ];
    let text = plan.text();
    assert_eq!(Plan::read(&text), Some(plan));
    assert_eq!(Plan::read(&text[..text.len() - 1]), None);
    assert_eq!(Plan::read(b""), None);
}

/// A folder made, for a path joined to it.
trait Made {
    fn join_made(&self, name: &str) -> PathBuf;
}

impl Made for Path {
    fn join_made(&self, name: &str) -> PathBuf {
        let at = self.join(name);
        fs::create_dir_all(&at).unwrap();
        at
    }
}

/// Killed twice in a row, in the first pull and in the next one that is to
/// bring it to its end: the settings load, and the next good commit goes live.
#[test]
fn a_second_kill_leaves_settings_that_load_too() {
    if is_alone() {
        return;
    }
    let name = "a_second_kill_leaves_settings_that_load_too";
    let d = testing::TestDir::new("industry-pull-kill-twice");
    let first = World::new(&d.path().join_made("first"));
    let met = every_step(|n| {
        // Every fourth step of the first pull.
        let n = 4 * n - 3;
        let w = first.copy(&d.path().join_made(&n.to_string()));
        if alone(name, &w, "kill", n).status.signal() != Some(9) {
            return None;
        }
        let mut pairs = 0;
        if w.live.join(".git").join(WORK).join("plan").exists() {
            for m in (1..).step_by(5) {
                let v = w.copy(&d.path().join_made(&format!("{n}-{m}")));
                let killed = alone(name, &v, "kill", m).status.signal() == Some(9);
                let when = format!("killed at {n} and {m}");
                v.loads(&when);
                v.goes_on(&when);
                fs::remove_dir_all(&v.root).unwrap();
                if !killed {
                    break;
                }
                pairs += 1;
            }
        }
        fs::remove_dir_all(&w.root).unwrap();
        Some(pairs)
    });
    assert!(met.iter().sum::<usize>() > 20, "{met:?}");
}

/// A `git stash pop` that ends in a conflict, begun at any step of the pull:
/// what it brought is there with its conflict, or git did not begin it and
/// the stash is still whole.
#[test]
fn a_stash_pop_at_any_step_of_the_pull_loses_nothing() {
    let d = testing::TestDir::new("industry-pull-pop");
    let file = WEB;
    let first = World::new(&d.path().join_made("first"));
    add(&first.live.join(file), "# mine\n");
    git(&first.live, &["stash", "-q"]);
    add(&first.up.join(file), "# merged\n");
    first.merge("a line in the same place");
    git(&first.live, &["fetch", "-q"]);
    first.pull("staged").unwrap();
    add(&first.up.join("a"), "9\n");
    first.merge("another file");
    git(&first.live, &["fetch", "-q"]);
    let met = every_step(|n| {
        let w = first.copy(&d.path().join_made(&n.to_string()));
        let (live, mut left) = (w.live.clone(), n);
        let begun = std::rc::Rc::new(std::cell::Cell::new(false));
        let begins = begun.clone();
        at_each_step(move || {
            left = left.wrapping_sub(1);
            if left == 0 {
                begins.set(true);
                let out = git_ends(&live, &["stash", "pop"]);
                assert!(!out.status.success(), "{out:?}");
            }
        });
        let ended = w.pull("staged");
        AT.with_borrow_mut(|at| *at = None);
        if !begun.get() {
            ended.unwrap();
            return None;
        }
        let when = format!("at step {n}: {ended:?}");
        let text = fs::read_to_string(w.live.join(file)).unwrap();
        let conflict = git(&w.live, &["ls-files", "--unmerged"]).contains(file);
        assert_eq!(conflict, text.contains("# mine\n"), "{when}");
        assert!(git(&w.live, &["stash", "list"]).contains("stash@{0}"));
        if conflict {
            // Begun once the index was let go again, it met a pull that was done.
            let done = w.head() == git(&w.up, &["rev-parse", "HEAD"]);
            assert_eq!(ended.is_ok(), done, "{when}");
            // The next pull leaves it alone too.
            let said = w.pull("again").unwrap_err();
            assert!(said.contains(file), "{when}: {said}");
            assert_eq!(fs::read_to_string(w.live.join(file)).unwrap(), text);
        }
        fs::remove_dir_all(&w.root).unwrap();
        Some(conflict)
    });
    assert!(met.contains(&true) && met.contains(&false), "{met:?}");
}

/// What cannot be deleted has a set number of places. Once each is taken, a
/// commit that takes a folder away is not begun, in clear words, and one that
/// does not still goes live.
#[test]
fn what_cannot_be_deleted_does_not_grow_for_ever() {
    let d = testing::TestDir::new("industry-pull-left");
    let w = World::new(d.path());
    let left = w.live.join(".git").join(WORK).join("left");
    let shut = |n: usize, mode| {
        let at = left.join(n.to_string()).join("0/sub");
        fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
    };
    for n in 0..LEFT_MOST {
        write(&left.join(format!("{n}/0/sub/file")), "x\n");
        shut(n, 0o555);
    }
    if fs::write(left.join("0/0/sub/more"), "").is_ok() {
        eprintln!("NOT RUN: this user writes in every folder");
        return;
    }
    let before = w.all();
    let said = w.pull("staged").unwrap_err();
    assert!(said.contains("left as it is"), "{said}");
    assert!(said.contains(&left.display().to_string()), "{said}");
    assert!(same(&w.all(), &before), "{said}");
    shut(0, 0o755);
    w.pull("staged").unwrap();
    add(&w.up.join(WEB), "# three\n");
    w.merge("a file alone");
    git(&w.live, &["fetch", "-q"]);
    w.pull("again").unwrap();
    assert_eq!(w.head(), git(&w.up, &["rev-parse", "HEAD"]));
    (1..LEFT_MOST).for_each(|n| shut(n, 0o755));
    w.goes_on("once they can be deleted");
}
