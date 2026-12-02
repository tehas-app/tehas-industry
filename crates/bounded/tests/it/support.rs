//! The scripts the tests run: small shells under a folder of their own,
//! written with std alone. The folder itself is the testing crate's
//! [`testing::TestDir`], the one owner of temp folders for tests.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A folder under the system's temp, named for the test's own pid, a
/// count and the clock, removed when the returned [`Dir`] is dropped. The
/// clock in the name keeps a folder of an earlier run (whose processes may
/// still be running its scripts) from being reused by this one.
pub fn dir(tag: &str) -> Dir {
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock")
        .as_nanos();
    let made = testing::TestDir::new(&format!("bounded-it-{tag}-{}-{clock}", std::process::id()));
    let path = made.path().to_path_buf();
    Dir { _made: made, path }
}

pub struct Dir {
    _made: testing::TestDir,
    pub path: PathBuf,
}

impl Dir {
    /// An executable shell script of these lines, and the command that runs
    /// it. Its shebang is `sh`, which is what the bound's group kill needs
    /// and what every caller of the helper runs.
    ///
    /// Every script is a file of its own: name, count and clock. It is
    /// written, synced and closed before the command is made, so the child
    /// sees the whole file and no writer holds it open.
    ///
    /// The command runs the interpreter on the script's path: the fresh
    /// file is only read, never execed. Execing a file a test just wrote
    /// can answer `Text file busy` on a tmpfs `/tmp` while other threads
    /// write beside it; execing the stable `/bin/sh` cannot, and running a
    /// script the same way `#!/bin/sh` would keeps the child, the group
    /// and `$$` what the tests read.
    pub fn script(&self, name: &str, body: &str) -> Command {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the clock")
            .as_nanos();
        let path = self.path.join(format!("{name}-{n}-{clock}"));
        let mut file = File::create(&path).expect("the script file");
        file.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
            .expect("the script");
        file.sync_all().expect("the synced script");
        drop(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("the mode");
        let mut command = Command::new("/bin/sh");
        command.arg(&path);
        command
    }
}

/// The bound a test of a run that outlives it uses: long enough that a
/// child that answers is not cut short, short enough that the kill is what
/// ends the test.
pub const SHORT: Duration = Duration::from_millis(200);

/// The group id in a `/proc/<pid>/stat` line: the fifth field, counted
/// past the name, which may hold spaces and parens.
pub fn group_in(stat: &str) -> u32 {
    let (_, after) = stat.rsplit_once(')').expect("the name in the stat line");
    after
        .split_whitespace()
        .nth(2)
        .expect("the group field")
        .parse()
        .expect("a group number")
}

/// The group id of the process `pid`, or None when it is gone: a test asks
/// whose group a child was in.
pub fn group_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    Some(group_in(&stat))
}

/// Whether this process can open a terminal: the rule the tests must read
/// the same way the helper does, since the group is only the child's own
/// when there is none.
pub fn on_a_terminal() -> bool {
    fs::File::open("/dev/tty").is_ok()
}

/// Wait until `path` is there, up to `within`: a script says it got the
/// signal by making a file.
pub fn waits_for(path: &Path, within: Duration) -> bool {
    let began = std::time::Instant::now();
    while !path.exists() {
        if began.elapsed() >= within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}
