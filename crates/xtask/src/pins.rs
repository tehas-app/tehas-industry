//! `cargo xtask pins`: whatever a release of industry pins holds the newest
//! published patch of the line before it (tehas-app/tehas-industry#3398).
//!
//! `v2.3.0-alpha.3` sorts above every 2.2 release and can still be older
//! than the newest 2.2 patch. A host that moves from that patch to it loses
//! what the patch mended, and no version number says so. So the history is
//! asked: the commit of the patch's tag is behind the pinned commit, or the
//! check fails. A squash or a cherry-pick of the patch does not count, since
//! nothing in the history then says that it is there.
//!
//! It runs before a tag is made (AGENTS.md, "Releasing industry") and once
//! more in the release's own checks. It is no step of `scripts/verify.sh`,
//! since it reads the pinned repositories' tags. A repository that cannot be
//! read is no pass: the check says that it did not find out, and fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use bounded::{Kill, Out, Ran};
use queue::milestone::{newest_final, release_tag};
use serde::Deserialize;
use xtask::{
    ADAPTER_PIN, AdapterPin, Commit, FRONT_PIN, MANIFEST, Manifest, Pin, VENDOR, VETTED_LIST,
    repo_url, tag_commit, with_scratch,
};

/// The pin of the component the factory's adapter host runs.
const COMPONENT_PIN: &str = "vendor/tehas/api/adapter/component.pin";

/// Every pin file under `vendor/`. [`held`] reads each of them; a file that
/// is not here fails the check. One that pins no release of ours would stand
/// here with the reason: there is none.
const PIN_FILES: [&str; 3] = [ADAPTER_PIN, FRONT_PIN, COMPONENT_PIN];

/// How long one git command may take. The largest history here is fetched in
/// seconds, and past this the answer is not found out.
const LIMIT: Duration = Duration::from_secs(120);

/// The most that is read of one answer of git's. The largest is the list of a
/// repository's tags, some 60 bytes for each: 21 KB for industry's 338 lines
/// in December 2026. Past this the answer is not found out.
const ANSWER_MAX: usize = 1 << 20;

/// One release this tree pins, and the files that pin it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    files: Vec<String>,
    /// What git fetches it from.
    repo: String,
    tag: String,
    /// The commit the pin names beside the tag, where it names one.
    commit: Option<Commit>,
}

/// The step, on the checkout at `root`: a line for each pin that holds, and
/// every pin that does not as the error.
pub fn run(root: &Path) -> Result<(), String> {
    let (good, bad) = all(&held(root)?);
    for line in good {
        println!("ok    {line}");
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(bad.join("\n"))
    }
}

/// What stands of every pin: the lines of those that hold, and of those that
/// do not. One that fails leaves none of the others unasked.
fn all(held: &[Held]) -> (Vec<String>, Vec<String>) {
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for pin in held {
        match with_scratch(|scratch| asked(pin, scratch, LIMIT)) {
            Ok(lines) => good.extend(lines),
            Err(e) => bad.push(format!("FAIL  {e}")),
        }
    }
    (good, bad)
}

/// Every release the tree at `root` pins: the factory's files, its adapter
/// host and its front, the plugins its list vets, the one whose component
/// industry ships, and the crates Cargo.lock takes from a repository. A pin
/// file it does not know is refused, never passed by.
fn held(root: &Path) -> Result<Vec<Held>, String> {
    let mut found = Vec::new();
    pin_files(&root.join("vendor"), &mut found)?;
    for path in found {
        let file = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
        if !PIN_FILES.contains(&&*file) {
            return Err(format!(
                "{file}: a pin file this check does not know, so what it pins was not asked: \
                 read it in crates/xtask/src/pins.rs, or name it there with the reason why it \
                 pins no release of ours"
            ));
        }
    }
    let read = |file: &str| {
        std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file} cannot be read: {e}"))
    };
    let factory = repo_url(settings::RELEASE_REPO_DEFAULT);
    let mut out = Vec::new();

    let file = format!("{VENDOR}/{MANIFEST}");
    let manifest = Manifest::parse(&read(&file)?)?;
    let Pin::Tag { tag, .. } = &manifest.pin else {
        return Err(format!(
            "{file} pins {}: a release pins a release tag",
            manifest.name()
        ));
    };
    add(&mut out, file, &factory, tag, Some(manifest.commit.clone()))?;

    let adapter = AdapterPin::parse(&read(ADAPTER_PIN)?)?;
    add(
        &mut out,
        ADAPTER_PIN.to_owned(),
        &factory,
        &adapter.tag,
        None,
    )?;

    let text = read(FRONT_PIN)?;
    let tag = text
        .lines()
        .find_map(|l| l.strip_prefix("tag "))
        .ok_or_else(|| format!("{FRONT_PIN} names no tag"))?;
    add(&mut out, FRONT_PIN.to_owned(), &factory, tag, None)?;

    let file = format!("{VENDOR}/{VETTED_LIST}");
    let vetted = vetted(&read(&file)?).map_err(|e| format!("{file}: {e}"))?;
    let component = read(COMPONENT_PIN)?;
    let of = |key: &str| {
        let mut lines = component.lines().filter_map(|l| l.split_once('='));
        lines
            .find_map(|(k, v)| (k == key).then_some(v))
            .ok_or_else(|| format!("{COMPONENT_PIN} names no {key}"))
    };
    let (tag, commit, sum) = (of("tag")?, of("commit")?, of("component-sha256")?);
    let shipped = vetted
        .iter()
        .find(|v| v.components.iter().any(|c| c == sum))
        .ok_or_else(|| format!("{COMPONENT_PIN}: no plugin of {file} has this component"))?;
    let commit = Commit::parse(commit).map_err(|e| format!("{COMPONENT_PIN}: {e}"))?;
    let repo = repo_url(&shipped.repo);
    add(&mut out, COMPONENT_PIN.to_owned(), &repo, tag, Some(commit))?;
    for v in vetted {
        let repo = repo_url(&v.repo);
        add(&mut out, file.clone(), &repo, &v.tag, Some(v.commit))?;
    }

    for (repo, tag, commit) in locked(&read("Cargo.lock")?)? {
        add(&mut out, "Cargo.lock".to_owned(), &repo, &tag, Some(commit))?;
    }
    Ok(out)
}

