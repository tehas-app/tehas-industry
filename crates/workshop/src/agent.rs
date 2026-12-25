//! `industry-workshop agent`: one agent session, as the agent's own user
//! (DS2 3.6).
//!
//! The workshop runs as its own user, whose sockets reach the projects
//! with the workshop's whole rights. pi does not run as that user: the
//! workshop opens the agent's socket, `industry-agent.socket`, which its
//! user alone may open, and systemd starts this command on the connection
//! as `workshop-agent`, in `industry-agent@.service`, with the connection
//! as its standard input and output. No setuid program and no sudo.
//!
//! It reads one line ([`workshop_sessions::read_agent_line`]): pi's model
//! and its environment, of a closed list of names. Everything else is its
//! own and the unit's: pi's program, its home, which is its working folder
//! too, its rules, its settings with the bounded shell, its skills and
//! extensions, which the workshop's user keeps and pi reads where they are,
//! its scratch, which is emptied first, its key to the factory, a copy
//! of its own, and the millwright's memory, which the workshop reads by
//! the folder's group. The millwright skill's scripts find the agent's own
//! settings under its home, where `industry workshop create` writes them.
//! Then it starts pi on the same
//! stream and stays its parent. When pi ends, what it left running is
//! ended. When the workshop closes the stream, pi is given the grace a
//! shift's end gives it to stop, and is then killed.
//!
//! Before all of it, it reads its own process's fence, as the unit's
//! `NoNewPrivileges=` and its user give it, from `/proc/self/status`
//! (DS2 3.5): no privilege to be gained by an exec, and no capability held.
//! A unit's text proves nothing, and an image's drop-in may undo the lines.
//! Where a fence is missing it starts nothing: it says which and ends with
//! 78.
//!
//! A line it does not read starts nothing: it says why and ends with 64.
//!
//! Then it tries to make a user namespace, in which a program of the session
//! would hold every capability, and which the unit's `RestrictNamespaces=`
//! refuses. Where nothing does, it says so on the stream, for the chat, and
//! ends with 78.
//!
//! Then it asks the container's network fence ([`crate::fence`]), as every
//! session of the unit does, before it touches a folder. Where that is not
//! there it says so on the stream, for the chat, and ends with 78. Where pi
//! will not reach the factory's records through it, it says that too, and
//! starts pi.

use std::io::Read as _;
use std::io::Write as _;
use std::net::IpAddr;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use workshop_sessions::{AGENT_LINE_MAX, AgentStart, PiShell, SYSTEM, read_agent_line};

/// The folders the agent's unit names, each the agent user's own but the
/// shared one, which pi reads and does not write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// pi's program.
    pub pi: PathBuf,
    /// pi's home and working folder: its rules and its settings are here.
    pub home: PathBuf,
    /// The folder of each factory's scratch, pi's `TMPDIR`.
    pub scratch: PathBuf,
    /// The folder of pi's keys to the factories, one file each.
    pub keys: PathBuf,
    /// pi's agent folder as the workshop's user keeps it: its skills and
    /// extensions are read by pi where they are ([`SHARED`]).
    pub shared: PathBuf,
    /// The millwright's memory, which pi's verbs keep their holds,
    /// lessons, asks and actions in.
    pub memory: PathBuf,
    /// An address the network fence lets this user reach on no other port
    /// than its own: the fence is asked there. None is no fence.
    pub refused: Option<IpAddr>,
}

/// What of the workshop's agent folder pi reads where it stands: a link of
/// each name in pi's own agent folder.
pub const SHARED: [&str; 2] = ["skills", "extensions"];

/// The flags of `agent`, each once and each needed.
pub fn parse(rest: &[String]) -> Result<Args, String> {
    let mut pi = None;
    let mut home = None;
    let mut scratch = None;
    let mut keys = None;
    let mut shared = None;
    let mut memory = None;
    let mut refused = None;
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--refused" => &mut refused,
            "--pi" => &mut pi,
            "--home" => &mut home,
            "--scratch" => &mut scratch,
            "--keys" => &mut keys,
            "--shared" => &mut shared,
            "--memory" => &mut memory,
            _ => return Err(format!("agent: {flag:?} is not a flag of agent")),
        };
        let value = it
            .next()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("agent: {flag} needs a value"))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("agent: {flag} is given twice"));
        }
    }
    let refused = refused
        .map(|at: PathBuf| crate::fence::address(&at.to_string_lossy()))
        .transpose()?;
    match (pi, home, scratch, keys, shared, memory) {
        (Some(pi), Some(home), Some(scratch), Some(keys), Some(shared), Some(memory)) => Ok(Args {
            pi,
            home,
            scratch,
            keys,
            shared,
            memory,
            refused,
        }),
        _ => Err("agent needs --pi, --home, --scratch, --keys, --shared and --memory".into()),
    }
}

