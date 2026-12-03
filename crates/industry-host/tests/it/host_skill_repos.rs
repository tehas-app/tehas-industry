//! Skills from other repositories, fetched and checked on the machine that
//! installs them: the code host is tehas's fake site over a `World` (I4
//! slice 22b), and tar is the real one, unpacking the fixture's tarball in
//! place of the fake's archive, so what is listed is what a real unpack
//! leaves.

use crate::common::line;
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use industry_host::{
    Fetched, clashes, fetch, installed, pending, resolve,
    skill_repos_install_steps as install_steps, skills_dir, skills_in,
};
use provision::backend::Output;
use provision::create::Runner;
use provision::github::{App, Reach};
use settings::{InstalledSkillRepo, SkillRepo};
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{Actor, Scope, Site};

/// A commit, as the pure tests name one.
const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// A key made for these tests alone.
const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

/// The code host, `acme/skills` with the tag `v1.0.0` on one commit; every
/// program runs for real, tar on the fixture's tarball.
struct GitHub {
    world: World,
    commit: String,
    calls: RefCell<Vec<String>>,
    /// The site refuses every ask for a token.
    no_tokens: bool,
}

/// `site`, refusing every ask for a token as the factory's.
fn no_tokens(site: FakeSite) -> Faulty<FakeSite> {
    Faulty::new(site)
        .on(Op::Identity(IdentityOp::Token), Fault::SignedOut)
        .on(Op::Identity(IdentityOp::TokenOver), Fault::SignedOut)
}

impl GitHub {
    /// The repository, private or public to a stranger, tagged or not.
    fn new(private: bool, tagged: bool) -> GitHub {
        let mut world = World::new().named("acme/skills");
        if private {
            world = world.private();
        }
        let commit = world.push("main", "skills", "someone");
        if tagged {
            world = world.tag("v1.0.0", &commit);
        }
        GitHub {
            world,
            commit: commit.as_str().to_owned(),
            calls: RefCell::default(),
            no_tokens: false,
        }
    }

    fn call(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let mut args = args.to_vec();
        // The fake's archive stands for GitHub's tarball: tar unpacks the
        // fixture in its place.
        if program == "tar" && args.first().is_some_and(|a| a == "-xzf") {
            args[1] = fixture().display().to_string();
        }
        let out = std::process::Command::new(program).args(&args).output()?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            stderr_bytes: 0,
        })
    }
}

impl Runner for GitHub {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.call(program, args)
    }

    fn code_host_site(&self, repo: &str, _reach: Reach) -> Result<Arc<dyn Site>, String> {
        assert_eq!(repo, "acme/skills");
        let site = FakeSite::new(&self.world);
        Ok(if self.no_tokens {
            Arc::new(no_tokens(site))
        } else {
            Arc::new(site)
        })
    }
}

fn scratch() -> testing::TestDir {
    testing::TestDir::new("industry-skill-repos")
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/skills-repo.tar.gz")
}

fn acme(path: Option<&str>) -> SkillRepo {
    SkillRepo {
        repo: "acme/skills".to_owned(),
        git_ref: "v1.0.0".to_owned(),
        path: path.map(str::to_owned),
    }
}

/// Who the host reads as: industry's App.
fn app() -> Reach {
    Reach::App(App {
        id: 5452597,
        pem: KEY.to_owned(),
    })
}

#[test]
fn a_tag_resolves_to_its_commit() {
    let gh = GitHub::new(true, true);
    assert_eq!(resolve(&gh, &acme(None), &app()).unwrap(), gh.commit);
}

#[test]
fn a_full_commit_is_its_own_commit_and_asks_github_nothing() {
    let gh = GitHub::new(true, true);
    let mut r = acme(None);
    r.git_ref = gh.commit.clone();
    assert_eq!(resolve(&gh, &r, &app()).unwrap(), gh.commit);
    assert_eq!(gh.world.sent(), 0);
}

#[test]
fn a_ref_that_is_no_tag_is_refused_naming_the_repository() {
    let gh = GitHub::new(true, true);
    let mut r = acme(None);
    r.git_ref = "release-branch".to_owned();
    let e = resolve(&gh, &r, &app()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("\"release-branch\""), "{e}");
}

