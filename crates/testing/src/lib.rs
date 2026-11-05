//! What the crates' tests share. So far: the one helper that writes a script
//! and then runs it.
//!
//! A test that writes an executable and runs it at once can fail with
//! `ETXTBSY` (`Text file busy`). Cargo runs a crate's tests as threads of one
//! process, and any thread that forks between the write and the exec leaves
//! the script open for writing in the child, which keeps the kernel from
//! exec-ing it. It shows on a loaded host, where forks land in the gap, and
//! not on an idle runner, so it reads as a flake.
//!
//! Here the file is only ever open for writing inside the `install` child, so
//! no fork of the test process can hold it.

use std::path::Path;
use std::process::Command;

/// `body` at `path`, mode 0755, ready to run.
///
/// The body goes to a private temporary file beside `path`, `install` puts it
/// in place with the mode set, and the temporary file is removed. `path`
/// itself is never opened for writing by this process, so a thread forking
/// elsewhere in the test binary cannot hold it open and fail the exec.
pub fn write_exe(path: &Path, body: &str) {
    let dir = path.parent().expect("write_exe: a path in a directory");
    std::fs::create_dir_all(dir).expect("write_exe: cannot make the directory");

    let staged = staging_path(path);
    write_private(&staged, body);
    // The child opens `path` for writing; nothing of ours ever does.
    let placed = install(&staged, path);
    // The temporary file goes whether the copy came off or not.
    let _ = std::fs::remove_file(&staged);
    placed.expect("write_exe: cannot put the script in place");
}

/// The temporary file of `path`: beside it and named for it, so a call
/// staging one target never touches another's. The clock says which call made
/// it, since every test of a crate shares one process id.
fn staging_path(path: &Path) -> std::path::PathBuf {
    use std::time::{SystemTime, UNIX_EPOCH};

    let name = path
        .file_name()
        .expect("write_exe: a path with a file name");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("write_exe: the clock is before the epoch")
        .as_nanos();
    let mut staged = std::ffi::OsString::from(name);
    staged.push(format!(".staged.{}-{}", std::process::id(), nanos));
    path.parent().unwrap().join(staged)
}

/// The body at `path`, private to this account: `install` reads it as us, so
/// nothing wider is needed, and a body may hold a secret.
fn write_private(path: &Path, body: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .expect("write_exe: cannot open the temporary file");
    file.write_all(body.as_bytes())
        .expect("write_exe: cannot write the temporary file");
    file.flush()
        .expect("write_exe: cannot flush the temporary file");
}

/// Put `staged` at `path` with mode 0755 in a child process, which is the
/// only writer `path` ever has.
fn install(staged: &Path, path: &Path) -> Result<(), String> {
    let out = Command::new("install")
        .args(["-m", "0755", "--"])
        .arg(staged)
        .arg(path)
        .output()
        .map_err(|e| format!("install {}: {e}", path.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "install {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}
