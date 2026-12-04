//! `cargo xtask hop`: the released 2.0 program reads the settings of each
//! state of deploy/README.md, "Obeya from 2.0" (#2335), as the guide says
//! it does. The settings tests hold 2.1 to the same trees; this holds the
//! program a host on 2.0 runs, so the guide's order is a checked fact,
//! not a reading of 2.0's code.
//!
//! The program is industry's signed v2.0.0 release for this machine, from
//! the object storage hosts download it from, with the upgrade's own
//! download: its `.sha256` and its signature checked against
//! deploy/minisign.pub, the trusted comment naming that file of that tag.
//! The three files are kept in `~/.cache/tehas-industry-hop/<tag>`, as the
//! gate keeps its node, and checked again on every run; only files that
//! do not pass are downloaded again. Each run downloads and unpacks into
//! directories of its own beside them, made new, never into a shared name.
//! Without the network and with nothing kept, it fails and says why: the
//! step never passes unrun.

use std::path::{Path, PathBuf};
use std::process::Command;

use provision::create::System;
use provision::layout::{arch, download, files, sum_matches, verify_industry};

/// The release a host runs the guide's first steps with: v2.0.0, signed,
/// not a later 2.0.x.
const TAG: &str = "v2.0.0";

/// The guide's states, as settings repositories.
const FIXTURES: &str = "crates/settings/tests/fixtures/obeya-from-2.0";

/// Each state, the exit 2.0's `settings check` gives it, and words its
/// answer holds: 2.0 reads every state up to the upgrade, and refuses the
/// one written in 2.1's names, for the list it does not know.
const STATES: [(&str, i32, &str); 4] = [
    ("on-2.0", 0, "the settings are good"),
    ("off", 0, "the settings are good"),
    ("out", 0, "the settings are good"),
    ("on-2.1", 78, "unknown field `annexes`"),
];

/// The step: one line for the release and one for each state, then Err
/// naming each state whose answer was not the guide's.
pub fn run() -> Result<(), String> {
    let root = xtask::root();
    // The file whole, as the upgrade gives it (industry_host::release).
    let key = read(&root.join("deploy/minisign.pub"))?;
    let arch = arch(std::env::consts::ARCH)?;
    let cache = cache()?.join(TAG);
    let names = files(TAG, arch);
    let tarball = match checked(&cache, &names, &key) {
        Ok(t) => {
            println!("{TAG}: kept in {}, checked", cache.display());
            t
        }
        Err(why) => {
            println!("{TAG}: {why}; downloading");
            fetch(&cache, &names)?;
            let t = checked(&cache, &names, &key)?;
            println!("{TAG}: downloaded into {}, checked", cache.display());
            t
        }
    };
    let scratch = fresh(cache.parent().unwrap_or(&cache), "run")?;
    let done = states(&root, &tarball, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    done
}

/// The release's files into `kept`, each whole or not at all: the
/// upgrade's download writes them into a directory of this run's own,
/// each as a `.part` renamed once whole, and each is then renamed into
/// `kept`. Two runs downloading at once each rename whole files, so
/// neither reads the other's part.
fn fetch(kept: &Path, names: &[String; 3]) -> Result<(), String> {
    std::fs::create_dir_all(kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    let into = fresh(kept.parent().unwrap_or(kept), "download")?;
    let done = download(&System, TAG, names, &into)
        .map_err(|e| format!("{TAG}: cannot download it: {e}"))
        .and_then(|()| {
            names.iter().try_for_each(|n| {
                std::fs::rename(into.join(n), kept.join(n))
                    .map_err(|e| format!("{}: {e}", kept.join(n).display()))
            })
        });
    let _ = std::fs::remove_dir_all(&into);
    done
}

/// A directory of this run's own in `parent`, named for `what`, this
/// process, the time and a count, and made with mode 700 by a call that
/// fails when anything is there already: a directory, a file or a symlink
/// someone else put at the name is refused, never used.
fn fresh(parent: &Path, what: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = parent.join(format!(".{what}-{}-{nanos}-{nth}", std::process::id()));
    make(&dir)?;
    Ok(dir)
}

/// `dir` made new, mode 700, or Err when anything is at that name.
fn make(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))
}

