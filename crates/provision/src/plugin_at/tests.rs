use super::*;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;

pub(crate) const REPO: &str = "https://example.org/acme/notes";

/// The real git, which finds `REPO` in a folder.
pub(crate) struct Moved {
    pub(crate) to: PathBuf,
    /// Overrides the bound on a file.
    pub(crate) blocks: Option<&'static str>,
}

impl Runner for Moved {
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
        let mut args = args.to_vec();
        if let (Some(blocks), Some(at)) = (
            self.blocks,
            args.iter().position(|a| a == releases::FILE_BLOCKS),
        ) {
            args[at] = blocks.to_owned();
        }
        let mut env = env.to_vec();
        // After what git was given already, so that nothing of it is lost.
        let had = env
            .iter()
            .position(|(k, _)| k == "GIT_CONFIG_COUNT")
            .map_or(0, |at| env.remove(at).1.parse::<usize>().unwrap());
        let moved = format!("url.file://{}.insteadOf", self.to.display());
        for (at, (k, v)) in [(moved.as_str(), REPO), ("protocol.file.allow", "always")]
            .into_iter()
            .enumerate()
        {
            let at = had + at;
            env.push((format!("GIT_CONFIG_KEY_{at}"), k.to_owned()));
            env.push((format!("GIT_CONFIG_VALUE_{at}"), v.to_owned()));
        }
        env.push(("GIT_CONFIG_COUNT".to_owned(), (had + 2).to_string()));
        crate::create::System.ask_git(program, &args, &env, cap, bound)
    }
}

pub(crate) struct Repo(testing::TestDir);

impl Repo {
    pub(crate) fn new(name: &str) -> Repo {
        let repo = Repo(testing::TestDir::new(name));
        repo.git(&["init", "--quiet"]);
        repo
    }
    pub(crate) fn git(&self, args: &[&str]) -> String {
        let out = Command::new(argv_owners::GIT_PROGRAM)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(&*self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        let said = out.stdout.trim_ascii().to_vec();
        String::from_utf8(said).unwrap()
    }
    pub(crate) fn commit(&self) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", "x"]);
        self.git(&["rev-parse", "HEAD"])
    }
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(name), bytes).unwrap();
    }
    pub(crate) fn runner(&self) -> Moved {
        Moved {
            to: self.0.to_path_buf(),
            blocks: None,
        }
    }
    fn read(&self, commit: &str) -> Result<Vec<u8>, String> {
        manifest(&self.runner(), REPO, commit)
    }
}

#[test]
fn the_manifest_is_read_at_the_commit_and_not_at_the_newest() {
    let repo = Repo::new("plugin-at-commit");
    repo.write(MANIFEST, b"{\"old\": 1}\n");
    let old = repo.commit();
    repo.write(MANIFEST, b"{\"new\": 1}\n");
    let new = repo.commit();
    assert_eq!(repo.read(&old).unwrap(), b"{\"old\": 1}\n");
    assert_eq!(repo.read(&new).unwrap(), b"{\"new\": 1}\n");
}

#[test]
fn a_tag_gives_its_commit_and_a_missing_one_none() {
    let repo = Repo::new("plugin-at-tag");
    let commit = repo.commit();
    repo.git(&["tag", "-a", "-m", "x", "v1.2.0"]);
    repo.commit();
    let r = repo.runner();
    assert_eq!(tagged(&r, REPO, "1.2.0").unwrap(), Some(commit));
    assert_eq!(tagged(&r, REPO, "1.3.0").unwrap(), None);
}

#[test]
fn a_commit_the_repository_lacks_is_refused_by_name() {
    let repo = Repo::new("plugin-at-lacks");
    repo.commit();
    let gone = "1".repeat(40);
    let why = repo.read(&gone).unwrap_err();
    assert!(
        why.starts_with(&format!(
            "{MANIFEST} of {REPO} at {gone}: git could not get it: "
        )),
        "{why}"
    );
    for no_commit in ["HEAD", "--all", "+HEAD:refs/heads/x"] {
        assert!(repo.read(no_commit).unwrap_err().contains("no full commit"));
    }
}

/// A tag may name a folder, whose manifest reads as well as a commit's.
#[test]
fn an_id_that_is_no_commit_is_refused() {
    let repo = Repo::new("plugin-at-tree");
    repo.write(MANIFEST, b"{}");
    repo.commit();
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    repo.git(&["tag", "v1.0.0", &tree]);
    let named = tagged(&repo.runner(), REPO, "1.0.0").unwrap();
    assert_eq!(named.as_ref(), Some(&tree));
    let why = repo.read(&tree).unwrap_err();
    assert!(why.ends_with("that is no commit"), "{why}");
}

#[test]
fn a_repository_with_no_manifest_at_its_root_is_refused() {
    let repo = Repo::new("plugin-at-none");
    std::fs::create_dir(repo.0.join("sub")).unwrap();
    repo.write(&format!("sub/{MANIFEST}"), b"{}");
    let why = repo.read(&repo.commit()).unwrap_err();
    assert!(why.ends_with("there is no such file"), "{why}");
}

