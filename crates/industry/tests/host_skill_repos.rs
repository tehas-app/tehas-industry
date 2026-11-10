//! Skills from other repositories, fetched and checked on the machine that
//! installs them: GitHub is a fake that serves a small tarball, and tar is
//! the real one, so what is listed is what a real unpack leaves.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use industry::backend::Output;
use industry::create::Runner;
use industry::host::skill_repos::{
    Fetched, clashes, fetch, install_steps, installed, pending, resolve, skills_dir, skills_in,
};
use settings::{InstalledSkillRepo, SkillRepo};

const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
const TAG_OBJECT: &str = "aaaabbbbccccddddeeeeffff0000111122223333";
const TOKEN: &str = "ghp_skills_secret";

/// A command line and the environment it was given.
type WithEnv = (String, Vec<(String, String)>);

/// GitHub answers from here; every other program runs for real.
struct GitHub {
    tarball: Vec<u8>,
    /// Whether this machine may read the repository.
    readable: bool,
    calls: RefCell<Vec<String>>,
    envs: RefCell<Vec<WithEnv>>,
}

impl GitHub {
    fn new(tarball: Vec<u8>) -> GitHub {
        GitHub {
            tarball,
            readable: true,
            calls: RefCell::default(),
            envs: RefCell::default(),
        }
    }

    fn gh(&self, args: &[String]) -> Output {
        let path = args.get(1).map_or("", String::as_str);
        let ok = |stdout: Vec<u8>| Output {
            status: Some(0),
            stdout,
            stderr: String::new(),
        };
        if !self.readable {
            return Output {
                status: Some(1),
                stdout: Vec::new(),
                stderr: "gh: Not Found (HTTP 404)".to_owned(),
            };
        }
        match path {
            "repos/acme/skills/git/ref/tags/v1.0.0" => ok(format!(
                "{{\"ref\":\"refs/tags/v1.0.0\",\"object\":{{\"type\":\"tag\",\"sha\":\"{TAG_OBJECT}\"}}}}"
            )
            .into_bytes()),
            p if p == format!("repos/acme/skills/git/tags/{TAG_OBJECT}") => ok(format!(
                "{{\"tag\":\"v1.0.0\",\"object\":{{\"type\":\"commit\",\"sha\":\"{COMMIT}\"}}}}"
            )
            .into_bytes()),
            p if p == format!("repos/acme/skills/tarball/{COMMIT}") => ok(self.tarball.clone()),
            _ => Output {
                status: Some(1),
                stdout: Vec::new(),
                stderr: "gh: Not Found (HTTP 404)".to_owned(),
            },
        }
    }

