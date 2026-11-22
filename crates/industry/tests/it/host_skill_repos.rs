//! Skills from other repositories, fetched and checked on the machine that
//! installs them: GitHub is a fake that serves a small tarball, and tar is
//! the real one, so what is listed is what a real unpack leaves.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use industry::host::skill_repos::{
    Fetched, clashes, fetch, install_steps, installed, pending, resolve, skills_dir, skills_in,
};
use provision::backend::Output;
use provision::create::Runner;
use settings::{InstalledSkillRepo, SkillRepo};
use testing::fake_http::{self, Answer};

const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
const TAG_OBJECT: &str = "aaaabbbbccccddddeeeeffff0000111122223333";
const TOKEN: &str = "ghp_skills_secret";

/// A fake GitHub API, and the storage its tarball redirects to, as
/// GitHub's does; every program runs for real.
struct GitHub {
    api: fake_http::Fake,
    storage: fake_http::Fake,
    /// Whether this machine may read the repository.
    readable: Arc<AtomicBool>,
    calls: RefCell<Vec<String>>,
}

impl GitHub {
    fn new(tarball: Vec<u8>) -> GitHub {
        let storage = fake_http::start_with(move |s| {
            if s.path == "/tarball" {
                Answer::bytes(200, tarball.clone())
            } else {
                Answer::new(404, "")
            }
        });
        let readable = Arc::new(AtomicBool::new(true));
        let may = readable.clone();
        let to = format!("{}/tarball", storage.url);
        let api = fake_http::start_with(move |s| {
            if !may.load(Ordering::SeqCst) {
                return Answer::new(404, r#"{"message":"Not Found"}"#);
            }
            match s.path.as_str() {
                "/repos/acme/skills/git/ref/tags/v1.0.0" => Answer::new(
                    200,
                    format!(
                        "{{\"ref\":\"refs/tags/v1.0.0\",\"object\":{{\"type\":\"tag\",\"sha\":\"{TAG_OBJECT}\"}}}}"
                    ),
                ),
                p if p == format!("/repos/acme/skills/git/tags/{TAG_OBJECT}") => Answer::new(
                    200,
                    format!(
                        "{{\"tag\":\"v1.0.0\",\"object\":{{\"type\":\"commit\",\"sha\":\"{COMMIT}\"}}}}"
                    ),
                ),
                p if p == format!("/repos/acme/skills/tarball/{COMMIT}") => {
                    Answer::new(302, "").with_header("location", &to)
                }
                _ => Answer::new(404, r#"{"message":"Not Found"}"#),
            }
        });
        GitHub {
            api,
            storage,
            readable,
            calls: RefCell::default(),
        }
    }

    fn call(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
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
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.call(program, args)
    }

    fn github_api(&self) -> String {
        self.api.url.clone()
    }
}

fn scratch() -> testing::TestDir {
    testing::TestDir::new("industry-skill-repos")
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

fn token() -> Option<&'static str> {
    Some(TOKEN)
}

/// The token each repository is read with: one, whichever it is.
fn token_for(_: &str) -> Result<String, String> {
    Ok(TOKEN.to_owned())
}

#[test]
fn a_tag_resolves_through_its_annotated_tag_to_the_commit() {
    let gh = GitHub::new(Vec::new());
    assert_eq!(resolve(&gh, &acme(None), token()).unwrap(), COMMIT);
}

#[test]
fn a_full_commit_is_its_own_commit_and_asks_github_nothing() {
    let gh = GitHub::new(Vec::new());
    let mut r = acme(None);
    r.git_ref = COMMIT.to_owned();
    assert_eq!(resolve(&gh, &r, token()).unwrap(), COMMIT);
    assert!(gh.api.seen().is_empty());
}

#[test]
fn a_ref_that_is_no_tag_is_refused_naming_the_repository() {
    let gh = GitHub::new(Vec::new());
    let mut r = acme(None);
    r.git_ref = "release-branch".to_owned();
    let e = resolve(&gh, &r, token()).unwrap_err();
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
}

#[test]
fn the_token_goes_to_the_api_alone_and_never_in_a_command_line() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    fetch(&gh, &[acme(Some("skills"))], &work, &token_for, &mut |_| {}).unwrap();
    assert!(gh.calls.borrow().iter().all(|c| !c.contains(TOKEN)));
    let asked = gh.api.seen();
    assert_eq!(
        asked.iter().map(fake_http::Seen::line).collect::<Vec<_>>(),
        [
            "GET /repos/acme/skills/git/ref/tags/v1.0.0".to_owned(),
            format!("GET /repos/acme/skills/git/tags/{TAG_OBJECT}"),
            format!("GET /repos/acme/skills/tarball/{COMMIT}"),
        ]
    );
    for s in &asked {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str()),
            "{}",
            s.line()
        );
    }
    let stored = gh.storage.seen();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].header("authorization"),
        None,
        "the storage gets no token"
    );
}

#[test]
fn a_repository_this_machine_cannot_read_names_it_and_no_token() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    gh.readable.store(false, Ordering::SeqCst);
    let e = fetch(&gh, &[acme(Some("skills"))], &work, &token_for, &mut |_| {}).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("closed repository"), "{e}");
    assert!(!e.contains(TOKEN), "{e}");
    assert!(
        !e.contains("Not Found"),
        "what GitHub answered stays out: {e}"
    );
}

#[test]
fn a_path_with_no_skill_is_refused() {
    let work = scratch();
    let gh = GitHub::new(fixture());
    // The repository's root holds skills/, not a skill.
    let e = fetch(&gh, &[acme(None)], &work, &token_for, &mut |_| {}).unwrap_err();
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
