//! `cargo xtask hop`: what a host's released program and this tree make of
//! the same settings and state, in four hops.
//!
//! From 2.0: the released 2.0 program reads the settings of each state of
//! deploy/README.md, "Obeya from 2.0" (#2335), as the guide says it does.
//! The settings tests hold 2.1 to the same trees; this holds the program a
//! host on 2.0 runs, so the guide's order is a checked fact, not a reading
//! of 2.0's code.
//!
//! From 2.1 ([`from_2_1`]): the released 2.1 programs write a host's state
//! on 2.1's settings, and this tree's programs go on from there.
//!
//! From 2.2 ([`from_2_2`]): the same with the released 2.2 programs and two
//! factories, with cuts on the way, and then back to 2.2 and forward again.
//!
//! From 2.3 ([`from_2_3`]): the same host with the released 2.3 programs, the
//! release's own Interface program among them, and back and forward again.
//!
//! In those three this tree's workshop has its sockets handed over and the
//! Interface's program answers people, as on a host ([`units`]). So has 2.3's. The
//! workshop of an older release answers people itself. That takes a sandbox of `bwrap`.
//! Where there is none, those three are not run: each says so in a line that begins with SKIPPED, and
//! that is no failure, unless `MW_REQUIRE_SANDBOX=1` makes it one.
//!
//! The hops run side by side, each in a folder of its own and on ports of its
//! own, and what one says is printed in one piece when it has ended. This
//! tree's programs are built once.
//!
//! The programs are industry's signed releases for this machine
//! ([`Release`]), from the object storage hosts download them from, with the
//! upgrade's own download: the tarball's `.sha256` and its signature checked
//! against deploy/minisign.pub, the trusted comment naming that file of that
//! tag, and its SHA-256 the one written here. The three files are kept in
//! `~/.cache/tehas-industry-hop/<tag>`, as the gate keeps its node, and
//! checked again on every run; when any check fails, all three are
//! downloaded again. Each run downloads and unpacks into directories of its
//! own beside them, made new, never into a shared name, and takes away first
//! what a run that was killed left there. Without the network
//! and with nothing kept, it fails and says why: the step never passes
//! unrun, and the no-network path has a test of its own.

// A person's browser at the made-up host of the hops from 2.1, 2.2 and 2.3.
mod browser;
// The made-up adapter host the workshops of those hops reach.
mod fake_adapter;
// The made-up GitHub the 2.1 programs of the hop from 2.1 talk to.
mod fake_github;
mod from_2_1;
mod from_2_2;
mod from_2_3;
// The made-up host of the hops from 2.1, 2.2 and 2.3, and the programs on it.
mod host;
// What stands round the workshop of this tree and of 2.3 there: its sockets and the Interface's program.
mod units;

use std::path::{Path, PathBuf};
use std::process::Command;

use host::{Said, Tree};
use provision::create::{Runner, System};
use provision::layout::{arch, download, files, sum_matches, verify_industry};