    fn call(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        if program == "gh" {
            return Ok(self.gh(args));
        }
        let out = std::process::Command::new(program).args(args).output()?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl Runner for GitHub {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.call(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.call(program, args)
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs
            .borrow_mut()
            .push((format!("{program} {}", args.join(" ")), env.to_vec()));
        self.call(program, args)
    }
}

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-skill-repos-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn fixture() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/skills-repo.tar.gz"))
        .unwrap()
}

fn acme(path: Option<&str>) -> SkillRepo {
    SkillRepo {
        repo: "acme/skills".to_owned(),
        git_ref: "v1.0.0".to_owned(),
        path: path.map(str::to_owned),
    }
}

fn env() -> Vec<(String, String)> {
    vec![("GH_TOKEN".to_owned(), TOKEN.to_owned())]
}

/// The token each repository is read with: one, whichever it is.
fn token_for(_: &str) -> Result<String, String> {
    Ok(TOKEN.to_owned())
}

#[test]
fn a_tag_resolves_through_its_annotated_tag_to_the_commit() {
    let gh = GitHub::new(Vec::new());
    assert_eq!(resolve(&gh, &acme(None), &env()).unwrap(), COMMIT);
}

#[test]
fn a_full_commit_is_its_own_commit_and_asks_github_nothing() {
    let gh = GitHub::new(Vec::new());
    let mut r = acme(None);
    r.git_ref = COMMIT.to_owned();
    assert_eq!(resolve(&gh, &r, &env()).unwrap(), COMMIT);
    assert!(gh.calls.borrow().is_empty());
}

#[test]
fn a_ref_that_is_no_tag_is_refused_naming_the_repository() {
    let gh = GitHub::new(Vec::new());
    let mut r = acme(None);
    r.git_ref = "release-branch".to_owned();
    let e = resolve(&gh, &r, &env()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("\"release-branch\""), "{e}");
}

#[test]
fn the_fixture_unpacks_to_its_skills_and_leaves_the_rest() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    let got = fetch(&gh, &[acme(Some("skills"))], &work, &token_for, &mut |_| {}).unwrap();
    assert_eq!(
        got,
        vec![Fetched {
            installed: InstalledSkillRepo {
                repo: "acme/skills".to_owned(),
                commit: COMMIT.to_owned(),
                git_ref: "v1.0.0".to_owned(),
                skills: vec!["deploy".to_owned(), "review".to_owned()],
            },
            dir: work.join("0/skills"),
        }]
    );
    assert!(work.join("0/skills/review/scripts/check.sh").is_file());
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn the_token_travels_in_env_and_never_in_a_command_line() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    fetch(&gh, &[acme(Some("skills"))], &work, &token_for, &mut |_| {}).unwrap();
    assert!(gh.calls.borrow().iter().all(|c| !c.contains(TOKEN)));
    let envs = gh.envs.borrow();
    assert!(envs.iter().any(|(l, _)| l.contains("/tarball/")));
    for (line, e) in envs.iter() {
        assert!(
            e.iter().any(|(k, v)| k == "GH_TOKEN" && v == TOKEN),
            "{line}"
        );
    }
    drop(envs);
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn a_repository_this_machine_cannot_read_names_it_and_no_token() {
    let work = scratch();
    let mut gh = GitHub::new(fixture());
    gh.readable = false;
    let e = fetch(&gh, &[acme(Some("skills"))], &work, &token_for, &mut |_| {}).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("closed repository"), "{e}");
    assert!(!e.contains(TOKEN), "{e}");
    assert!(!e.contains("HTTP 404"), "what gh printed stays out: {e}");
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn a_path_with_no_skill_is_refused() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    // The repository's root holds skills/, not a skill.
    let e = fetch(&gh, &[acme(None)], &work, &token_for, &mut |_| {}).unwrap_err();
    assert!(e.contains("skills acme/skills at"), "{e}");
    assert!(e.contains("no skill"), "{e}");
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn a_skill_that_holds_a_link_is_refused() {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("deploy")).unwrap();
    std::fs::write(dir.join("deploy/SKILL.md"), "# deploy\n").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("deploy/passwd")).unwrap();
    let e = skills_in(&dir).unwrap_err();
    assert!(e.contains("skill deploy: passwd: a link"), "{e}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_path_through_a_link_is_refused() {
    let dir = scratch();
    let outside = scratch();
    std::fs::create_dir_all(outside.join("deploy")).unwrap();
    std::fs::write(outside.join("deploy/SKILL.md"), "# deploy\n").unwrap();
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("tools/skills")).unwrap();
    let e = skills_dir(&dir, Some("tools/skills")).unwrap_err();
    assert!(e.contains("skills is a link"), "{e}");
    assert_eq!(skills_dir(&dir, Some("tools")).unwrap(), dir.join("tools"));
    assert_eq!(skills_dir(&dir, None).unwrap(), dir);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn a_skill_named_as_a_file_beside_the_skills_is_refused() {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("REPOS")).unwrap();
    std::fs::write(dir.join("REPOS/SKILL.md"), "# no\n").unwrap();
    let e = skills_in(&dir).unwrap_err();
    assert!(e.contains("\"REPOS\""), "{e}");
    std::fs::remove_dir_all(dir).unwrap();
}

fn fetched(repo: &str, skills: &[&str]) -> Fetched {
    Fetched {
        installed: InstalledSkillRepo {
            repo: repo.to_owned(),
            commit: COMMIT.to_owned(),
            git_ref: COMMIT.to_owned(),
            skills: skills.iter().map(|s| (*s).to_owned()).collect(),
        },
        dir: PathBuf::from(format!("/work/{repo}")),
    }
}

#[test]
fn every_clash_is_named_and_none_wins() {
    let release = vec!["millwright".to_owned()];
    let found = clashes(
        &release,
        &[
            fetched("acme/skills", &["deploy", "millwright"]),
            fetched("other/more", &["deploy", "tidy"]),
        ],
    );
    assert_eq!(
        found,
        vec![
            "skills acme/skills: skill millwright is one of the release's skills".to_owned(),
            "skills other/more: skill deploy is a skill of acme/skills too".to_owned(),
        ]
    );
    assert!(clashes(&release, &[fetched("acme/skills", &["deploy"])]).is_empty());
}

#[test]
fn the_steps_copy_each_skill_then_the_record() {
    let steps = install_steps(
        &[
            fetched("acme/skills", &["deploy"]),
            fetched("other/more", &["tidy"]),
        ],
        Path::new("/skills"),
        Path::new("/work/REPOS"),
    );
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", s.program, s.args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        vec![
            "cp -a /work/acme/skills/deploy /skills/deploy",
            "cp -a /work/other/more/tidy /skills/tidy",
            "install -m 0644 /work/REPOS /skills/REPOS",
        ]
    );
    assert!(install_steps(&[], Path::new("/skills"), Path::new("/work/REPOS")).is_empty());
}

#[test]
fn a_change_of_repository_or_ref_is_pending_and_the_same_is_not() {
    let have = installed(Path::new("/nonexistent"));
    assert!(have.is_empty());
    assert!(!pending(&[], &have));
    assert!(pending(&[acme(None)], &have));
    let have = vec![InstalledSkillRepo {
        repo: "acme/skills".to_owned(),
        commit: COMMIT.to_owned(),
        git_ref: "v1.0.0".to_owned(),
        skills: vec!["deploy".to_owned()],
    }];
    assert!(!pending(&[acme(Some("skills"))], &have));
    let mut moved = acme(None);
    moved.git_ref = "v1.1.0".to_owned();
    assert!(pending(&[moved], &have));
    assert!(pending(&[], &have));
}
