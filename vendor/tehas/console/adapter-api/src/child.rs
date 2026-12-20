//! The caller's starter of a child host (design DS4 3.2, tehas-factory
//! #5200): the one way a command reaches the plugin when no adapter host
//! runs. It starts `tehas-adapter --child` for one repository, waits for
//! the one ready line, and hands the caller its peer over the child's
//! socket: the same program as the service, with another door. Dropping
//! the [`Child`] ends the child, and its directory goes with it.
//!
//! The program goes by the caller's own `libexec`, where the release
//! stands the program and the component beside each other. The child is
//! started with an empty environment but the four names a program of the
//! host needs, so no proxy variable reaches it, as the unit clears them
//! (DS4 3.2). A caller that runs as root starts the child as another
//! account by uid and gid; the child's peer rule admits root beside it.
//!
//! Why new logic: these moments ran `gh` and curl as children; a wasm
//! component needs a host around it, and this is the smallest one.

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child as Process, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tehas_ports::RepoName;

use crate::caller::Down;
use crate::site::{AdapterSite, Lender};
use crate::sockets::Socket;

/// The seconds a caller waits for its child to say `ready`: long
/// enough for the component's compile on the smallest host, since the
/// child compiles before it prints.
pub const START: Duration = Duration::from_secs(60);

/// The seconds a started child is given to end once its stdin is closed.
const END: Duration = Duration::from_secs(10);

/// The environment a child keeps of the caller's: the four a program of
/// the host reads, and nothing else. No proxy variable reaches the
/// child, as the service's unit clears them (DS4 3.2).
const GIVEN: [&str; 4] = ["PATH", "HOME", "TMPDIR", "XDG_RUNTIME_DIR"];

/// Every setting of the service's goes under this name. The starter
/// gives the child none of them, and a child started with any of them
/// in its environment refuses to stand (DS4 3.2). The name lives here
/// because both halves of the child's contract read it.
pub const SETTING_PREFIX: &str = "TEHAS_ADAPTER_";

/// The names of the service's settings the process's environment
/// holds, in the order it holds them. Names only, never values: the
/// child asks what is there so it can refuse it.
pub fn setting_names() -> Vec<String> {
    use std::os::unix::ffi::OsStrExt;
    std::env::vars_os()
        .filter(|(name, _)| name.as_bytes().starts_with(SETTING_PREFIX.as_bytes()))
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect()
}

/// The folder of one `--for` inside a child's directory: the child makes
/// one folder for each repository it is given, and the connection's
/// folder says which (DS2 3.2). The name of a repository keeps its
/// owner and name as two path steps, so no two repositories share one
/// folder and none escapes the child's directory.
pub fn socket_folder(project: &RepoName) -> PathBuf {
    Path::new(project.owner()).join(project.name())
}

/// A child host and the site over it. Dropping it ends the child: the
/// caller holds the other end of the pipe the child serves until, and
/// the child's directory is taken away when it is gone.
#[derive(Debug)]
pub struct Child {
    /// The child process, until it is reaped.
    process: Option<Process>,
    /// The caller's end of the pipe the child serves until. Closing it
    /// ends the child.
    stdin: Option<std::process::ChildStdin>,
    /// The directory the child made, said by its ready line.
    dir: PathBuf,
    /// The folder of the one repository this child serves.
    folder: PathBuf,
    /// The one socket the child bound.
    socket: Socket,
    /// Whether the peer has been handed over: once is the rule.
    handed: AtomicBool,
}

impl Child {
    /// Start `program` (the `tehas-adapter` of the caller's own
    /// `libexec`) as the child of `project`, bound on `socket`, and
    /// wait at most [`START`] for its ready line. `as_user` is the uid
    /// and gid to run as, for a caller that is root (DS4 3.2).
    ///
    /// A child that says nothing, or says anything else, or ends before
    /// it is ready, is the `Down` a caller answers with before any write
    /// (hard rule 2): the child's own words went to the caller's stderr.
    pub fn start(
        program: &Path,
        socket: Socket,
        project: &RepoName,
        as_user: Option<(u32, u32)>,
    ) -> Result<Child, Down> {
        Child::start_within(program, socket, project, as_user, START)
    }

