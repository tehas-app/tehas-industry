use super::*;
use crate::Output;
use crate::plugin_at::tests::{Moved, REPO, Repo};
use std::cell::RefCell;
use std::io;
use std::process::Command;
use std::time::Duration;

const ROOT: &str = "https://example.org/";
const TOKEN: &str = "not-a-live-token";

fn lent() -> Lent {
    Lent::new(ROOT, TOKEN).unwrap()
}

/// One git call: its arguments and its environment.
type Call = (Vec<String>, Vec<(String, String)>);

/// The real git, each call of it noted.
struct Noted {
    git: Moved,
    calls: RefCell<Vec<Call>>,
    /// What git fails with, in place of a fetch.
    fails: Option<String>,
    records: testing::TestDir,
}

impl Noted {
    fn of(repo: &Repo) -> Noted {
        Noted {
            git: repo.runner(),
            calls: RefCell::default(),
            fails: None,
            records: testing::TestDir::new("plugin-pack-records"),
        }
    }
}

impl Runner for Noted {
    fn plugin_records(&self) -> PathBuf {
        self.records.to_path_buf()
    }
    fn machines(&self) -> impl crate::Machines + '_ {
        crate::over_runner(self)
    }
    fn machine_host(&self) -> impl crate::MachineHost + '_ {
        crate::over_runner(self)
    }
    fn ask(&self, _: &str, _: &[String]) -> io::Result<Output> {
        unreachable!("only git is asked")
    }
    fn run(&self, _: &str, _: &[String]) -> io::Result<Output> {
        unreachable!("only git is asked")
    }
    fn ask_git(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> io::Result<Output> {
        self.calls.borrow_mut().push((args.to_vec(), env.to_vec()));
        if let (Some(words), true) = (&self.fails, args.iter().any(|a| a == "fetch")) {
            return Err(io::Error::other(words.clone()));
        }
        self.git.ask_git(program, args, env, cap, bound)
    }
}

/// A repository of two commits, with the second.
fn two(name: &str) -> (Repo, String) {
    let repo = Repo::new(name);
    repo.write("old", b"gone\n");
    repo.commit();
    repo.git(&["rm", "--quiet", "old"]);
    repo.write("tehas-plugin.json", b"{}\n");
    repo.write("view.js", b"one\n");
    let commit = repo.commit();
    (repo, commit)
}

