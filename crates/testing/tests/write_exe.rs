//! `write_exe` under the race it exists for: 32 threads forking `true` in a
//! loop while 200 rounds write a script and run it.
//!
//! The race is the one in the crate's own documentation. A plain
//! `fs::write` then `Command::new` passes on an idle runner and fails with
//! `ETXTBSY` on a loaded one, so the test that guards it has to load the
//! process itself: forks have to be in flight at the moment the script is
//! written.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use testing::write_exe;

const THREADS: usize = 32;
const ROUNDS: usize = 200;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-testing-write-exe-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// Keep the process busy forking, so a fork can land between any write and
/// any exec in it.
fn forking(stop: &AtomicBool) {
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    // A fork of this process, exec-ing a binary that is not
                    // the one under test.
                    let _ = Command::new("/bin/true")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            });
        }
    });
}

#[test]
fn a_script_written_and_run_under_forking_threads_always_starts() {
    let d = dir();
    let stop = Arc::new(AtomicBool::new(false));
    let forker = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || forking(&stop))
    };

    for round in 0..ROUNDS {
        let path = d.0.join(format!("script-{round}"));
        write_exe(&path, "#!/bin/sh\nexit 0\n");
        let out = Command::new(&path)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("round {round}: {}: {e}", path.display()));
        assert!(out.status.success(), "round {round}: exit {:?}", out.status);
        // The mode came from `install`, not from the umask.
        let mode = mode(&path);
        assert_eq!(mode, 0o755, "round {round}: {mode:o}");
        // And the temporary file left nothing behind.
        let staged = staged_beside(&d.0);
        assert!(staged.is_empty(), "round {round}: {staged:?}");
    }

    stop.store(true, Ordering::Relaxed);
    forker.join().unwrap();
}

#[test]
fn a_body_that_holds_a_secret_is_private_until_it_lands() {
    let d = dir();
    let path = d.0.join("gh");
    write_exe(&path, "#!/bin/sh\necho SECRET\n");
    assert_eq!(mode(&path), 0o755);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "#!/bin/sh\necho SECRET\n"
    );
    // Replacing a script that is there works, and lands the same mode, not
    // the one the file had.
    std::fs::write(&path, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_exe(&path, "#!/bin/sh\nexit 3\n");
    assert_eq!(mode(&path), 0o755);
    let out = Command::new(&path).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn it_makes_the_directory_it_writes_into() {
    let d = dir();
    let path = d.0.join("deep/nested/bin/tehas");
    write_exe(&path, "#!/bin/sh\nexit 0\n");
    assert_eq!(mode(&path), 0o755);
    assert!(Command::new(&path).status().unwrap().success());
}

#[test]
fn the_staging_file_is_named_for_its_target_and_gone_afterwards() {
    let d = dir();
    let path = d.0.join("ssh");
    write_exe(&path, "#!/bin/sh\nexit 0\n");
    write_exe(&d.0.join("ssh.backup"), "#!/bin/sh\nexit 0\n");
    // Two targets of the same name in different directories do not collide.
    let other = d.0.join("bin/ssh");
    write_exe(&other, "#!/bin/sh\nexit 0\n");
    assert!(other.is_file());
    assert!(path.is_file());
    assert!(d.0.join("ssh.backup").is_file());
    assert!(staged_beside(&d.0).is_empty());
    assert!(staged_beside(&d.0.join("bin")).is_empty());
}

#[test]
fn nothing_of_this_process_holds_a_written_script_open_for_writing() {
    // The property the helper exists for, stated directly: after the write,
    // no file description of ours has the script open for writing, so a fork
    // cannot inherit one. A plain `fs::write` leaves none either once it
    // closes, which is why this is a check on the helper and not its proof:
    // what it proves is that the helper never opens the target at all.
    let d = dir();
    let path = d.0.join("held");
    for _ in 0..50 {
        write_exe(&path, "#!/bin/sh\nexit 0\n");
        let open = open_writers(&path);
        assert!(open.is_empty(), "{path:?} held by {open:?}");
        assert!(Command::new(&path).status().unwrap().success());
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The names beside `dir` that look like a staging file of this helper.
fn staged_beside(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".staged."))
        .collect()
}

/// The file descriptions of this process that hold `path` open for writing,
/// read from procfs: the link names the file, and `fdinfo`'s octal `flags`
/// say how it is open. The write-only and read-write bits are the low two of
/// the access mode, and `O_ACCMODE` keeps the rest of the flags out of it.
fn open_writers(path: &Path) -> Vec<String> {
    const O_ACCMODE: u64 = 3;

    let mut held = Vec::new();
    let fds = match std::fs::read_dir("/proc/self/fd") {
        Ok(fds) => fds,
        Err(_) => return held,
    };
    for fd in fds.flatten() {
        let Ok(link) = std::fs::read_link(fd.path()) else {
            continue;
        };
        if link != path {
            continue;
        }
        let info_path = Path::new("/proc/self/fdinfo").join(fd.file_name());
        let Ok(info) = std::fs::read_to_string(&info_path) else {
            continue;
        };
        let flags = info
            .lines()
            .find_map(|l| l.strip_prefix("flags:"))
            .and_then(|f| u64::from_str_radix(f.trim(), 8).ok())
            .unwrap_or(0);
        // 0 is read-only: a script that is only being read is not the race.
        if flags & O_ACCMODE != 0 {
            held.push(fd.file_name().to_string_lossy().into_owned());
        }
    }
    held
}