/// The pin files in `dir` and below, `*.pin`, links not followed.
fn pin_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{} cannot be read: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if entry.file_type().map_err(failed)?.is_dir() {
            pin_files(&entry.path(), out)?;
        } else if entry.path().extension().is_some_and(|e| e == "pin") {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// One pin more: a release that another file pins already is asked once.
fn add(
    out: &mut Vec<Held>,
    file: String,
    repo: &str,
    tag: &str,
    commit: Option<Commit>,
) -> Result<(), String> {
    release_tag(tag).ok_or_else(|| format!("{file}: {}", xtask::not_a_release_tag(tag)))?;
    let same = out.iter_mut().find(|h| {
        h.repo == repo
            && h.tag == tag
            && (h.commit.is_none() || commit.is_none() || h.commit == commit)
    });
    if let Some(same) = same {
        same.files.push(file);
        same.commit = same.commit.take().or(commit);
    } else {
        out.push(Held {
            files: vec![file],
            repo: repo.to_owned(),
            tag: tag.to_owned(),
            commit,
        });
    }
    Ok(())
}

/// A plugin of the factory's vetted list, with the sums of its components.
struct Vetted {
    repo: String,
    tag: String,
    commit: Commit,
    components: Vec<String>,
}

fn vetted(list: &str) -> Result<Vec<Vetted>, String> {
    #[derive(Deserialize)]
    struct List {
        entries: Vec<Listed>,
    }
    #[derive(Deserialize)]
    struct Listed {
        entry: Entry,
    }
    #[derive(Deserialize)]
    struct Entry {
        repo: String,
        commit: String,
        version: String,
        wasm: BTreeMap<String, Component>,
    }
    #[derive(Deserialize)]
    struct Component {
        sha256: String,
    }
    let list: List = serde_json::from_str(list).map_err(|e| e.to_string())?;
    list.entries
        .into_iter()
        .map(|Listed { entry }| {
            Ok(Vetted {
                commit: Commit::parse(&entry.commit)?,
                tag: format!("v{}", entry.version),
                repo: entry.repo,
                components: entry.wasm.into_values().map(|c| c.sha256).collect(),
            })
        })
        .collect()
}

/// The repositories Cargo.lock takes crates from: address, tag and commit,
/// each once.
fn locked(lock: &str) -> Result<Vec<(String, String, Commit)>, String> {
    let sources: BTreeSet<&str> = lock
        .lines()
        .filter_map(|l| l.strip_prefix("source = \"git+")?.strip_suffix('"'))
        .collect();
    sources
        .into_iter()
        .map(|source| {
            let parts = source.split_once("?tag=").and_then(|(repo, rest)| {
                let (tag, commit) = rest.split_once('#')?;
                Some((repo, tag, commit))
            });
            let (repo, tag, commit) =
                parts.ok_or_else(|| format!("Cargo.lock: {source} is not taken by a tag"))?;
            Ok((repo.to_owned(), tag.to_owned(), Commit::parse(commit)?))
        })
        .collect()
}

/// What stands of one pin, a line for each patch asked about; or why it does
/// not hold. `scratch` is an empty folder, and each git command has `limit`.
///
/// Two patches can be asked about. One is the newest of the nearest older
/// line that has a published one: a line of prereleases alone in between
/// brings none, and hides none. The other is the newest of the pin's own
/// line, where the repository has a newer line: a pin that stayed on an older
/// line has to hold that line's patches too.
fn asked(pin: &Held, scratch: &Path, limit: Duration) -> Result<Vec<String>, String> {
    let Held { repo, tag, .. } = pin;
    let files = pin.files.join(", ");
    let unknown = |why: String| {
        format!(
            "{files}: {repo} {tag}: NOT FOUND OUT whether it holds the newest patch of the \
             line before it, so this is no pass: {why}"
        )
    };
    let listed = git(&["ls-remote", "--tags", repo], limit).map_err(unknown)?;
    let tags: Vec<&str> = listed
        .lines()
        .filter_map(|l| l.split_once("\trefs/tags/"))
        .map(|(_, name)| name)
        .filter(|name| release_tag(name).is_some())
        .collect();
    let commit_of = |tag: &str| {
        tag_commit(&listed, tag).map_err(|_| unknown(format!("the repository has no tag {tag}")))
    };
    let pinned = commit_of(tag)?;
    if let Some(named) = pin.commit.as_ref().filter(|c| **c != pinned) {
        return Err(format!(
            "{files}: the pin names commit {named}, and {repo} has {tag} at {pinned}: take the \
             release in again"
        ));
    }

    let line = |tag: &str| release_tag(tag).map(|t| (t.version.major, t.version.minor));
    let own = line(tag);
    let newest = |of: &dyn Fn(&str) -> bool| newest_final(tags.iter().copied().filter(|t| of(t)));
    let before = newest(&|t| line(t) < own);
    let newer = tags.iter().any(|t| line(t) > own);
    let stayed = newest(&|t| newer && line(t) == own);
    if before.is_none() && stayed.is_none() {
        return Ok(vec![format!(
            "{files}: {repo} {tag}: no older line has a published patch"
        )]);
    }

    let mut said = Vec::new();
    for patch in before.into_iter().chain(stayed) {
        let at = commit_of(patch)?;
        if holds(repo, (tag, &pinned), (patch, &at), scratch, limit).map_err(unknown)? {
            said.push(format!("{files}: {repo} {tag} holds {patch}"));
        } else {
            return Err(format!(
                "{files}: {repo} {tag} does not hold {patch}, the newest published patch of an \
                 older line: a host that moves from {patch} to it loses that patch. What to do: \
                 merge {patch} into the line of {tag} with a merge commit that keeps both \
                 parents, release that line again and pin the new tag. A squash or a cherry-pick \
                 is not enough: the history then does not say that the patch is there."
            ));
        }
    }
    Ok(said)
}

/// Whether the commit of the tag `patch` is behind that of the tag `pinned`,
/// or is it. Git fetches the two tags' commits, with no trees or files.
fn holds(
    repo: &str,
    pinned: (&str, &Commit),
    patch: (&str, &Commit),
    scratch: &Path,
    limit: Duration,
) -> Result<bool, String> {
    let dir = scratch.to_string_lossy();
    git(&["init", "-q", "--bare", &dir], limit)?;
    let refs = [pinned.0, patch.0].map(|tag| format!("+refs/tags/{tag}:refs/tags/{tag}"));
    let words = ["-C", &dir, "fetch", "-q", "--filter=tree:0", "--no-tags"];
    git(&[&words[..], &[repo, &refs[0], &refs[1]]].concat(), limit)?;
    let (patch, pinned) = (patch.1.as_str(), pinned.1.as_str());
    let asked = ["-C", &dir, "merge-base", "--is-ancestor", patch, pinned];
    let out = run_git(&asked, limit)?;
    // Git answers 0 for yes and 1 for no; anything else is no answer.
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failed(&asked, &out)),
    }
}

/// What git prints for `args`, or what it said when it failed.
fn git(args: &[&str], limit: Duration) -> Result<String, String> {
    let out = run_git(args, limit)?;
    if !out.status.success() {
        return Err(failed(args, &out));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn failed(args: &[&str], out: &Ran) -> String {
    let said = String::from_utf8_lossy(&out.stderr);
    format!("git {}: {}", args.join(" "), said.trim())
}

/// Git run on `args`, ended at `limit`. It asks nobody for a password: a
/// repository that wants one cannot be read. None of git's own variables
/// reaches it, since a caller's `GIT_DIR` would have it fetch into that
/// repository and not into the scratch folder.
fn run_git(args: &[&str], limit: Duration) -> Result<Ran, String> {
    let words = argv_owners::git_argv(args);
    let mut command = Command::new(words[0]);
    command.args(&words[1..]);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
    let name = format!("git {}", args.join(" "));
    let out = Out::Capture(ANSWER_MAX);
    bounded::run(&name, &mut command, None, limit, Kill::Group, out).map_err(|f| f.why)
}

#[cfg(test)]
mod tests;