#[test]
fn the_fixture_unpacks_to_its_skills_and_leaves_the_rest() {
    let work = scratch();
    let gh = GitHub::new(true, true);
    let got = fetch(&gh, &[acme(Some("skills"))], &work, &app(), &mut |_| {}).unwrap();
    assert_eq!(
        got,
        vec![Fetched {
            installed: InstalledSkillRepo {
                repo: "acme/skills".to_owned(),
                commit: gh.commit.clone(),
                git_ref: "v1.0.0".to_owned(),
                skills: vec!["deploy".to_owned(), "review".to_owned()],
            },
            dir: work.join("0/skills"),
        }]
    );
    assert!(work.join("0/skills/review/scripts/check.sh").is_file());
}

/// A private repository is read as the App, with a token that reads code
/// over it alone; a public one with no credential. No token is in a
/// command line.
#[test]
fn a_private_repository_is_read_with_a_token_and_a_public_one_with_none() {
    let work = scratch();
    let gh = GitHub::new(true, true);
    fetch(&gh, &[acme(Some("skills"))], &work, &app(), &mut |_| {}).unwrap();
    let files = Actor::Ours(Scope::Files);
    assert_eq!(gh.world.sent_by(&files), 2, "the tag and the tarball");
    assert!(gh.calls.borrow().iter().all(|c| !c.starts_with("gh ")));

    let work = scratch();
    let gh = GitHub::new(false, true);
    fetch(&gh, &[acme(Some("skills"))], &work, &app(), &mut |_| {}).unwrap();
    assert_eq!(gh.world.sent_by(&files), 0);
    assert_eq!(
        gh.world.sent_by(&Actor::Anonymous),
        4,
        "each read's facts, the tag and the tarball"
    );
}

/// The host holds no token of its own: the port reads as the App, so a
/// site that refuses every token ask still reads the repository. The
/// token on the wire is the adapter's (github-client's `command_site`).
#[test]
fn the_host_reads_a_private_repository_holding_no_token() {
    let work = scratch();
    let mut gh = GitHub::new(true, true);
    gh.no_tokens = true;
    fetch(&gh, &[acme(Some("skills"))], &work, &app(), &mut |_| {}).unwrap();
    assert_eq!(gh.world.sent_by(&Actor::Ours(Scope::Files)), 2);
}

#[test]
fn a_repository_this_machine_cannot_read_names_it() {
    let work = scratch();
    let gh = GitHub::new(true, false);
    let e = fetch(&gh, &[acme(Some("skills"))], &work, &app(), &mut |_| {}).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("closed repository"), "{e}");
    assert!(!e.contains("PRIVATE KEY"), "{e}");
}

#[test]
fn a_path_with_no_skill_is_refused() {
    let work = scratch();
    let gh = GitHub::new(true, true);
    // The repository's root holds skills/, not a skill.
    let e = fetch(&gh, &[acme(None)], &work, &app(), &mut |_| {}).unwrap_err();
    assert!(e.contains("skills acme/skills at"), "{e}");
    assert!(e.contains("no skill"), "{e}");
}

#[test]
fn a_skill_that_holds_a_link_is_refused() {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("deploy")).unwrap();
    std::fs::write(dir.join("deploy/SKILL.md"), "# deploy\n").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("deploy/passwd")).unwrap();
    let e = skills_in(&dir).unwrap_err();
    assert!(e.contains("skill deploy: passwd: a link"), "{e}");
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
    assert_eq!(skills_dir(&dir, None).unwrap(), dir.path());
}

#[test]
fn a_skill_named_as_a_file_beside_the_skills_is_refused() {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("REPOS")).unwrap();
    std::fs::write(dir.join("REPOS/SKILL.md"), "# no\n").unwrap();
    let e = skills_in(&dir).unwrap_err();
    assert!(e.contains("\"REPOS\""), "{e}");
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
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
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

/// The record is read from `REPOS` beside the skills; a comment and a line
/// that does not read are passed over, and no file is none.
#[test]
fn installed_reads_the_record_beside_the_skills() {
    let d = testing::TestDir::new("industry-skill-repos-installed");
    std::fs::write(
        d.join("REPOS"),
        format!("# a comment\nacme/skills {COMMIT} v1.0.0 deploy review\nbroken line\n"),
    )
    .unwrap();
    assert_eq!(
        installed(&d),
        vec![InstalledSkillRepo {
            repo: "acme/skills".to_owned(),
            commit: COMMIT.to_owned(),
            git_ref: "v1.0.0".to_owned(),
            skills: vec!["deploy".to_owned(), "review".to_owned()],
        }]
    );
    assert!(installed(&d.join("elsewhere")).is_empty());
}
