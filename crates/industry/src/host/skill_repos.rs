//! Skills from other repositories (spec `2026-11-05-skills-repos.md`). Each
//! `[[skills]]` repository is fetched at its pinned ref on the machine that
//! runs the install, with that machine's own GitHub access, and checked there
//! against the release's skills and the other repositories'. Only then are
//! the steps built that copy them in, beside the release's skills and in the
//! same list, so a clash or a repository that cannot be read stops the
//! install before anything on the host changes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use settings::{InstalledSkillRepo, SKILL_REPOS_FILE, SkillRepo};

use crate::create::{Runner, Step, run_steps};

/// How long one repository's tarball may take to come.
const FETCH_BOUND: Duration = Duration::from_secs(300);
/// How many annotated tags deep a tag may point before its commit.
const TAG_DEPTH: usize = 4;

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

/// What the install says when GitHub does not give a repository: the
/// repository and its ref, never a token or what `gh` printed.
fn unreadable(repo: &SkillRepo) -> String {
    format!(
        "skills {}: GitHub does not let this machine read it at {:?}; a closed repository \
         needs a GitHub sign-in on this machine that can read it, and a ref that is not \
         a full commit must be one of its tags",
        repo.repo, repo.git_ref
    )
}

fn api(path: String) -> Vec<String> {
    vec!["api".to_owned(), path]
}

/// The object a ref or tag object of GitHub's git API points at.
fn object(json: &[u8]) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let o = v.get("object")?;
    Some((
        o.get("type")?.as_str()?.to_owned(),
        o.get("sha")?.as_str()?.to_owned(),
    ))
}

/// The commit `repo`'s ref names. A full commit is itself; any other ref
/// must be a tag of the repository, so a branch never installs.
pub fn resolve<R: Runner>(
    r: &R,
    repo: &SkillRepo,
    env: &[(String, String)],
) -> Result<String, String> {
    if repo.pinned_by_commit() {
        return Ok(repo.git_ref.clone());
    }
    let ask = |path: String| -> Result<Vec<u8>, String> {
        let out = r
            .ask_env("gh", &api(path), env)
            .map_err(|e| format!("skills {}: gh: {e}", repo.repo))?;
        if out.ok() {
            Ok(out.stdout)
        } else {
            Err(unreadable(repo))
        }
    };
    let mut found = ask(format!("repos/{}/git/ref/tags/{}", repo.repo, repo.git_ref))?;
    for _ in 0..TAG_DEPTH {
        let Some((kind, sha)) = object(&found) else {
            break;
        };
        match kind.as_str() {
            "commit" if settings::is_commit(&sha) => return Ok(sha),
            "tag" if settings::is_commit(&sha) => {
                found = ask(format!("repos/{}/git/tags/{sha}", repo.repo))?;
            }
            _ => break,
        }
    }
    Err(format!(
        "skills {}: tag {:?} does not name a commit",
        repo.repo, repo.git_ref
    ))
}

/// Each repository fetched into a directory of its own under `work`, at the
/// commit its ref names, and its skills listed. `token_for` gives the token
/// to read a repository (`owner/name`) with, which goes in `gh`'s environment,
/// never an argument.
pub fn fetch<R: Runner>(
    r: &R,
    repos: &[SkillRepo],
    work: &Path,
    token_for: &dyn Fn(&str) -> Result<String, String>,
    say: &mut impl FnMut(&str),
) -> Result<Vec<Fetched>, String> {
    let mut out = Vec::new();
    for (i, repo) in repos.iter().enumerate() {
        let env = [("GH_TOKEN".to_owned(), token_for(&repo.repo)?)];
        let env = env.as_slice();
        let commit = resolve(r, repo, env)?;
        say(&format!("fetch the skills of {} at {commit}", repo.repo));
        let got = r
            .ask_env_within(
                "gh",
                &api(format!("repos/{}/tarball/{commit}", repo.repo)),
                env,
                FETCH_BOUND,
            )
            .map_err(|e| format!("skills {}: gh: {e}", repo.repo))?;
        if !got.ok() {
            return Err(unreadable(repo));
        }
        let tarball = work.join(format!("{i}.tar.gz"));
        let unpacked = work.join(i.to_string());
        std::fs::create_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
        std::fs::write(&tarball, &got.stdout).map_err(|e| format!("{}: {e}", tarball.display()))?;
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
