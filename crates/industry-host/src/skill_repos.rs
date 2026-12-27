//! Skills from other repositories (spec `2026-11-05-skills-repos.md`). Each
//! `[[skills]]` repository is fetched at its pinned ref on the machine that
//! runs the install, read through the child host of the asking (I-P17b): as
//! a stranger where it is shown, else with the one files token minted for
//! that repository alone, and checked there against the release's skills
//! and the other repositories'. Only then are the steps built that copy
//! them in, beside the release's skills and in the same list, so a clash or
//! a repository that cannot be read stops the install before anything on
//! the host changes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use settings::{InstalledSkillRepo, SKILL_REPOS_FILE, SkillRepo};

use provision::create::{Runner, Step, run_steps};
use tehas_ports::{Actor, Site};

/// A repository fetched and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// What [`SKILL_REPOS_FILE`] says of it once it is in place.
    pub installed: InstalledSkillRepo,
    /// The directory on this machine that holds its skills, one each.
    pub dir: PathBuf,
}

/// The repositories the host has in place, from [`SKILL_REPOS_FILE`] beside
/// `skills`; none when the file is not there.
pub fn installed(skills: &Path) -> Vec<InstalledSkillRepo> {
    std::fs::read_to_string(skills.join(SKILL_REPOS_FILE))
        .map(|t| settings::installed_skill_repos(&t))
        .unwrap_or_default()
}

/// Whether the settings name other repositories, or other refs, than the
/// host has in place: the next upgrade has skills to put in place even
/// when its release is the one there.
pub fn pending(wanted: &[SkillRepo], have: &[InstalledSkillRepo]) -> bool {
    wanted.len() != have.len()
        || wanted
            .iter()
            .zip(have)
            .any(|(w, h)| w.repo != h.repo || w.git_ref != h.git_ref)
}

/// The commit `repo`'s ref names, read as `by` by the reader's rule
/// (`provision::releases::commit_of`): through `site`, and as a stranger by
/// git. A full commit is itself and asks nobody; any other ref must be a
/// tag of the repository, an annotated one followed to its commit, so a
/// branch never installs.
pub fn resolve<R: Runner>(
    r: &R,
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &SkillRepo,
) -> Result<String, String> {
    if repo.pinned_by_commit() {
        return Ok(repo.git_ref.clone());
    }
    let found = provision::releases::commit_of(r, site, by, &repo.repo, &repo.git_ref)
        .map_err(|e| format!("skills {}: {e}", repo.repo))?;
    if settings::is_commit(&found) {
        return Ok(found);
    }
    Err(format!(
        "skills {}: tag {:?} does not name a commit",
        repo.repo, repo.git_ref
    ))
}

/// Each repository fetched into a directory of its own under `work`, at
/// the commit its ref names, and its skills listed. `read` makes the
/// site of each repository by the asking: as a stranger where it is
/// shown, else as the child that holds the one files token of that
/// repository; the eye that answered decides the actor of every read
/// made on the site, and the archive goes by the resolved commit and
/// never by the tag again.
pub fn fetch<R: Runner>(
    r: &R,
    repos: &[SkillRepo],
    work: &Path,
    say: &mut impl FnMut(&str),
    read: &mut impl FnMut(&str) -> Result<(Arc<dyn Site>, bool), String>,
) -> Result<Vec<Fetched>, String> {
    let mut out = Vec::new();
    std::fs::create_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
    for (i, repo) in repos.iter().enumerate() {
        let (site, shown) = read(&repo.repo)?;
        let by = provision::releases::files_actor(shown);
        let commit = resolve(r, &site, by.clone(), repo)?;
        say(&format!("fetch the skills of {} at {commit}", repo.repo));
        let tarball = work.join(format!("{i}.tar.gz"));
        let unpacked = work.join(i.to_string());
        provision::releases::archive_source(&site, by, &repo.repo, &commit, &tarball)
            .map_err(|e| format!("skills {}: {e}", repo.repo))?;
        run_steps(
            r,
            &[
                Step::new(
                    &format!("a directory for the skills of {}", repo.repo),
                    "install",
                    vec![
                        "-d".into(),
                        "-m".into(),
                        "0700".into(),
                        unpacked.display().to_string(),
                    ],
                ),
                // GitHub's tarball has one directory at its top, named
                // after the repository and commit.
                Step::new(
                    &format!("unpack the skills of {}", repo.repo),
                    "tar",
                    vec![
                        "-xzf".into(),
                        tarball.display().to_string(),
                        "-C".into(),
                        unpacked.display().to_string(),
                        "--strip-components=1".into(),
                        "--no-same-owner".into(),
                    ],
                ),
            ],
            say,
        )?;
        let at = format!("skills {} at {commit}", repo.repo);
        let dir = skills_dir(&unpacked, repo.path.as_deref()).map_err(|e| format!("{at}: {e}"))?;
        let skills = skills_in(&dir).map_err(|e| format!("{at}: {e}"))?;
        out.push(Fetched {
            installed: InstalledSkillRepo {
                repo: repo.repo.clone(),
                commit,
                git_ref: repo.git_ref.clone(),
                skills,
            },
            dir,
        });
    }
    Ok(out)
}

