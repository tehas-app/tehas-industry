//! The adapter host program of the bench: the one the release named by
//! `vendor/tehas-adapter.pin` carries, the same a host runs, or another
//! build the caller names. The pin's hashes were written after the
//! release's signature was checked, so bytes that hold them are the signed
//! ones: the archive is weighed against the pin's release line and each
//! member against its file line, at every run. What passes is kept in
//! `~/.cache/tehas-industry-adapter/<tag>`, as the gate keeps the release
//! of `cargo xtask hop`; what does not is downloaded again. Without the
//! network and with nothing kept the bench fails and says why: no line of
//! it ever passes unrun.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Names another build of the program to judge, by its path. Its component
/// and its tables stand beside it, as a release lays them out. Unset, the
/// pinned program is used.
const GIVEN: &str = "BENCH_TEHAS_ADAPTER";

const PIN: &str = include_str!("../../../../../../vendor/tehas-adapter.pin");
/// The release run's own fetch: the one place that writes where the
/// factory's releases are.
const FETCH: &str = include_str!("../../../../../../scripts/fetch-factory-tarball.sh");

/// The pin's lines, as far as the bench reads them.
struct Pin {
    tag: &'static str,
    /// The archive's hash and its name.
    release: (&'static str, &'static str),
    /// Each member's hash, and its path below the archive's top folder.
    files: Vec<(&'static str, &'static str)>,
}

fn pin() -> Pin {
    let lines = |word: &'static str| {
        PIN.lines()
            .filter_map(move |l| l.strip_prefix(word)?.strip_prefix(' '))
    };
    let pair = |l: &'static str| l.split_once(' ').expect("a hash and a name");
    Pin {
        tag: lines("tag").next().expect("the pin names a tag"),
        release: pair(lines("release").next().expect("the pin names a release")),
        files: lines("file").map(pair).collect(),
    }
}

/// The program's path: the one given from outside, or the pinned one.
pub(super) fn program() -> PathBuf {
    if let Some(given) = std::env::var_os(GIVEN) {
        let given = PathBuf::from(given);
        assert!(given.is_file(), "{GIVEN}: {} is no file", given.display());
        eprintln!("{GIVEN}: not the pinned program, {}", given.display());
        return given;
    }
    let pin = pin();
    let home = std::env::var_os("HOME").expect("HOME is set: the program is kept under it");
    let cache = PathBuf::from(home).join(".cache/tehas-industry-adapter");
    std::fs::create_dir_all(&cache).expect("the folder of the kept program");
    // The lines of the bench run at once, each in a process of its own: one
    // of them downloads and the others wait for it.
    let lock = std::fs::File::create(cache.join(".lock")).expect("the lock's file");
    lock.lock().expect("the lock");
    let kept = cache.join(pin.tag);
    if let Err(why) = holds(&kept, &pin) {
        eprintln!("{}: {why}; downloading", pin.tag);
        download(&cache, &kept, &pin);
        holds(&kept, &pin).expect("the downloaded program is the pinned one");
    }
    let (_, program) = pin
        .files
        .iter()
        .find(|(_, path)| path.ends_with("/tehas-adapter"))
        .expect("the pin names the program");
    kept.join(program)
}

/// Whether `dir` holds each pinned member, and nothing but its bytes.
fn holds(dir: &Path, pin: &Pin) -> Result<(), String> {
    pin.files.iter().try_for_each(|(want, path)| {
        let at = dir.join(path);
        let data = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        match sha256(&data) == *want {
            true => Ok(()),
            false => Err(format!("{}: not the pinned bytes", at.display())),
        }
    })
}

fn sha256(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The pinned archive downloaded, weighed, its pinned members unpacked from
/// below its one top folder, and the whole put at `kept` by one rename. The
/// caller holds the lock, so what a run that ended early left is nobody's.
fn download(cache: &Path, kept: &Path, pin: &Pin) {
    let base = FETCH
        .lines()
        .find_map(|l| l.strip_prefix("base=${5:-")?.strip_suffix('}'))
        .expect("the fetch names the factory's releases");
    let (want, name) = pin.release;
    let into = cache.join(".download");
    let _ = std::fs::remove_dir_all(&into);
    std::fs::create_dir(&into).expect("the folder of the download");
    let archive = into.join(name);
    run(Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--tlsv1.2"])
        .args(["--retry", "3", "--retry-all-errors", "-o"])
        .arg(&archive)
        .arg(format!("{base}/{}/{name}", pin.tag)));
    let data = std::fs::read(&archive).expect("the archive reads");
    assert_eq!(sha256(&data), want, "{name} is not the pinned release");
    let out = into.join("out");
    std::fs::create_dir(&out).expect("the folder of the members");
    run(Command::new("tar")
        .args(["--strip-components=1", "--no-same-owner", "--wildcards"])
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&out)
        .args(pin.files.iter().map(|(_, path)| format!("*/{path}"))));
    let _ = std::fs::remove_dir_all(kept);
    std::fs::rename(&out, kept).expect("the program is put in its place");
    let _ = std::fs::remove_dir_all(&into);
}

/// Runs `command` to its end; a refusal of it is the bench's.
fn run(command: &mut Command) {
    let out = command
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", command.get_program().display()));
    assert!(
        out.status.success(),
        "{}: {}",
        command.get_program().display(),
        String::from_utf8_lossy(&out.stderr)
    );
}