/// What the factory does with a pack: a new store that knows `commit` as
/// having no parent takes it in, every object checked.
fn taken(pack: &Path, commit: &str, store: &Path) -> bool {
    let git = |args: &[&str]| {
        let mut c = Command::new(argv_owners::GIT_PROGRAM);
        c.arg("-C").arg(store).args(args);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c
    };
    assert!(
        git(&["init", "--quiet", "--bare"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(store.join("shallow"), format!("{commit}\n")).unwrap();
    git(&["index-pack", "--stdin", "--strict"])
        .stdin(std::fs::File::open(pack).unwrap())
        .output()
        .unwrap()
        .status
        .success()
        && git(&["rev-list", "--objects", commit])
            .output()
            .unwrap()
            .status
            .success()
}

#[test]
fn the_pack_is_the_commit_whole_and_nothing_of_its_history() {
    let (repo, commit) = two("plugin-pack-whole");
    let pack = pack(&repo.runner(), REPO, &commit, &lent()).unwrap();
    let store = testing::TestDir::new("plugin-pack-store");
    assert!(taken(&pack.file, &commit, &store));
    // The commit, its folder and its two files.
    let head = std::fs::read(&pack.file).unwrap();
    assert_eq!(head[..4], *b"PACK");
    assert_eq!(head[8..12], [0, 0, 0, 4]);
}

#[test]
fn the_same_commit_gives_the_same_bytes_and_another_one_others() {
    let (repo, commit) = two("plugin-pack-same");
    let bytes = |commit: &str| {
        let pack = pack(&repo.runner(), REPO, commit, &lent()).unwrap();
        std::fs::read(&pack.file).unwrap()
    };
    let first = bytes(&commit);
    repo.write("view.js", b"two\n");
    let next = repo.commit();
    assert_eq!(first, bytes(&commit));
    assert_ne!(first, bytes(&next));
}

#[test]
fn the_folder_is_its_owners_alone_and_goes_with_the_pack() {
    use std::os::unix::fs::PermissionsExt as _;
    let (repo, commit) = two("plugin-pack-folder");
    let pack = pack(&repo.runner(), REPO, &commit, &lent()).unwrap();
    let dir = pack.file.ancestors().nth(3).unwrap().to_path_buf();
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(pack);
    assert!(!dir.exists());
}

#[test]
fn a_pack_over_the_factorys_limit_is_refused_with_both_numbers() {
    let (repo, commit) = two("plugin-pack-large");
    let whole = pack(&repo.runner(), REPO, &commit, &lent()).unwrap();
    let size = std::fs::metadata(&whole.file).unwrap().len();
    let of = |max| packed(&repo.runner(), REPO, &commit, &lent(), max);
    assert!(of(size).is_ok());
    let why = of(size - 1).err().unwrap();
    assert!(why.contains(&format!("{size} bytes")), "{why}");
    assert!(why.contains(&format!("{} at the most", size - 1)), "{why}");
}

#[test]
fn a_commit_that_is_not_there_or_not_whole_gives_no_pack() {
    let (repo, commit) = two("plugin-pack-none");
    let r = Noted::of(&repo);
    let gone = "1".repeat(40);
    assert!(pack(&r, REPO, &gone, &lent()).is_err());
    let asked = r.calls.borrow().len();
    assert!(pack(&r, REPO, &commit[..12], &lent()).is_err());
    assert_eq!(r.calls.borrow().len(), asked, "a short commit asks nobody");
}

#[test]
fn the_token_is_in_the_environment_of_the_fetch_alone() {
    let (repo, commit) = two("plugin-pack-token");
    let r = Noted::of(&repo);
    let lent = lent();
    pack(&r, REPO, &commit, &lent).unwrap();
    let calls = r.calls.borrow();
    let holds = |text: &String| lent.secrets.iter().any(|s| text.contains(s));
    for (args, env) in calls.iter() {
        assert!(!args.iter().any(holds), "{args:?}");
        let local = ["update-ref", "repack"]
            .iter()
            .any(|own| args.iter().any(|a| a == own));
        assert_eq!(env.iter().any(|(_, v)| holds(v)), !local, "{args:?}");
    }
    let fetches = calls.iter().filter(|(a, _)| a.iter().any(|a| a == "fetch"));
    assert_eq!(fetches.count(), 1);
}

/// Git's own answer to where it sends the header.
#[test]
fn git_sends_the_token_to_the_code_host_over_https_alone() {
    let lent = lent();
    let sent = |url: &str| {
        let out = Command::new(argv_owners::GIT_PROGRAM)
            .args(["config", "--get-urlmatch", "http.extraHeader", url])
            .current_dir("/")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(lent.env.iter().cloned())
            .output()
            .unwrap();
        std::str::from_utf8(&out.stdout).unwrap().to_owned()
    };
    assert_eq!(sent(REPO), format!("{}\n", lent.env[2].1));
    for other in [
        "http://example.org/acme/notes",
        "https://example.org:8443/acme/notes",
        "https://sub.example.org/acme/notes",
        "https://example.org.example.com/acme/notes",
        "https://example.com/acme/notes",
    ] {
        assert_eq!(sent(other), "", "{other}");
    }
}

#[test]
fn a_failure_shows_nothing_of_the_token() {
    let (repo, commit) = two("plugin-pack-clean");
    let lent = lent();
    let mut r = Noted::of(&repo);
    r.fails = Some(format!("said {} and {}", lent.secrets[0], lent.secrets[1]));
    let why = pack(&r, REPO, &commit, &lent).err().unwrap();
    assert!(why.contains("said [removed] and [removed]"), "{why}");
}

#[test]
fn a_token_that_is_not_one_word_is_refused() {
    for bad in ["", "a b", "a\nHost: example.com"] {
        assert!(Lent::new(ROOT, bad).is_err(), "{bad:?}");
    }
}

/// The tag is asked for with the token of the fetch, which no argument and
/// no line shows, and code whose version is elsewhere is not fetched.
#[test]
fn a_hidden_plugins_version_is_held_with_the_token_of_its_fetch() {
    let (repo, commit) = two("plugin-pack-tag");
    repo.git(&["tag", "v1.2.0"]);
    let host = Noted::of(&repo);
    let hold = |commit: &str, version: Option<&str>| {
        let p = settings::Plugin {
            name: "notes".to_owned(),
            repo: REPO.to_owned(),
            commit: commit.to_owned(),
            ceiling: "view".to_owned(),
            version: version.map(str::to_owned),
            grants: None,
            factories: Vec::new(),
        };
        let mut said = Vec::new();
        let got = crate::plugin_pins::hold_lent(&host, &p, &lent(), &mut |l| {
            said.push(l.to_owned());
        });
        (got, said.join("\n"))
    };
    assert_eq!(hold(&commit, None), (Ok(()), String::new()));
    assert!(host.calls.borrow().is_empty());
    assert_eq!(hold(&commit, Some("1.2.0")), (Ok(()), String::new()));
    {
        let calls = host.calls.borrow();
        let [(args, env)] = &calls[..] else {
            panic!("{calls:?}");
        };
        assert!(lent().env.iter().all(|e| env.contains(e)), "{env:?}");
        for secret in &lent().secrets {
            assert!(!args.iter().any(|a| a.contains(secret)), "{args:?}");
        }
    }
    let (got, said) = hold(&"b".repeat(40), Some("1.2.0"));
    let why = got.unwrap_err();
    assert!(why.contains(&format!("is at the commit {commit}")), "{why}");
    let (got, _) = hold(&commit, Some("1.3.0"));
    assert!(got.unwrap_err().contains("has no tag v1.3.0"));
    for secret in &lent().secrets {
        assert!(!format!("{why}{said}").contains(secret));
    }
}

/// Both lines that may be kept of a command's error fit whole, however long
/// the first is. What goes on for longer is cut, and shown to be.
#[test]
fn both_lines_of_an_error_are_heard_whole() {
    let said = format!("exit 78: {} / {}", "w".repeat(200), "r".repeat(200));
    assert_eq!(heard(&said), said);
    let endless = "x".repeat(9000);
    assert_eq!(heard(&endless), format!("{}...", &endless[..500]));
}