#[test]
fn a_link_or_a_folder_in_its_place_is_refused() {
    let repo = Repo::new("plugin-at-link");
    std::os::unix::fs::symlink("/etc/hostname", repo.0.join(MANIFEST)).unwrap();
    let link = repo.commit();
    std::fs::remove_file(repo.0.join(MANIFEST)).unwrap();
    std::fs::create_dir(repo.0.join(MANIFEST)).unwrap();
    repo.write(&format!("{MANIFEST}/x"), b"{}");
    let folder = repo.commit();
    let why = repo.read(&link).unwrap_err();
    assert!(why.ends_with("it is not a plain file"), "{why}");
    assert!(repo.read(&folder).is_err());
}

#[test]
fn an_executable_manifest_reads() {
    let repo = Repo::new("plugin-at-exec");
    repo.write(MANIFEST, b"{}");
    let open = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(repo.0.join(MANIFEST), open).unwrap();
    assert_eq!(repo.read(&repo.commit()).unwrap(), b"{}");
}

#[test]
fn the_longest_manifest_reads_and_one_byte_more_is_refused() {
    let repo = Repo::new("plugin-at-long");
    repo.write(MANIFEST, &vec![b' '; MANIFEST_MAX]);
    let most = repo.commit();
    repo.write(MANIFEST, &vec![b' '; MANIFEST_MAX + 1]);
    let more = repo.commit();
    assert_eq!(repo.read(&most).unwrap().len(), MANIFEST_MAX);
    let why = repo.read(&more).unwrap_err();
    assert!(why.contains("it has 65537 bytes"), "{why}");
}

/// 400 kB that do not pack, under a bound of 100 kB for one file: in files of
/// 8 kB, so it holds only while all of them come in one pack.
#[test]
fn a_fetch_that_writes_past_its_bound_is_ended() {
    let repo = Repo::new("plugin-at-big");
    repo.write(MANIFEST, b"{}");
    let mut x = 1u64;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x.to_le_bytes()
    })
    .take(50_000)
    .flatten()
    .collect();
    for (n, part) in noise.chunks(8000).enumerate() {
        repo.write(&format!("part{n}"), part);
    }
    let commit = repo.commit();
    assert_eq!(repo.read(&commit).unwrap(), b"{}");
    let small = Moved {
        blocks: Some("200"),
        ..repo.runner()
    };
    assert!(manifest(&small, REPO, &commit).is_err());
}

/// The one door in is https: without the test's own leave for a folder, git
/// is not let near it.
#[test]
fn an_address_that_is_not_https_is_not_asked() {
    let repo = Repo::new("plugin-at-file");
    repo.write(MANIFEST, b"{}");
    let commit = repo.commit();
    let url = format!("file://{}", repo.0.display());
    let why = manifest(&crate::create::System, &url, &commit).unwrap_err();
    assert!(why.contains("transport 'file' not allowed"), "{why}");
}

/// Every git gets no account, no setting of this machine's, no redirect and
/// no hook, and the folder is gone after a good end and a bad one.
#[test]
fn git_is_given_nothing_of_this_machine_and_the_folder_goes() {
    struct Seen<'a>(Moved, &'a std::cell::RefCell<Vec<Vec<String>>>);
    impl Runner for Seen<'_> {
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
            let given: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            assert_eq!(
                given,
                [
                    "GIT_CONFIG_NOSYSTEM=1",
                    "GIT_CONFIG_GLOBAL=/dev/null",
                    "GIT_TERMINAL_PROMPT=0",
                    "GIT_ASKPASS=",
                    "HOME=/nonexistent",
                    "LC_ALL=C",
                ]
            );
            self.1.borrow_mut().push(args.to_vec());
            self.0.ask_git(program, args, env, cap, bound)
        }
    }
    let repo = Repo::new("plugin-at-seen");
    repo.write(MANIFEST, b"{}");
    let commit = repo.commit();
    let seen = std::cell::RefCell::default();
    let r = Seen(repo.runner(), &seen);
    manifest(&r, REPO, &commit).unwrap();
    manifest(&r, REPO, &"1".repeat(40)).unwrap_err();
    let seen = seen.borrow();
    assert_eq!(seen.len(), 7);
    for args in seen.iter() {
        for config in [
            "credential.helper=",
            "protocol.allow=never",
            "protocol.https.allow=always",
            "http.followRedirects=false",
            "core.hooksPath=/dev/null",
            "fetch.recurseSubmodules=false",
        ] {
            let at = args.iter().position(|a| a == config);
            assert_eq!(at.map(|at| args[at - 1].as_str()), Some("-c"), "{config}");
        }
        let dir = args.iter().position(|a| a == "-C").unwrap() + 1;
        assert!(!Path::new(&args[dir]).exists(), "{}", args[dir]);
    }
}

/// More than was asked for is no answer, whatever git's exit says.
#[test]
fn an_answer_past_its_cap_is_refused() {
    let out = |n| Output {
        status: Some(0),
        stdout: vec![b'x'; n],
        ..Output::default()
    };
    assert_eq!(answer("it", out(5), 5).unwrap().len(), 5);
    let why = answer("it", out(6), 5).unwrap_err();
    assert_eq!(why, "it: git's answer is longer than 5 bytes");
}