    /// [`start`] with the start bound given, so a law does not wait a
    /// minute on a child that says nothing.
    fn start_within(
        program: &Path,
        socket: Socket,
        project: &RepoName,
        as_user: Option<(u32, u32)>,
        start: Duration,
    ) -> Result<Child, Down> {
        let mut cmd = Command::new(program);
        cmd.arg("--child")
            .arg("--socket")
            .arg(socket.name())
            .arg("--for")
            .arg(project.as_str())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The child's reasons are for the person running the
            // command: they go where the command's own words go.
            .stderr(Stdio::inherit());
        for name in GIVEN {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        if let Some((uid, gid)) = as_user {
            cmd.uid(uid);
            cmd.gid(gid);
        }
        // A freshly written program on a slow volume can hold its own
        // exec for a moment ("Text file busy"): the starter gives the
        // busy word a short window of its own and asks again, and a
        // program still busy past the window answers as any child that
        // does not start.
        let busy_end = Instant::now() + Duration::from_millis(2000);
        let mut process = loop {
            match cmd.spawn() {
                Ok(process) => break process,
                Err(why) if why.raw_os_error() == Some(26) && Instant::now() < busy_end => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(why) => {
                    return Err(Down {
                        why: format!("the child {program:?} does not start: {why}"),
                    });
                }
            }
        };
        let stdin = process.stdin.take().ok_or_else(|| Down {
            why: "the child has no stdin to hold".to_string(),
        })?;
        // The ready line arrives after the component compiled, which is
        // the slowest thing the child does before it serves: the read
        // runs on a thread of its own so the bound is a wait, not a
        // hang.
        let out = process.stdout.take().ok_or_else(|| Down {
            why: "the child has no stdout to read".to_string(),
        })?;
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut out = BufReader::new(out);
            let mut line = String::new();
            let read = out.read_line(&mut line);
            let _ = tx.send((read, line));
        });
        let dir = match rx.recv_timeout(start) {
            // A line, whole: only the ready line is a child, and any
            // other saying stops the caller before any write.
            Ok((Ok(reads), line)) if reads > 0 => match ready_dir(&line) {
                Ok(dir) => dir,
                // The rambling child is ended too: the caller holds no
                // child it did not accept.
                Err(down) => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return Err(down);
                }
            },
            // The pipe closed with nothing on it: the child ended
            // before it was ready.
            Ok((Ok(_), _)) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(Down {
                    why: "the child ended before it said ready".to_string(),
                });
            }
            Ok((Err(why), _)) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(Down {
                    why: format!("the child's ready line does not read: {why}"),
                });
            }
            Err(_) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(Down {
                    why: format!("the child said nothing within {} seconds", start.as_secs()),
                });
            }
        };
        Ok(Child {
            process: Some(process),
            stdin: Some(stdin),
            dir,
            folder: socket_folder(project),
            socket,
            handed: AtomicBool::new(false),
        })
    }

    /// The site over the child's socket, as [`AdapterSite::connect_as`]
    /// gives it: the preflight realm question runs only now, after the
    /// child said ready, and never before it. The peer is handed over
    /// once; a second hand is refused, so no second caller speaks over
    /// a child another caller holds.
    pub fn site(
        &self,
        pin: Result<Option<tehas_ports::ProjectId>, String>,
        keys: Option<Arc<dyn Lender>>,
        bot: Option<std::num::NonZeroU64>,
    ) -> Result<AdapterSite, Down> {
        if self.handed.swap(true, Ordering::SeqCst) {
            return Err(Down {
                why: "the child's peer has been handed over once already".to_string(),
            });
        }
        let bot = bot.map(|b| b.get());
        AdapterSite::connect_as(&self.dir.join(&self.folder), self.socket, pin, bot, keys)
    }

    /// Where the child's directory stands, said by its ready line.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// The directory of a ready line: `ready <directory>`, with the word
