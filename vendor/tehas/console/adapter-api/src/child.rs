//! The caller's starter of a child host (design DS4 3.2, tehas-factory
//! #5200): the one way a command reaches the plugin when no adapter host
//! runs. It starts `tehas-adapter --child` for one repository, waits for
//! the one ready line, and hands the caller its peer over the child's
//! socket: the same program as the service, with another door. Dropping
//! the [`Child`] ends the child, which takes its directory away itself;
//! the caller does so only for a child that did not end well.
//!
//! The program goes by the caller's own `libexec`, where the release
//! stands the program and the component beside each other. The child is
//! started with an empty environment but the four names a program of the
//! host needs, so no proxy variable reaches it, as the unit clears them
//! (DS4 3.2). The live run's word naming the record of served calls goes
//! along where the caller holds it, so a child writes its served calls
//! where the service writes its own; the child opens the record before
//! its fence. A caller that runs as root starts the child as another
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
use crate::sockets::{Serve, Socket};

/// The seconds a caller waits for its child to say `ready`: long
/// enough for the component's compile on the smallest host, since the
/// child compiles before it prints.
pub const START: Duration = Duration::from_secs(60);

/// The seconds a started child is given to end once its stdin is closed.
const END: Duration = Duration::from_secs(10);

/// The status of a child that ended by itself while its caller was still
/// there, for it could not accept any more. It took its directory away
/// before it ended, as a child that ends with success does. A child that
/// refuses to serve or cannot take its directory away ends with 78, one
/// with words it does not know with 64.
pub const ENDED_ITSELF: i32 = 1;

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

/// Whether the whole path of the `socket` in `folder` under `dir` fits the
/// bound of `sun_path`: 107 characters and the zero that ends them.
fn socket_fits(dir: &Path, folder: &Path, socket: Socket) -> bool {
    dir.as_os_str().len() + 1 + folder.as_os_str().len() + 1 + socket.name().len() <= 107
}