/// The directory under `unpacked` that `path` names, each part of it a
/// directory and none a link: a link there, say `skills -> /etc`, would have
/// the install list and copy what lies outside the repository.
pub fn skills_dir(unpacked: &Path, path: Option<&str>) -> Result<PathBuf, String> {
    let mut dir = unpacked.to_path_buf();
    for part in path.into_iter().flat_map(|p| p.split('/')) {
        dir.push(part);
        let t = std::fs::symlink_metadata(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .file_type();
        if !t.is_dir() {
            return Err(format!(
                "path {:?}: {part} is a link or not a directory",
                path.unwrap_or_default()
            ));
        }
    }
    Ok(dir)
}

/// The skills directly under `dir`: each directory with a `SKILL.md`,
/// sorted. A skill whose name cannot stand beside the release's, or that
/// holds a link or anything but files and directories, is refused, as is a
/// `dir` with no skill at all.
pub fn skills_in(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let t = e
            .file_type()
            .map_err(|err| format!("{}: {err}", e.path().display()))?;
        if !t.is_dir() || !e.path().join("SKILL.md").is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if !settings::is_skill_name(&name) {
            return Err(format!(
                "skill {name:?} is not a name that can stand beside the release's skills"
            ));
        }
        plain(&e.path()).map_err(|p| format!("skill {name}: {p}"))?;
        out.push(name);
    }
    if out.is_empty() {
        return Err("no skill (a directory with a SKILL.md) there".to_owned());
    }
    out.sort();
    Ok(out)
}

/// `dir` holds files and directories alone: a link could reach past the
/// skill once it is copied to the host and into the workshop's container.
fn plain(dir: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let t = e
            .file_type()
            .map_err(|err| format!("{}: {err}", e.path().display()))?;
        if t.is_dir() {
            plain(&e.path())?;
        } else if !t.is_file() {
            return Err(format!(
                "{}: a link or special file, which a skill may not hold",
                e.file_name().to_string_lossy()
            ));
        }
    }
    Ok(())
}

/// The release's skills: each directory under its unpacked `skills/`.
pub fn release_skills(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            out.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    Ok(out)
}

/// Every skill name a clash: a repository's skill named as one of the
/// release's, or as another repository's. Each is refused, so no skill
/// quietly wins over another.
pub fn clashes(release: &[String], fetched: &[Fetched]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, f) in fetched.iter().enumerate() {
        for s in &f.installed.skills {
            if release.contains(s) {
                out.push(format!(
                    "skills {}: skill {s} is one of the release's skills",
                    f.installed.repo
                ));
            }
            if let Some(other) = fetched[..i].iter().find(|o| o.installed.skills.contains(s)) {
                out.push(format!(
                    "skills {}: skill {s} is a skill of {} too",
                    f.installed.repo, other.installed.repo
                ));
            }
        }
    }
    out
}

/// The steps that copy each fetched skill into `skills`, after the release's
/// are in place there, and then `record`, which holds [`SKILL_REPOS_FILE`]'s
/// text, beside them. None when no repository was fetched.
pub fn install_steps(fetched: &[Fetched], skills: &Path, record: &Path) -> Vec<Step> {
    if fetched.is_empty() {
        return Vec::new();
    }
    let mut steps = Vec::new();
    for f in fetched {
        for s in &f.installed.skills {
            steps.push(Step::new(
                &format!("put the skill {s} of {} in place", f.installed.repo),
                "cp",
                vec![
                    "-a".into(),
                    f.dir.join(s).display().to_string(),
                    skills.join(s).display().to_string(),
                ],
            ));
        }
    }
    steps.push(Step::new(
        "say which repositories the skills came from",
        "install",
        vec![
            "-m".into(),
            "0644".into(),
            record.display().to_string(),
            skills.join(SKILL_REPOS_FILE).display().to_string(),
        ],
    ));
    steps
}