/// `unconfined` allowed after it, and nothing else. The path must be
/// absolute: a child's directory stands under the runtime directory,
/// the temporary one, or `/tmp`.
fn ready_dir(line: &str) -> Result<PathBuf, Down> {
    let bad = |why: String| Err(Down { why });
    let words: Vec<&str> = line.trim_end().split(' ').collect();
    match words.as_slice() {
        ["ready", dir] | ["ready", dir, "unconfined"] => {
            let dir = PathBuf::from(dir);
            if dir.is_absolute() {
                Ok(dir)
            } else {
                bad(format!("the child's directory {dir:?} is not absolute"))
            }
        }
        _ => bad(format!("the child said {line:?} instead of ready")),
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // Closing the pipe the child serves until ends it, as the design
        // has it: the caller holds the other end, and a caller that dies
        // takes its child with it.
        self.stdin = None;
        if let Some(mut process) = self.process.take() {
            let until = Instant::now() + END;
            loop {
                match process.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < until => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    _ => {
                        let _ = process.kill();
                        let _ = process.wait();
                        break;
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The starter gives the child four names, and none of them is a
    /// name of the service's settings: a child of a bound never wakes
    /// holding the service's own words (DS4 3.2).
    #[test]
    fn the_given_names_hold_no_setting_of_the_service() {
        for name in GIVEN {
            assert!(
                !name.starts_with(SETTING_PREFIX),
                "{name} is a name of the service's"
            );
        }
    }

    /// One folder for each repository, its owner and name as two steps,
    /// and no two of them one folder.
    #[test]
    fn one_folder_for_each_for() {
        let a = socket_folder(&RepoName::new("tehas-app/tehas-industry").expect("a name"));
        let b = socket_folder(&RepoName::new("tehas-app/tehas-factory").expect("a name"));
        assert_eq!(a, Path::new("tehas-app").join("tehas-industry"));
        assert_eq!(b, Path::new("tehas-app").join("tehas-factory"));
        assert_ne!(a, b);
        // No repository names its way out of the child's directory:
        // neither step is `.` or `..`, by the ports' own rule.
        let up = socket_folder(&RepoName::new("a/..b").expect("a name"));
        assert!(!up.starts_with(".."));
    }

    /// The ready line owns the directory: only `ready <directory>`, and
    /// the word `unconfined` after it, say where the child stands.
    #[test]
    fn the_ready_line_names_the_directory_alone() {
        assert_eq!(
            ready_dir("ready /run/user/2002/ta.000abc\n").expect("ready"),
            PathBuf::from("/run/user/2002/ta.000abc")
        );
        assert_eq!(
            ready_dir("ready /run/user/2002/ta.000abc unconfined\n").expect("said"),
            PathBuf::from("/run/user/2002/ta.000abc")
        );
        for line in [
            "",
            "waiting\n",
            "ready\n",
            "ready ta.000abc\n",
            "not ready /tmp/x\n",
        ] {
            assert!(ready_dir(line).is_err(), "{line:?} is no ready line");
        }
    }

    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// A child made ready by the law, over a folder whose socket is
    /// answered by the ports' fake: no process, only the shape the
    /// starter ends up holding.
    fn ready_child() -> (Child, PathBuf) {
        use crate::lend::Desk;
        use crate::serve;
        use std::os::unix::fs::DirBuilderExt;
        use tehas_ports::fake::{FakeSite, World};
        let root = if std::env::temp_dir().as_os_str().len() + 40 < 107 {
            std::env::temp_dir()
        } else {
            PathBuf::from("/tmp")
        };
        let dir = root.join(format!(
            "chld-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let folder = socket_folder(&RepoName::new("a/b").expect("a name"));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir.join(&folder))
            .expect("the child's directory");
        let path = dir.join(&folder).join(Socket::Console.name());
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("the socket binds");
        let world = World::new();
        let site = FakeSite::new(&world);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let site = site.clone();
                let desk = Desk::new(Duration::from_secs(540));
                serve::answer(stream, Socket::Console, &site, &desk);
            }
        });
        (
            Child {
                process: None,
                stdin: None,
                dir: dir.clone(),
                folder,
                socket: Socket::Console,
                handed: AtomicBool::new(false),
            },
            dir,
        )
    }

    /// The starter hands the peer over once: the first hand answers the
    /// site's preflight over the child's folder, and the second hand is
    /// refused, so no second caller speaks over a child another caller
    /// holds.
    #[test]
    fn the_peer_is_handed_over_once() {
        use tehas_ports::Realm;
        let (child, dir) = ready_child();
        let site = child
            .site(Ok(None), None, None)
            .expect("the peer is handed over once");
        assert_eq!(
            tehas_ports::Site::realms(&site),
            &[Realm::CodeHost, Realm::Issues, Realm::Tickets],
            "the site came over the child's socket"
        );
        let why = match child.site(Ok(None), None, None) {
            Err(why) => why,
            Ok(_) => panic!("a second hand is refused"),
        };
        assert!(why.why.contains("once"), "{why:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A child that stays silent past its start bound is stopped with
    /// nothing sent, its process gone when the answer comes back
    /// (DS4 3.2). The bound is given, so the law waits a breath on the
    /// silent program and no compile is stalled on purpose.
    #[test]
    fn a_child_silent_past_the_bound_is_stopped_with_nothing_sent() {
        use std::os::unix::fs::PermissionsExt;
        let root = if std::env::temp_dir().as_os_str().len() + 40 < 107 {
            std::env::temp_dir()
        } else {
            PathBuf::from("/tmp")
        };
        let dir = root.join(format!(
            "slnt-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("the law's folder");
        // A child that never says ready, and says where its pid stands.
        let program = dir.join("silent");
        std::fs::write(&program, "#!/bin/sh\necho $$ > \"$0.pid\"\nexec sleep 30\n")
            .expect("the silent program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("the program runs");
        let repo = RepoName::new("a/b").expect("a name");
        let down = Child::start_within(
            &program,
            Socket::Console,
            &repo,
            None,
            Duration::from_millis(300),
        )
        .expect_err("a child that says nothing is no child");
        assert!(down.why.contains("said nothing"), "{down:?}");
        // The pid line lands a breath after the starter's kill.
        let pid_file = program.with_extension("pid");
        let until = Instant::now() + Duration::from_secs(10);
        while !pid_file.exists() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .expect("the pid line")
            .trim()
            .parse()
            .expect("a pid");
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "the silent child outlived the bound"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