/// The line on standard input, read a byte at a time from the stream
/// itself, with no buffer between, so that nothing past its newline is
/// taken from pi. Err: it ends before its newline, or is longer than the
/// bound.
fn read_line() -> Result<String, String> {
    let mut stdin = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
        .map_err(|e| format!("the stream: {e}"))?;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stdin.read(&mut byte) {
            Ok(0) => return Err("the stream ended before its line did".into()),
            Ok(_) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
                if line.len() > AGENT_LINE_MAX {
                    return Err(format!("the line is longer than {AGENT_LINE_MAX} bytes"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("the line: {e}")),
        }
    }
    String::from_utf8(line).map_err(|_| "the line is not UTF-8".into())
}

/// The rules, the settings, the skills and the extensions pi reads in its
/// home: the rules as this program holds them, the settings naming this
/// program as pi's bounded shell, the skills and the extensions links to
/// the folders the workshop keeps.
fn ready_home(a: &Args) -> Result<PathBuf, String> {
    let system = a.home.join("system.md");
    write_own(&system, SYSTEM)?;
    let shell = std::env::current_exe().map_err(|e| format!("this program's own path: {e}"))?;
    PiShell {
        settings: workshop_sessions::pi_settings(&a.home),
        program: shell,
    }
    .install()?;
    let agent_dir = workshop_sessions::skills_dir(&a.home)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| a.home.clone());
    for name in SHARED {
        let (link, to) = (agent_dir.join(name), a.shared.join(name));
        if std::fs::read_link(&link).is_ok_and(|was| was == to) {
            continue;
        }
        // A file, a folder or another link there is replaced.
        let _ = std::fs::remove_file(&link).or_else(|_| std::fs::remove_dir_all(&link));
        std::os::unix::fs::symlink(&to, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    }
    Ok(system)
}

/// Writes `text` to `path`, a file of mode 600 of this user, whole.
fn write_own(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(path).ok().as_deref() == Some(text) {
        return Ok(());
    }
    settings::write_atomic(path, text.as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The factory's scratch, made when it is not there and emptied when it is.
fn ready_scratch(a: &Args, factory: &str) -> Result<PathBuf, String> {
    let dir = a.scratch.join(factory);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .and_then(|()| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    workshop_sessions::empty(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The capability sets that must be empty on the agent's process: what it
/// holds now and what it may take up. The bounding set is left full by a
/// unit that names none, and with no new privileges nothing can fill the
/// two from it.
const EMPTY_SETS: [&str; 2] = ["CapEff", "CapPrm"];

/// Ok when this process is fenced as the agent's unit fences it: Err says
/// which fence is missing.
fn fenced() -> Result<(), String> {
    let at = "/proc/self/status";
    let status = std::fs::read_to_string(at).map_err(|e| {
        format!("{at}: {e}: this process's fence is not read, so pi is not started")
    })?;
    match bounded::missing_fence(&status, &EMPTY_SETS) {
        None => Ok(()),
        Some(set) if EMPTY_SETS.contains(&set) => Err(format!(
            "{set} is not 0 in {at}: this process holds a capability, so pi is not started"
        )),
        Some(line) => Err(format!(
            "{line} is not 1 in {at}: this process may gain privileges, so \
             NoNewPrivileges= of industry-agent@.service does not hold, and pi is not started"
        )),
    }
}

/// Ok when this process is refused a user namespace. It tries to make one, as
/// no file tells what a filter of system calls refuses. Where that works this
/// process is in the new one, so the caller is to end and start nothing. Any
/// other answer than the filter's EPERM leaves the fence unproved. To be asked
/// before the runtime: a process with threads can make no user namespace.
fn makes_no_namespace() -> Result<(), String> {
    use nix::sched::{CloneFlags, unshare};
    let found = match unshare(CloneFlags::CLONE_NEWUSER) {
        Err(nix::errno::Errno::EPERM) => return Ok(()),
        Ok(()) => "one was made".to_owned(),
        Err(e) => format!("trying it: {e}"),
    };
    Err(format!(
        "this process may be able to make a user namespace ({found}), so RestrictNamespaces= of \
         industry-agent@.service does not hold, and pi is not started: sudo incus exec workshop \
         -- systemctl cat industry-agent@.service shows each file that sets it, and the last counts"
    ))
}

/// Says `why` in the journal and in the chat, which reads the stream alone.
/// Where that is gone nobody reads it.
fn told(why: &str) {
    eprintln!("industry-workshop: agent: {why}");
    let _ = std::io::stdout().write_all(workshop_sessions::agent_told_line(why).as_bytes());
}

/// `industry-workshop agent`, the code it ends with: pi's own when pi ran,
/// 78 when this process or its network is not fenced, 64 when the line does
/// not read, 1 when pi could not be started.
pub fn command(a: Args) -> u8 {
    if let Err(why) = fenced() {
        eprintln!("industry-workshop: agent: {why}");
        return 78;
    }
    let start = match read_line().and_then(|line| read_agent_line(&line)) {
        Ok(start) => start,
        Err(why) => {
            eprintln!("industry-workshop: agent: {why}");
            return 64;
        }
    };
    // No thread runs yet: nothing above starts one.
    if let Err(why) = makes_no_namespace() {
        told(&why);
        return 78;
    }
    let missing = || Err(crate::fence::MISSING.to_owned());
    let holds = |at| crate::fence::holds(at).map_err(|shut| shut.why().to_owned());
    if let Err(why) = a.refused.map_or_else(missing, holds) {
        told(&why);
        return 78;
    }
    let url = start.env.get("MW_MCP_URL").zip(a.refused);
    if let Some(why) = url.and_then(|(url, at)| crate::fence::records_shut(url, at)) {
        told(&why);
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("industry-workshop: agent: the runtime: {e}");
            return 1;
        }
    };
    match runtime.block_on(run(&a, &start)) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("industry-workshop: agent: {}: {why}", start.factory());
            1
        }
    }
}

async fn run(a: &Args, start: &AgentStart) -> Result<u8, String> {
    let factory = start.factory();
    let system = ready_home(a)?;
    let scratch = ready_scratch(a, factory)?;
    let key = a.keys.join(settings::mcp_key_env(factory));
    // The stream, as this process holds it beside pi, to hear it close.
    let held = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| format!("the stream: {e}"))?;
    let mut pi = bounded::program(&a.pi);
    // Its rules are `system.md` in its home, as pi's arguments name them.
    debug_assert_eq!(system, a.home.join("system.md"));
    pi.args(workshop_sessions::pi_args(&a.home, &start.model))
        .env_clear()
        .envs(&start.env)
        .env("HOME", &a.home)
        .env("TMPDIR", &scratch)
        .env("MW_MCP_KEY_FILE", &key)
        .env("MW_MEMORY", &a.memory)
        .envs(
            ["USER", "LOGNAME"]
                .iter()
                .filter_map(|n| Some((*n, std::env::var(n).ok()?))),
        )
        .current_dir(&a.home)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    let mut child = tokio::process::Command::from(pi)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", a.pi.display()))?;
    let status = tokio::select! {
        status = child.wait() => status,
        () = closed(held) => {
            let grace = Duration::from_secs(workshop_sessions::STOP_GRACE_SECONDS);
            match tokio::time::timeout(grace, child.wait()).await {
                Ok(status) => status,
                Err(_) => {
                    let _ = child.start_kill();
                    child.wait().await
                }
            }
        }
    }
    .map_err(|e| format!("pi: {e}"))?;
    if let Some(mark) = start.env.get(workshop_sessions::MARK_ENV) {
        let n = workshop_sessions::kill(mark);
        if n > 0 {
            eprintln!("industry-workshop: agent: {factory}: killed {n} that pi left running");
        }
    }
    use std::os::unix::process::ExitStatusExt as _;
    Ok(status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(1))
}

/// Returns once the workshop has closed the stream whole. pi reads the
/// stream and this process never does: a thread of its own waits for the
/// hang-up alone, and the stream's flags are left as pi was given them. A
/// workshop that closes its writing half alone, as a shift's end does,
/// gives pi the end of its input, and pi stops on its own. Where the wait
/// itself fails, this never returns, and pi ends when its input ends.
async fn closed(stream: OwnedFd) {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
        // The hang-up and an error are said whatever is asked: nothing
        // else is, so a byte for pi wakes nothing here.
        let gone = PollFlags::POLLHUP | PollFlags::POLLERR;
        loop {
            let mut fds = [PollFd::new(stream.as_fd(), PollFlags::empty())];
            match poll(&mut fds, PollTimeout::NONE) {
                Ok(_) if fds[0].revents().is_some_and(|r| r.intersects(gone)) => {
                    let _ = tx.send(());
                    return;
                }
                Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                Err(_) => return,
            }
        }
    });
    if rx.await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn agent_takes_each_folder_once_and_all_of_them() {
        let all = words(&[
            "--pi",
            "/p",
            "--home",
            "/h",
            "--scratch",
            "/s",
            "--keys",
            "/k",
            "--shared",
            "/sh",
            "--memory",
            "/m",
            "--refused",
            "192.0.2.1",
        ]);
        let a = parse(&all).expect("reads");
        assert_eq!(a.pi, PathBuf::from("/p"));
        assert_eq!(a.shared, PathBuf::from("/sh"));
        assert_eq!(a.refused, Some(IpAddr::from([192, 0, 2, 1])));
        assert_eq!(parse(&all[..12]).expect("reads").refused, None);
        assert!(parse(&all[..10]).is_err(), "one missing");
        let mut twice = all.clone();
        twice.extend(words(&["--pi", "/q"]));
        assert!(parse(&twice).is_err(), "given twice");
        assert!(parse(&words(&["--pi", ""])).is_err(), "empty");
        assert!(parse(&words(&["--shell", "/bin/sh"])).is_err(), "unknown");
    }
}
