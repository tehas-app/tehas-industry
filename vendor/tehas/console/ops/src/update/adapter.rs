//! `console update adapter wait <home> <seconds>`: what install.sh asks right
//! after it restarts the adapter host's unit, so the first poll of the new
//! dispatcher meets the new host and no silent socket. The socket is the
//! console's own of the five the host binds, in the directory its other
//! callers ask (`tehas_core::features::adapter_sock_dir`). A plain connect is
//! the ask, again and again under the bound; a bound of 0 is one ask, for a
//! host whose restart failed. Silent when it answers and the account has the
//! five files a plugins run writes; else every reason is on standard error, for
//! install.sh's later line.
//!
//! A session that began before root's step lacks the group the directory opens
//! to: no restart and no waiting mends that, so it ends at once, and what is
//! said is the whole cure.
//!
//! Exit: 0 answered, 1 out of time, 64 usage, 77 closed to this session, 78 no
//! socket to ask or one of the five files missing, which no restart changes:
//! install.sh then names root's step.

use super::{finish, root, tell};
use std::io::ErrorKind;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use tehas_adapter_api::sockets::Socket;
use tehas_core::features;

/// The rest between two asks.
const PAUSE: Duration = Duration::from_millis(200);

/// The console's socket of the adapter host of `home`, or why there is none.
fn console_socket(lookup: &dyn Fn(&str) -> Option<String>, home: &Path) -> Result<PathBuf, String> {
    if !features::adapter_installed_in(lookup, Some(home)) {
        return Err(format!(
            "no adapter host is installed in {}",
            home.display()
        ));
    }
    let dir = features::adapter_sock_dir(lookup)?
        .ok_or("nothing names the adapter host's socket directory to this account")?;
    Ok(Path::new(&dir).join(Socket::Console.name()))
}

/// Whether the directory of `sock` lets this session in. A socket the host has
/// just made and not yet opened to the group is refused too, and that passes.
fn shut(sock: &Path) -> bool {
    std::fs::symlink_metadata(sock).is_err_and(|e| e.kind() == ErrorKind::PermissionDenied)
}

/// Ask `sock` until it answers or `bound` is out: the reason and the status.
fn answers_within(sock: &Path, bound: Duration) -> Result<(), (String, u8)> {
    let until = Instant::now() + bound;
    loop {
        match UnixStream::connect(sock) {
            Ok(_) => return Ok(()),
            Err(_) if shut(sock) => {
                let dir = sock.parent().unwrap_or(sock).display();
                let cure = root::login_again(&crate::account::name());
                return Err((format!("{cure}   ({dir} is closed to this session: one that began before root's step does not have the group it opens to)"), 77));
            }
            Err(why) if Instant::now() >= until => {
                let sock = sock.display();
                let within = match bound.as_secs() {
                    0 => String::new(),
                    s => format!(" within {s}s"),
                };
                return Err((format!("{sock} did not answer{within}: {why}"), 1));
            }
            Err(_) => thread::sleep(PAUSE),
        }
    }
}

/// What the ask came to, with the files of the account that are missing: only
/// root's step brings those, so it is the status whatever the host answered.
fn with_missing(
    asked: Result<(), (String, u8)>,
    missing: Option<String>,
) -> Result<(), (String, u8)> {
    match (asked, missing) {
        (asked, None) => asked,
        (Ok(()), Some(missing)) => Err((missing, 78)),
        (Err((why, _)), Some(missing)) => Err((format!("{why}; {missing}"), 78)),
    }
}