/// The folder of one `--for` inside a child's directory `dir`, for the one
/// `socket` bound in it: the readable two steps where the socket's whole
/// path fits, else 40 lower case hex characters of the sha256 of
/// `owner/name` as it stands, under a `~` no owner can begin with, so no
/// two repositories meet (tehas-app/tehas-factory#5615); `None` says the
/// base itself stands too deep for either.
pub fn socket_folder_for(dir: &Path, project: &RepoName, socket: Socket) -> Option<PathBuf> {
    if socket_fits(dir, &socket_folder(project), socket) {
        return Some(socket_folder(project));
    }
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(project.as_str().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let hashed = PathBuf::from(format!("~{}", &hash[..40]));
    socket_fits(dir, &hashed, socket).then_some(hashed)
}

/// A child host and the site over it. Dropping it ends the child: the
/// caller holds the other end of the pipe the child serves until. The
/// child takes its directory away as it ends, and the caller only does
/// so in place of a child that was killed or whose status says nothing of
/// its directory.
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
        for name in GIVEN.into_iter().chain([crate::record::LIVE_CALLS]) {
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
                        turned_away: false,
                    });
                }
            }
        };
        let stdin = process.stdin.take().ok_or_else(|| Down {
            why: "the child has no stdin to hold".to_string(),
            turned_away: false,
        })?;
        // The ready line arrives after the component compiled, which is
        // the slowest thing the child does before it serves: the read
        // runs on a thread of its own so the bound is a wait, not a
        // hang.
        let out = process.stdout.take().ok_or_else(|| Down {
            why: "the child has no stdout to read".to_string(),
            turned_away: false,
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
                    turned_away: false,
                });
            }
            Ok((Err(why), _)) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(Down {
                    why: format!("the child's ready line does not read: {why}"),
                    turned_away: false,
                });
            }
            Err(_) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(Down {
                    why: format!("the child said nothing within {} seconds", start.as_secs()),
                    turned_away: false,
                });
            }
        };
        // A base too deep for either folder is the caller's Down, named.
        let folder = socket_folder_for(&dir, project, socket).ok_or_else(|| {
            let _ = process.kill();
            let _ = process.wait();
            Down {
                why: format!("{} is too deep a base for a socket", dir.display()),
                turned_away: false,
            }
        })?;
        Ok(Child {
            process: Some(process),
            stdin: Some(stdin),
            dir,
            folder,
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
                turned_away: false,
            });
        }
        let bot = bot.map(|b| b.get());
        let folder = self.dir.join(&self.folder);
        AdapterSite::connect_as(&folder, Serve::Child(self.socket), pin, bot, keys)
    }

    /// Where the child's directory stands, said by its ready line.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The repository's folder as the child made it: it comes from here,
    /// never from a look at the name.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// End the child: close the pipe it serves until, and kill it where it
    /// still stands after `within`. A child that ended with success or with
    /// [`ENDED_ITSELF`] took its directory away before it ended, and its name
    /// was free from then on: what stands there now is another caller's
    /// child, and stays. Any other end leaves the directory, and its name
    /// taken, so it goes here.
    fn end_within(&mut self, within: Duration) {
        self.stdin = None;
        let Some(mut process) = self.process.take() else {
            return;
        };
        let until = Instant::now() + within;
        let took_it_away = loop {
            match process.try_wait() {
                Ok(Some(status)) => break status.success() || status.code() == Some(ENDED_ITSELF),
                Ok(None) if Instant::now() < until => {
                    thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = process.kill();
                    let _ = process.wait();
                    break false;
                }
            }
        };
        if !took_it_away {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// The directory of a ready line: `ready <directory>`, with the word
/// `unconfined` allowed after it, and nothing else. The path must be
/// absolute: a child's directory stands under the runtime directory,
/// the temporary one, or `/tmp`.
fn ready_dir(line: &str) -> Result<PathBuf, Down> {
    let bad = |why: String| {
        Err(Down {
            why,
            turned_away: false,
        })
    };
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
        self.end_within(END);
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

    /// The longest names GitHub allows, 39 of owner and 100 of name, are
    /// served at one hashed step that binds where the readable two steps
    /// cannot; a last character of letter or case takes another folder, and
    /// a base too deep for even the hashed step answers None (tehas-app/tehas-factory#5615).
    #[test]
    fn a_long_project_binds_at_its_own_hashed_step() {
        use std::os::unix::fs::DirBuilderExt;
        let root = if std::env::temp_dir().as_os_str().len() + 68 < 107 {
            std::env::temp_dir()
        } else {
            PathBuf::from("/tmp")
        };
        let dir = root.join(format!("l615-{}", std::process::id()));
        let owner = "o".repeat(39);
        let repo =
            RepoName::new(format!("{owner}/{}a", "n".repeat(99))).expect("a name as GitHub allows");
        let folder =
            socket_folder_for(&dir, &repo, Socket::Console).expect("the long name is served");
        let step = folder.to_str().expect("one step reads");
        assert!(
            folder.components().count() == 1
                && step.starts_with('~')
                && step.len() == 41
                && step[1..]
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{step} is not one hashed step of 41 lower case hex characters"
        );
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir.join(&folder))
            .expect("the hashed folder stands");
        let path = dir.join(&folder).join(Socket::Console.name());
        assert!(
            std::os::unix::net::UnixListener::bind(&path).is_ok(),
            "{path:?} binds"
        );
        let readable = dir.join(socket_folder(&repo)).join(Socket::Console.name());
        assert!(
            std::os::unix::net::UnixListener::bind(&readable).is_err(),
            "{readable:?} stands past the bound"
        );
        let other =
            RepoName::new(format!("{owner}/{}A", "n".repeat(99))).expect("the ports keep case");
        assert_ne!(
            folder,
            socket_folder_for(&dir, &other, Socket::Console).expect("served too"),
            "two projects never meet in one folder"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let deep = PathBuf::from(format!("/{}", "t".repeat(80)));
        assert_eq!(
            socket_folder_for(&deep, &repo, Socket::Console),
            None,
            "a base too deep is refused by its name"
        );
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

    /// A folder of a law, with the stub child in it that makes its directory
    /// under the one fixed name `ta`, which must be free, says ready, and
    /// then does `rest`.
    fn stub_of_one_name(rest: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!(
            "one-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&home).expect("the law's folder");
        let program = home.join("tehas-adapter");
        let body = format!(
            "#!/bin/sh\nd='{}'\nmkdir \"$d\" && mkdir -p \"$d/a/b\" || exit 1\necho \"ready $d\"\n{rest}\n",
            home.join("ta").display()
        );
        std::fs::write(&program, body).expect("the stub");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("the stub runs");
        (home, program)
    }

    /// The stub `program`, started for `a/b`.
    fn started(program: &Path) -> Child {
        let repo = RepoName::new("a/b").expect("a name");
        Child::start(program, Socket::Console, &repo, None).expect("the stub says ready")
    }

    /// Two callers side by side, in the order that lost the second one its
    /// socket: the first child takes its directory away and ends, well or by
    /// itself, a second child makes its own under the free name, and only
    /// then does the first caller let go. The second child's directory
    /// stands, and goes with the second child.
    #[test]
    fn a_caller_leaves_the_directory_another_child_made_since() {
        for status in [0, ENDED_ITSELF] {
            let (home, program) =
                stub_of_one_name(&format!("cat >/dev/null\nrm -rf \"$d\"\nexit {status}"));
            let mut first = started(&program);
            first.stdin = None;
            let ended = first.process.as_mut().expect("the first child").wait();
            assert_eq!(ended.expect("it ends").code(), Some(status));
            assert!(!first.dir().exists(), "it took its directory with it");
            let second = started(&program);
            assert_eq!(second.dir(), first.dir(), "the second took the free name");
            drop(first);
            assert!(
                second.dir().join(second.folder()).exists(),
                "status {status}: the first caller took the second child's directory away"
            );
            drop(second);
            assert!(!home.join("ta").exists(), "the second child left nothing");
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    /// A child that had to be killed, and one that ended with a status that
    /// says nothing of its directory, took nothing away: the caller does it.
    #[test]
    fn the_directory_of_a_child_that_did_not_end_well_goes() {
        let (home, program) = stub_of_one_name("exec sleep 30");
        let mut killed = started(&program);
        assert!(killed.dir().exists(), "the child stands in its directory");
        killed.end_within(Duration::from_millis(100));
        assert!(!home.join("ta").exists(), "the killed child's directory");
        let _ = std::fs::remove_dir_all(&home);

        let (home, program) = stub_of_one_name("cat >/dev/null\nexit 3");
        let failed = started(&program);
        assert!(failed.dir().exists(), "the child stands in its directory");
        drop(failed);
        assert!(!home.join("ta").exists(), "the failed child's directory");
        let _ = std::fs::remove_dir_all(&home);
    }
}