/// A signed release a hop starts from: its tag, and the SHA-256 of its
/// tarball for each architecture, so a release made again under the same
/// tag is not taken for it. The sums are written in the hex consts below;
/// they are held as strings so a test can stand a made release beside the
/// real ones.
struct Release {
    tag: &'static str,
    sums: [(&'static str, String); 2],
}

/// The release a host runs the guide's first steps with: v2.0.0, signed,
/// not a later 2.0.x.
const HEX_2_0: [(&str, &str); 2] = [
    (
        "x86_64",
        "a39dedc540fd9ce1a42997b578a836e22de16bd5e49cd2a83e899b973e8ebc1b",
    ),
    (
        "aarch64",
        "f7467bed2046e8c41064b4d844835ee8968fdd37eb1e5f571a90ea65ad618019",
    ),
];

/// The release whose settings and state stand for 2.1's: v2.1.0, signed.
/// Only its settings and state are claimed here. The two sums are the ones
/// its two `industry-v2.1.0-linux-<arch>.tar.gz.sha256` files hold, so a
/// release made again under the same tag is not taken for it. Nothing else
/// names the release; after changing them, run `cargo xtask hop 2.1`.
const HEX_2_1: [(&str, &str); 2] = [
    (
        "x86_64",
        "96275653f82e739acb5ddfa03fe14bdfa973d79553818f96ac54522d4b7e86b5",
    ),
    (
        "aarch64",
        "e0a92c7bc2ad5e995bc7b7934c1b662bbbd90978a3ff4d7cad95a2cacfb9e408",
    ),
];

/// The release a host on 2.2 runs: v2.2.3, signed, with the sums that its two
/// `tehas-industry-v2.2.3-linux-<arch>.tar.gz.sha256` files hold, as
/// [`HEX_2_1`] has them of v2.1.0. After changing them, run
/// `cargo xtask hop 2.2`.
const HEX_2_2: [(&str, &str); 2] = [
    (
        "x86_64",
        "ce7a45a20717cbf06d09ca63f0276f2c060b374d77fdaab014f906c72aa90a34",
    ),
    (
        "aarch64",
        "df75d0d1f7409c13a6f3186540fdb5ebaf10c990ec51c0bdf9ebdef461ea3ba1",
    ),
];

/// The release a host on 2.3 runs: v2.3.6, signed, with the sums that its two
/// `tehas-industry-v2.3.6-linux-<arch>.tar.gz.sha256` files hold, as
/// [`HEX_2_1`] has them of v2.1.0. The Interface's program is in the same tarball.
/// After changing them, run `cargo xtask hop 2.3`.
const HEX_2_3: [(&str, &str); 2] = [
    (
        "x86_64",
        "84386f6b4bd35d6d9d9bd07631effc348067982b0f8c1e07bf045f5a90015a82",
    ),
    (
        "aarch64",
        "24f7993a95bb594d1506bf628dc23f1efffcfacff7782f02fb5e7913dbd148dd",
    ),
];

fn release_2_0() -> Release {
    Release {
        tag: "v2.0.0",
        sums: HEX_2_0.map(|(a, s)| (a, s.to_owned())),
    }
}

fn release_2_1() -> Release {
    Release {
        tag: "v2.1.0",
        sums: HEX_2_1.map(|(a, s)| (a, s.to_owned())),
    }
}

fn release_2_2() -> Release {
    Release {
        tag: "v2.2.3",
        sums: HEX_2_2.map(|(a, s)| (a, s.to_owned())),
    }
}

fn release_2_3() -> Release {
    Release {
        tag: "v2.3.6",
        sums: HEX_2_3.map(|(a, s)| (a, s.to_owned())),
    }
}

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

/// The hops, by the names `which` takes.
pub const HOPS: [&str; 4] = ["2.0", "2.1", "2.2", "2.3"];

/// The hops that `which` names, or all of [`HOPS`]: one line for each release
/// and each thing checked, then Err naming what was not as it should be. A hop
/// that fails does not keep the others from running.
pub fn run(which: &[&str]) -> Result<(), String> {
    let root = xtask::root();
    clear_left(&cache()?)?;
    let tree = Tree::default();
    let asked: Vec<(&str, Release, Needs, Hop)> = [
        (HOPS[0], release_2_0(), nothing as Needs, states as Hop),
        (
            HOPS[1],
            release_2_1(),
            units::sandbox as Needs,
            from_2_1::run as Hop,
        ),
        (
            HOPS[2],
            release_2_2(),
            units::sandbox_and_address as Needs,
            from_2_2::run as Hop,
        ),
        (
            HOPS[3],
            release_2_3(),
            units::sandbox_and_address as Needs,
            from_2_3::run as Hop,
        ),
    ]
    .into_iter()
    .filter(|(name, ..)| which.is_empty() || which.contains(name))
    .collect();
    let mut wrong = Vec::new();
    std::thread::scope(|s| {
        let hops: Vec<_> = asked
            .iter()
            .map(|(name, release, needs, hop)| {
                let said = Said::default();
                let (to, root, tree) = (said.clone(), &root, &tree);
                (
                    *name,
                    said,
                    s.spawn(move || match lacks(*needs) {
                        Err(why) => Err(format!("FAIL the hop from {name}: {why}")),
                        Ok(None) => one(root, name, release, *hop, tree, &to),
                        Ok(Some(why)) => {
                            let must = std::env::var("MW_REQUIRE_SANDBOX");
                            skipped(name, &why, must.as_deref() == Ok("1"), &to)
                        }
                    }),
                )
            })
            .collect();
        for (name, said, hop) in hops {
            let done = hop
                .join()
                .unwrap_or_else(|_| Err(format!("the hop from {name} broke off")));
            print!("{}", said.all());
            wrong.extend(done.err());
        }
    });
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

/// What a hop needs and this machine lacks, if anything, tried in a new folder.
/// Err: it could not be tried, which is a failure and no lack.
type Needs = fn(&Path) -> Result<Option<String>, String>;

fn nothing(_: &Path) -> Result<Option<String>, String> {
    Ok(None)
}

/// What of `needs` this machine lacks.
fn lacks(needs: Needs) -> Result<Option<String>, String> {
    let tried = fresh(&cache()?, "run")?;
    let had = needs(&tried);
    let _ = std::fs::remove_dir_all(&tried);
    had
}

/// The end of the hop from `name` that is not run, since this machine lacks what
/// `why` says: one line, and a failure where the sandbox `must` be there.
fn skipped(name: &str, why: &str, must: bool, said: &Said) -> Result<(), String> {
    if must {
        return Err(format!(
            "FAIL the hop from {name} cannot run here, and MW_REQUIRE_SANDBOX=1: {why}"
        ));
    }
    said.line(&format!(
        "SKIPPED the hop from {name}, nothing of it was run: {why}"
    ));
    Ok(())
}

/// One hop with its release, from the download on, and how long it took.
fn one(
    root: &Path,
    name: &str,
    release: &Release,
    hop: Hop,
    tree: &Tree,
    said: &Said,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let done = kept(root, release, said).and_then(|tarball| {
        let scratch = fresh(&cache()?, "run")?;
        let done = hop(root, release.tag, &tarball, &scratch, tree, said);
        let _ = std::fs::remove_dir_all(&scratch);
        done
    });
    said.line(&format!("from {name}: {} s", started.elapsed().as_secs()));
    done
}

/// A hop: the repository, the release's tag, its tarball, a directory of this
/// run's own, this tree's programs, and where it says what it did.
type Hop = fn(&Path, &str, &[u8], &Path, &Tree, &Said) -> Result<(), String>;

/// The release's checked tarball for this machine, kept or downloaded.
fn kept(root: &Path, release: &Release, said: &Said) -> Result<Vec<u8>, String> {
    kept_at(root, release, &cache()?.join(release.tag), &System, said)
}

/// `kept`, with the keeping directory and the runner of the call: the
/// tests stand a no-network runner at a directory of their own, so the
/// claim "without the network and with nothing kept, it fails and says
/// why" is a checked fact and not a reading of the code.
fn kept_at(
    root: &Path,
    release: &Release,
    keep: &Path,
    runner: &dyn Runner,
    said: &Said,
) -> Result<Vec<u8>, String> {
    let tag = release.tag;
    // The file whole, as the upgrade gives it (industry_host::release).
    let key = read(&root.join("deploy/minisign.pub"))?;
    let arch = arch(std::env::consts::ARCH)?;
    let names = files(tag, arch);
    match checked(keep, &names, &key, release, arch) {
        Ok(t) => {
            said.line(&format!("{tag}: kept in {}, checked", keep.display()));
            Ok(t)
        }
        Err(why) => {
            said.line(&format!("{tag}: {why}; downloading"));
            fetch(runner, tag, keep, &names)?;
            let t = checked(keep, &names, &key, release, arch)?;
            said.line(&format!(
                "{tag}: downloaded into {}, checked",
                keep.display()
            ));
            Ok(t)
        }
    }
}

/// The release's files into `kept`, each whole or not at all: the
/// upgrade's download writes them into a directory of this run's own,
/// each as a `.part` renamed once whole, and each is then renamed into
/// `kept`. Two runs downloading at once each rename whole files, so
/// neither reads the other's part.
fn fetch(runner: &dyn Runner, tag: &str, kept: &Path, names: &[String; 3]) -> Result<(), String> {
    std::fs::create_dir_all(kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    let into = fresh(kept.parent().unwrap_or(kept), "download")?;
    let done = download(runner, tag, names, &into)
        .map_err(|e| format!("{tag}: cannot download it: {e}"))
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

/// Takes away what a run that was killed left in `parent`: each directory
/// named as [`fresh`] names one, whose process is not in `/proc`. Nothing else
/// there is touched. A run that shares this home but not its processes, as one
/// in a container of its own, is not seen there, so its directory can be taken
/// while it goes on.
fn clear_left(parent: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Ok(()); // Nothing was kept yet.
    };
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", parent.display()))?;
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(maker).filter(|_| is_dir) else {
            continue;
        };
        if Path::new("/proc").join(pid.to_string()).exists() {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => println!(
                "took away {}, of a run that is over",
                entry.path().display()
            ),
            // Another run took it away meanwhile.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", entry.path().display())),
        }
    }
    Ok(())
}

/// The process that made the directory `name`, when [`fresh`] named it.
fn maker(name: &str) -> Option<u32> {
    let rest = name
        .strip_prefix(".run-")
        .or_else(|| name.strip_prefix(".download-"))?;
    let mut parts = rest.split('-');
    let pid = parts.next()?.parse().ok()?;
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let named = parts.next().is_some_and(digits) && parts.next().is_some_and(digits);
    (named && parts.next().is_none()).then_some(pid)
}

/// `dir` made new, mode 700, or Err when anything is at that name.
fn make(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// The hop from 2.0: each state of the guide, read by the 2.0 program.
fn states(
    root: &Path,
    tag: &str,
    tarball: &[u8],
    scratch: &Path,
    _tree: &Tree,
    to: &Said,
) -> Result<(), String> {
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
        to.line(&format!(
            "{} {state}: {tag} exits {code}, the guide wants {want} saying {says:?}",
            if good { "ok  " } else { "FAIL" }
        ));
        if !good {
            for line in said.lines() {
                to.line(&format!("      {line}"));
            }
            wrong.push(state);
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{tag} does not read the guide's settings as it says: {}",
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
/// every check; else why not.
fn checked(
    dir: &Path,
    [tarball, sha, sig]: &[String; 3],
    key: &str,
    release: &Release,
    arch: &str,
) -> Result<Vec<u8>, String> {
    let data = std::fs::read(dir.join(tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(sha)).map_err(|e| format!("{sha}: {e}"))?;
    sum_matches(&line, tarball, &data)?;
    let signature = read(&dir.join(sig))?;
    verify_industry(key, &data, &signature, release.tag, tarball)?;
    let pinned = release.sums.iter().find(|(a, _)| *a == arch);
    let (_, sum) = pinned.ok_or_else(|| format!("no sum is written for {arch}"))?;
    sum_matches(format!("{sum}  {tarball}\n").as_bytes(), tarball, &data)
        .map_err(|_| format!("{tarball}: its SHA-256 is not the one hop.rs holds"))?;
    Ok(data)
}

/// The regular file at the path `name` in the gzipped tarball, written to `to`
/// with mode 755.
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
    use super::{
        Release, Said, System, checked, clear_left, files, fresh, kept_at, make, read, release_2_1,
        skipped,
    };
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

    /// A hop that is not run says so by its name and why, in one line and no `ok`,
    /// and fails where the sandbox must be there.
    #[test]
    fn a_hop_that_cannot_run_is_skipped_by_name_or_fails() {
        let said = Said::default();
        assert_eq!(skipped("2.1", "no bwrap", false, &said), Ok(()));
        let line = "SKIPPED the hop from 2.1, nothing of it was run: no bwrap\n";
        assert_eq!(said.all(), line);
        let why = skipped("2.1", "no bwrap", true, &said).unwrap_err();
        assert!(why.starts_with("FAIL the hop from 2.1") && why.contains("no bwrap"));
        assert_eq!(said.all(), line);
    }

    /// What a killed run left goes, and nothing else: not a run that goes on,
    /// not a kept release, not a name or a file that is no run's.
    #[test]
    fn only_what_a_run_that_is_over_left_is_taken_away() {
        let p = parent("left");
        clear_left(&p.join("not-there")).unwrap();
        let on = fresh(&p, "run").unwrap();
        // No process has this number: it is past the kernel's greatest.
        let gone = u32::MAX;
        let left = [format!(".run-{gone}-1-0"), format!(".download-{gone}-1-1")];
        let stay = [
            "v2.1.0".to_owned(),
            format!(".run-{gone}"),
            format!(".run-{gone}-1-0-x"),
            format!(".run-{gone}-1-x"),
            format!(".other-{gone}-1-0"),
        ];
        for d in left.iter().chain(&stay) {
            std::fs::create_dir(p.join(d)).unwrap();
            std::fs::write(p.join(d).join("a"), "a").unwrap();
        }
        let file = p.join(format!(".run-{gone}-2-0"));
        std::fs::write(&file, "").unwrap();
        clear_left(&p).unwrap();
        assert!(left.iter().all(|d| !p.join(d).exists()));
        assert!(stay.iter().all(|d| p.join(d).join("a").exists()));
        assert!(on.exists() && file.exists());
        std::fs::remove_dir_all(&p).unwrap();
    }

    /// Each check refuses by itself: no kept file, a `.sha256` of other
    /// bytes, a signature that is not the key's.
    #[test]
    fn a_kept_release_passes_every_check_or_is_refused() {
        let p = parent("checked");
        let key = read(&xtask::root().join("deploy/minisign.pub")).unwrap();
        let from = release_2_1();
        let names = files(from.tag, "x86_64");
        let refused = |release: &Release| {
            checked(&p, &names, &key, release, "x86_64").expect_err("taken unchecked")
        };
        assert!(refused(&from).starts_with(&names[0]));

        std::fs::write(p.join(&names[0]), "abc").unwrap();
        let line = |sum: &str| format!("{sum}  {}\n", names[0]);
        std::fs::write(p.join(&names[1]), line(&"0".repeat(64))).unwrap();
        assert!(refused(&from).contains("SHA-256"));

        // The SHA-256 of "abc", and a signature of nobody.
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        std::fs::write(p.join(&names[1]), line(abc)).unwrap();
        std::fs::write(p.join(&names[2]), "untrusted comment: x\n").unwrap();
        let why = refused(&Release {
            tag: from.tag,
            sums: [("x86_64", abc.to_owned()), ("aarch64", abc.to_owned())],
        });
        assert!(!why.contains("SHA-256"), "{why}");
        std::fs::remove_dir_all(&p).unwrap();
    }

    /// A runner with no network: asking runs nothing and fetching reaches
    /// nothing, as curl from a closed port does. The machine port stays
    /// the real one's: this runner is never asked to boot a machine.
    struct NoNet(System);

    impl provision::create::Runner for NoNet {
        fn ask(
            &self,
            program: &str,
            _args: &[String],
        ) -> Result<provision::Output, std::io::Error> {
            Err(std::io::Error::other(format!(
                "no network to run {program}"
            )))
        }

        fn run(
            &self,
            program: &str,
            _args: &[String],
        ) -> Result<provision::Output, std::io::Error> {
            self.ask(program, &[])
        }

        fn fetch(
            &self,
            url: &str,
            _limit: u64,
            _within: std::time::Duration,
        ) -> Result<Option<Vec<u8>>, String> {
            Err(format!("{url}: cannot reach it"))
        }

        fn machines(&self) -> impl provision::Machines + '_
        where
            Self: Sized,
        {
            self.0.machines()
        }

        fn machine_host(&self) -> impl provision::MachineHost + '_
        where
            Self: Sized,
        {
            self.0.machine_host()
        }
    }

    /// The no-network path of the download is a tested one: with nothing
    /// kept and a runner that reaches nothing, the kept call fails and
    /// says why, and keeps nothing. "The step never passes unrun" is a
    /// checked fact, not a reading of the code.
    #[test]
    fn without_the_network_and_nothing_kept_it_fails_and_says_why() {
        let p = parent("no-network");
        let from = release_2_1();
        let keep = p.join(from.tag);
        let why = kept_at(
            &xtask::root(),
            &from,
            &keep,
            &NoNet(System),
            &Said::default(),
        )
        .expect_err("a hop with no network and nothing kept was taken");
        assert!(why.contains("cannot download it"), "{why}");
        assert!(why.contains("cannot reach it"), "{why}");
        // The attempt kept nothing: the keeping directory is empty and
        // the download's own directory is gone from beside it.
        assert_eq!(std::fs::read_dir(&keep).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&p).unwrap().count(), 1);
        std::fs::remove_dir_all(&p).unwrap();
    }

    /// The pinned sum refuses by itself: bytes that the `.sha256` names
    /// and a fixture key signs as this tag's release are still refused
    /// when their SHA-256 is not the one written in hop.rs. The branch
    /// once stood only on its pass path.
    #[test]
    fn a_signed_release_under_another_sum_is_refused_as_the_pinned_one() {
        use sha2::{Digest, Sha256};
        let p = parent("pinned");
        let from = release_2_1();
        let names = files(from.tag, "x86_64");
        let (made, key) = provision::layout::signed_tehas_release_under_comment(
            &format!("industry {} {}", from.tag, names[0]),
            from.tag,
            &[("industry", b"a made tarball of its own")],
        );
        let data = made[0].1.clone();
        std::fs::write(p.join(&names[0]), &data).unwrap();
        let hex: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        std::fs::write(p.join(&names[1]), format!("{hex}  {}\n", names[0])).unwrap();
        std::fs::write(p.join(&names[2]), &made[2].1).unwrap();

        // The very bytes under the sum written here pass every check.
        let held = Release {
            tag: from.tag,
            sums: [("x86_64", hex.clone()), ("aarch64", hex.clone())],
        };
        assert_eq!(checked(&p, &names, &key, &held, "x86_64").unwrap(), data);

        // The same bytes under another sum are refused as the pinned
        // one's mismatch, not the `.sha256`'s or the signature's.
        let other = "0".repeat(64);
        let wrong = Release {
            tag: from.tag,
            sums: [("x86_64", other.clone()), ("aarch64", other.clone())],
        };
        let why = checked(&p, &names, &key, &wrong, "x86_64")
            .expect_err("a sum not written here was taken");
        assert!(
            why.contains("its SHA-256 is not the one hop.rs holds"),
            "{why}"
        );
        std::fs::remove_dir_all(&p).unwrap();
    }
}