/// `console update adapter wait <home> <seconds>`.
pub fn verb(given: &[String]) -> u8 {
    let asked = match given {
        [word, home, bound] if word == "wait" => bound.parse::<u16>().ok().map(|s| (home, s)),
        _ => None,
    };
    let Some((home, seconds)) = asked else {
        tell("console update adapter: usage: wait <home> <seconds>");
        return 64;
    };
    let asked = console_socket(&features::env_lookup, Path::new(home))
        .map_err(|why| (why, 78))
        .and_then(|sock| answers_within(&sock, Duration::from_secs(seconds.into())));
    let missing =
        features::env_lookup("HOME").and_then(|home| finish::missing_files(Path::new(&home)));
    let Err((why, status)) = with_missing(asked, missing) else {
        return 0;
    };
    tell(&why);
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use tehas_core::testdir::TestDir;

    #[test]
    fn an_open_socket_answers_and_one_that_opens_late_is_waited_for() {
        let dir = TestDir::short();
        let sock = dir.join("console.sock");
        let late = sock.clone();
        let opens = thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            UnixListener::bind(late).unwrap()
        });
        assert_eq!(answers_within(&sock, Duration::from_secs(20)), Ok(()));
        let _held = opens.join().unwrap();
        assert_eq!(answers_within(&sock, Duration::ZERO), Ok(()));
    }

    #[test]
    fn a_socket_whose_host_is_gone_ends_at_the_bound_with_its_own_word() {
        let dir = TestDir::short();
        let sock = dir.join("console.sock");
        // The file of a host that was stopped stands, and nobody listens.
        drop(UnixListener::bind(&sock).unwrap());
        let start = Instant::now();
        let (why, status) = answers_within(&sock, Duration::from_secs(1)).unwrap_err();
        assert_eq!(status, 1);
        let took = start.elapsed();
        assert!(
            why.contains("console.sock did not answer within 1s: "),
            "{why}"
        );
        assert!(
            took >= Duration::from_secs(1) && took < Duration::from_secs(10),
            "{took:?}"
        );
    }

    #[test]
    fn a_directory_closed_to_this_session_ends_at_once_with_the_login_as_the_cure() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = TestDir::short();
        let place = dir.join("s");
        std::fs::create_dir(&place).unwrap();
        if std::fs::metadata(&place).unwrap().uid() == 0 {
            return; // nothing is closed to root
        }
        let sock = place.join("console.sock");
        let _held = UnixListener::bind(&sock).unwrap();
        let mode = |m| std::fs::set_permissions(&place, std::fs::Permissions::from_mode(m));
        mode(0o000).unwrap();
        let start = Instant::now();
        let said = answers_within(&sock, Duration::from_secs(20));
        mode(0o755).unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        let (why, status) = said.unwrap_err();
        assert_eq!(status, 77);
        assert!(
            why.starts_with("reboot, or run sudo loginctl terminate-user ")
                && why.contains(" is closed to this session"),
            "{why}"
        );
        // A socket not yet opened is waited for, as one that is not there.
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o000)).unwrap();
        let (why, status) = answers_within(&sock, Duration::ZERO).unwrap_err();
        assert_eq!(status, 1);
        assert!(why.contains("console.sock did not answer: "), "{why}");
    }

    #[test]
    fn a_missing_file_is_roots_step_whatever_the_host_answered() {
        let missing = || Some("these are missing: tehas-mcp".to_string());
        let silent = || Err(("no answer".to_string(), 1));
        assert_eq!(with_missing(Ok(()), None), Ok(()));
        assert_eq!(with_missing(silent(), None), silent());
        assert_eq!(
            with_missing(Ok(()), missing()),
            Err(("these are missing: tehas-mcp".to_string(), 78))
        );
        for status in [1, 77, 78] {
            assert_eq!(
                with_missing(Err(("no answer".to_string(), status)), missing()),
                Err(("no answer; these are missing: tehas-mcp".to_string(), 78))
            );
        }
    }

    #[test]
    fn the_socket_is_the_consoles_in_the_directory_the_callers_ask() {
        let home = TestDir::new("adapter-wait");
        let named =
            |n: &str| (n == "TEHAS_ADAPTER_SOCK_DIR").then(|| "/v/0a1b2c3d/sock".to_string());
        let why = console_socket(&named, &home).unwrap_err();
        assert!(why.starts_with("no adapter host is installed in "), "{why}");
        std::fs::create_dir(home.join("libexec")).unwrap();
        std::fs::write(home.join("libexec/tehas-adapter"), "").unwrap();
        assert_eq!(
            console_socket(&named, &home),
            Ok(PathBuf::from("/v/0a1b2c3d/sock/console.sock"))
        );
        let why = console_socket(&|_| None, &home).unwrap_err();
        assert!(
            why.starts_with("nothing names the adapter host's socket directory"),
            "{why}"
        );
    }

    #[test]
    fn any_other_question_is_a_usage_error() {
        for words in [
            vec![],
            vec!["wait", "/h"],
            vec!["ready", "/h", "1"],
            vec!["wait", "/h", "soon"],
        ] {
            let words: Vec<String> = words.into_iter().map(String::from).collect();
            assert_eq!(verb(&words), 64, "{words:?}");
        }
    }
}