/// What the install says of each repository it put in place.
pub fn put_lines(fetched: &[Fetched]) -> Vec<String> {
    fetched
        .iter()
        .map(|f| {
            format!(
                "skills of {} at {} ({}): {}",
                f.installed.repo,
                f.installed.commit,
                f.installed.git_ref,
                f.installed.skills.join(", ")
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! The laws of the module, with the eye answering through the seam.
    use super::*;
    use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
    const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
    const FILES: Actor = Actor::Ours(tehas_ports::Scope::Files);
    const SKILLS: Option<&str> = Some("skills");
    #[derive(Default)]
    struct Swap {
        /// Every line the fetch asked, as it asked it, in order.
        asked: std::cell::RefCell<Vec<String>>,
        /// What git says of a public repository's tag.
        git: String,
        /// How often git was asked.
        told: std::cell::Cell<usize>,
    }
    impl Runner for Swap {
        fn machines(&self) -> impl provision::Machines + '_ {
            provision::over_runner(self)
        }
        fn machine_host(&self) -> impl provision::MachineHost + '_ {
            provision::over_runner(self)
        }
        fn ask(&self, p: &str, a: &[String]) -> std::io::Result<provision::Output> {
            self.asked.borrow_mut().push(format!("{p} {}", a.join(" ")));
            // Every program runs for real; tar takes the fixture's,
            // as the fake's archive is no tarball.
            let mut a = a.to_vec();
            if p == "tar" && a[0] == "-xzf" {
                a[1] = fixture().display().to_string();
            }
            eprintln!("RUN {p} {a:?}");
            provision::create::System.ask(p, &a)
        }
        fn run(&self, p: &str, a: &[String]) -> std::io::Result<provision::Output> {
            self.ask(p, a)
        }
        /// git alone is run with an environment, and it asks no network here.
        fn ask_env(
            &self,
            p: &str,
            a: &[String],
            _: &[(String, String)],
        ) -> std::io::Result<provision::Output> {
            // Within its bounds, which a shell sets before it.
            assert_eq!(p, "sh", "{a:?}");
            assert!(a.iter().any(|w| w == argv_owners::GIT_PROGRAM), "{a:?}");
            self.told.set(self.told.get() + 1);
            Ok(provision::Output {
                status: Some(0),
                stdout: self.git.clone().into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            })
        }
    }
    fn world(private: bool) -> (World, String) {
        let mut w = World::new().named("acme/skills");
        if private {
            w = w.private();
        }
        let c = w.push("main", "skills", "someone");
        (w.tag("v1.0.0", &c), c.as_str().to_owned())
    }
    fn site(w: &World) -> Arc<dyn Site> {
        let f = Faulty::new(FakeSite::new(w)).on(Op::Identity(IdentityOp::Me), Fault::SignedOut);
        Arc::new(f)
    }
    /// One repository through `fetch`: the eye hands back this site and
    /// says whether it is shown; the actor of every read follows.
    fn fetch_one(w: &World, shown: bool, path: Option<&str>) -> Result<Vec<Fetched>, String> {
        fetch_over(&Swap::default(), w, shown, path)
    }
    fn fetch_over(
        r: &Swap,
        w: &World,
        shown: bool,
        path: Option<&str>,
    ) -> Result<Vec<Fetched>, String> {
        let s = site(w);
        let mut eye = |_: &str| Ok((s.clone(), shown));
        fetch(r, &[acme(path)], &scratch(), &mut |_| {}, &mut eye)
    }
    /// What the files token of `w`'s repository is told of `repo`'s ref.
    fn asked(w: &World, repo: &SkillRepo) -> Result<String, String> {
        resolve(&Swap::default(), &site(w), FILES, repo)
    }
    fn scratch() -> testing::TestDir {
        testing::TestDir::new("skill-repos")
    }
    fn fixture() -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/skills-repo.tar.gz"
        ))
    }
    fn acme(path: Option<&str>) -> SkillRepo {
        SkillRepo {
            repo: "acme/skills".into(),
            git_ref: "v1.0.0".into(),
            path: path.map(str::to_owned),
        }
    }
    fn fetched(repo: &str, skills: &[&str]) -> Fetched {
        let line = format!("{repo} {COMMIT} {COMMIT} {}", skills.join(" "));
        Fetched {
            installed: settings::installed_skill_repos(&line).remove(0),
            dir: format!("/work/{repo}").into(),
        }
    }
    fn step_line(s: &Step) -> String {
        let l = s.line().unwrap();
        format!("{} {}", l.program, l.args.join(" "))
    }
    #[test]
    fn a_tag_resolves_to_its_commit() {
        let (w, c) = world(true);
        assert_eq!(asked(&w, &acme(None)).unwrap(), c);
    }
    #[test]
    fn a_full_commit_is_its_own_commit_and_asks_github_nothing() {
        let (w, c) = world(true);
        let mut r = acme(None);
        r.git_ref = c.clone();
        assert_eq!(asked(&w, &r).unwrap(), c);
        assert_eq!(w.sent(), 0);
    }
    #[test]
    fn a_ref_that_is_no_tag_is_refused_naming_the_repository() {
        let (w, _) = world(true);
        let mut r = acme(None);
        r.git_ref = "release-branch".into();
        let e = asked(&w, &r).unwrap_err();
        assert!(e.contains("skills acme/skills"), "{e}");
        assert!(e.contains("\"release-branch\""), "{e}");
    }
    #[test]
    fn the_fixture_unpacks_to_its_skills_and_leaves_the_rest() {
        let (w, c) = world(true);
        let work = scratch();
        let s = site(&w);
        let mut eye = |_: &str| Ok((s.clone(), false));
        let got = fetch(
            &Swap::default(),
            &[acme(SKILLS)],
            &work,
            &mut |_| {},
            &mut eye,
        )
        .unwrap();
        assert_eq!(got[0].installed.repo, "acme/skills");
        assert_eq!(got[0].installed.commit, c);
        assert_eq!(got[0].installed.git_ref, "v1.0.0");
        assert_eq!(got[0].installed.skills, ["deploy", "review"]);
        assert_eq!(got[0].dir, work.join("0/skills"));
        assert!(work.join("0/skills/review/scripts/check.sh").is_file());
    }
    /// The eye's answer is the credential of the read: not shown is read
    /// by the files actor, shown is read as a stranger alone.
    #[test]
    fn a_private_repository_is_read_with_a_token_and_a_public_one_with_none() {
        let (w, _) = world(true);
        fetch_one(&w, false, SKILLS).unwrap();
        assert_eq!(w.sent_by(&FILES), 2, "the tag and the tarball");
        // A stranger is told the tag by git, and the site is asked for the
        // tarball at that commit.
        let (w, c) = world(false);
        let r = Swap {
            git: format!("{c}\trefs/tags/v1.0.0\n"),
            ..Swap::default()
        };
        let got = fetch_over(&r, &w, true, SKILLS).unwrap();
        assert_eq!(got[0].installed.commit, c);
        assert_eq!(w.sent_by(&FILES), 0);
        assert_eq!(r.told.get(), 1, "the tag");
        assert_eq!(w.sent_by(&Actor::Anonymous), 1, "the tarball");
        assert_eq!(w.sent(), 1);
    }
    #[test]
    fn a_repository_this_machine_cannot_read_names_it() {
        let (w, _) = world(true);
        // No token is held for it: the eye answers it shown to a stranger.
        let e = fetch_one(&w, true, SKILLS).unwrap_err();
        assert!(e.contains("skills acme/skills"), "{e}");
        assert!(e.contains("\"v1.0.0\""), "{e}");
    }
    #[test]
    fn a_path_with_no_skill_is_refused() {
        let (w, _) = world(true);
        // The repository's root holds skills/, not a skill.
        let e = fetch_one(&w, false, None).unwrap_err();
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
        let (dir, outside) = (scratch(), scratch());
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
    #[test]
    fn every_clash_is_named_and_none_wins() {
        let release = ["millwright"].map(String::from);
        let a = fetched("acme/skills", &["deploy", "millwright"]);
        let b = fetched("other/more", &["deploy", "tidy"]);
        assert_eq!(
            clashes(&release, &[a, b]).join("\n"),
            "skills acme/skills: skill millwright is one of the release's skills\n\
             skills other/more: skill deploy is a skill of acme/skills too"
        );
        assert!(clashes(&release, &[fetched("acme/skills", &["deploy"])]).is_empty());
    }
    #[test]
    fn the_steps_copy_each_skill_then_the_record() {
        let x = fetched("acme/skills", &["deploy"]);
        let y = fetched("other/more", &["tidy"]);
        let steps = install_steps(&[x, y], Path::new("/skills"), Path::new("/work/REPOS"));
        let got: Vec<String> = steps.iter().map(step_line).collect();
        assert_eq!(
            got,
            [
                "cp -a /work/acme/skills/deploy /skills/deploy",
                "cp -a /work/other/more/tidy /skills/tidy",
                "install -m 0644 /work/REPOS /skills/REPOS",
            ],
            "the copies each skill and then the record, and nothing else"
        );
        assert!(install_steps(&[], Path::new("/skills"), Path::new("/work/REPOS")).is_empty());
        // What the fetch itself asks is the directory and the unpack,
        // one repository at a time: no skill is copied and no record put
        // there. The copies above are the swap's, made of the fetched
        // list once every check has passed.
        let (w, _) = world(true);
        let s = site(&w);
        let mut eye = |_: &str| Ok((s.clone(), false));
        let work = scratch();
        let runner = Swap::default();
        fetch(&runner, &[acme(SKILLS)], &work, &mut |_| {}, &mut eye).unwrap();
        assert_eq!(
            runner.asked.borrow().clone(),
            [
                format!("install -d -m 0700 {}", work.join("0").display()),
                format!(
                    "tar -xzf {} -C {} --strip-components=1 --no-same-owner",
                    work.join("0.tar.gz").display(),
                    work.join("0").display()
                ),
            ]
        );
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
}