fn states(root: &Path, tarball: &[u8], scratch: &Path) -> Result<(), String> {
    let program = scratch.join("industry");
    unpack(tarball, "industry", &program)?;
    let mut wrong = Vec::new();
    for (state, want, says) in STATES {
        let repo = scratch.join(state);
        copy(&root.join(FIXTURES).join(state), &repo)?;
        let out = Command::new(&program)
            .args(["settings", "check", "--repo"])
            .arg(&repo)
            .output()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let code = out.status.code().unwrap_or(-1);
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let good = code == want && said.contains(says);
        println!(
            "{} {state}: {TAG} exits {code}, the guide wants {want} saying {says:?}",
            if good { "ok  " } else { "FAIL" }
        );
        if !good {
            for line in said.lines() {
                println!("      {line}");
            }
            wrong.push(state);
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{TAG} does not read the guide's settings as it says: {}",
            wrong.join(", ")
        ))
    }
}

/// Where the release is kept between runs, by tag.
fn cache() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set: nowhere to keep the release")?;
    Ok(PathBuf::from(home).join(".cache/tehas-industry-hop"))
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The kept tarball, when it and its two files are there and it passes
/// both checks; else why not.
fn checked(dir: &Path, [tarball, sha, sig]: &[String; 3], key: &str) -> Result<Vec<u8>, String> {
    let data = std::fs::read(dir.join(tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(sha)).map_err(|e| format!("{sha}: {e}"))?;
    sum_matches(&line, tarball, &data)?;
    let signature = read(&dir.join(sig))?;
    verify_industry(key, &data, &signature, TAG, tarball)?;
    Ok(data)
}

/// The regular file `name` at the top of the gzipped tarball, written to
/// `to` with mode 755.
fn unpack(gz: &[u8], name: &str, to: &Path) -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz));
    for entry in archive.entries().map_err(|e| format!("the tarball: {e}"))? {
        let mut entry = entry.map_err(|e| format!("the tarball: {e}"))?;
        let path = entry.path().map_err(|e| format!("the tarball: {e}"))?;
        if path.as_os_str() != name || !entry.header().entry_type().is_file() {
            continue;
        }
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .map_err(|e| format!("{name}: {e}"))?;
        std::fs::write(to, data).map_err(|e| format!("{}: {e}", to.display()))?;
        return std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", to.display()));
    }
    Err(format!("the tarball holds no {name}"))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", from.display()))?;
        let at = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &at)?;
        } else {
            std::fs::copy(e.path(), &at).map_err(|err| format!("{}: {err}", at.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{fresh, make};
    use std::path::PathBuf;

    /// A parent of the test's own, made new by the code under test.
    fn parent(name: &str) -> PathBuf {
        fresh(&std::env::temp_dir(), &format!("hop-test-{name}")).unwrap()
    }

    #[test]
    fn a_scratch_directory_someone_made_first_is_refused_not_used() {
        let p = parent("made-first");
        let dir = p.join(".run");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("industry"), "planted").unwrap();
        assert!(make(&dir).is_err(), "an existing directory was taken");
        assert_eq!(
            std::fs::read_to_string(dir.join("industry")).unwrap(),
            "planted"
        );

        let link = p.join(".link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(make(&link).is_err(), "a symlink was followed");

        let file = p.join(".file");
        std::fs::write(&file, "").unwrap();
        assert!(make(&file).is_err(), "a file was taken");
        std::fs::remove_dir_all(&p).unwrap();
    }

    #[test]
    fn each_scratch_directory_is_new_and_the_runs_own() {
        use std::os::unix::fs::PermissionsExt;
        let p = parent("new");
        let a = fresh(&p, "run").unwrap();
        let b = fresh(&p, "run").unwrap();
        assert_ne!(a, b);
        assert_eq!(a.parent(), Some(p.as_path()));
        let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        std::fs::remove_dir_all(&p).unwrap();
    }
}
