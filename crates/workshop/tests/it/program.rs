//! The built `industry-workshop`, as every test here runs it.

use std::ffi::OsString;
use std::io::Write as _;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::OnceLock;
use std::time::Duration;

use nix::errno::Errno;

/// `industry-workshop` with `home` as its HOME. `serve` writes pi's settings
/// under HOME, so a run that inherited the test runner's would change the
/// user's real ones. Every spawn of the program goes through here.
pub fn workshop(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// [`workshop`] for the queue command, which asks a workshop's own socket
/// before the address a test gives it. On a machine that runs one, the test
/// stops here and never reaches it.
pub fn queue(home: &Path) -> Command {
    // A folder of root's, which only such a machine has.
    let live = Path::new("/run/industry");
    assert!(
        !live.exists(),
        "a workshop runs on this machine ({} is there), and this test would ask it",
        live.display()
    );
    workshop(home)
}

/// The queue command as a session on a host runs it: its `/run/industry` holds the
/// queue's socket, at which a test answers itself. The caller asks [`no_sandbox`]
/// first.
pub struct Session {
    home: testing::TestDir,
    run: testing::TestDir,
    words: Vec<OsString>,
    /// Where nobody answers.
    people: testing::Port,
}

impl Session {
    pub fn new() -> Session {
        let run = testing::TestDir::new("session");
        let words = testing::units::sandboxed(&run, workshop::PROGRAM_USER).unwrap();
        Session {
            home: testing::TestDir::new("workshop-home"),
            run,
            words,
            people: testing::Port::hold(),
        }
    }

    /// The socket of `factory`'s queue. Whoever asks there has this process's own
    /// uid, by the kernel's word.
    pub fn socket(&self, factory: &str) -> workshop::MillSocket {
        let at = workshop::mill_path(factory);
        let at = self.run.join("industry").join(at.file_name().unwrap());
        workshop::MillSocket {
            name: workshop::mill_socket(factory),
            listener: std::os::unix::net::UnixListener::bind(at).unwrap(),
            uid: nix::unistd::getuid().as_raw(),
        }
    }

    /// `industry-workshop queue`, its arguments still to come. The people's address
    /// is said as a session is told it, and asking there would fail.
    pub fn queue(&self) -> tokio::process::Command {
        let of = workshop(&self.home);
        let mut c = tokio::process::Command::new(&self.words[0]);
        c.args(&self.words[1..])
            .arg(of.get_program())
            .arg("queue")
            .env("HOME", &*self.home)
            .env("INDUSTRY_WORKSHOP_LISTEN", self.people.at().to_string())
            .kill_on_drop(true);
        c
    }
}

/// Set where [`the_interface_s_program`] is to be that program.
const INTERFACE: &str = "WORKSHOP_TESTS_INTERFACE_PROGRAM";

/// The words that start the Interface's program. It is this test binary, which has
/// the whole of it: `industry-interface` is one call of the same function of the
/// same library, by the same `Cargo.lock`. Cargo names a test the programs of its
/// own package alone, and one looked for in the build folder may be of an older
/// build; this one is built with the test, whoever runs it.
pub fn interface() -> Vec<OsString> {
    let me = std::env::current_exe().expect("this test").into_os_string();
    let mut words: Vec<OsString> = vec!["env".into(), format!("{INTERFACE}=1").into(), me];
    let test = "program::the_interface_s_program";
    words.extend(["--exact", test, "--nocapture"].map(OsString::from));
    words
}

/// The Interface's program, where [`interface`] started this. In a run of the tests
/// it is nothing.
#[test]
fn the_interface_s_program() -> ExitCode {
    if std::env::var_os(INTERFACE).is_none() {
        return ExitCode::SUCCESS;
    }
    interface_program::run()
}

/// Whether this machine lacks the sandbox in which a test starts the workshop as a
/// host does ([`testing::units`]), so that the test that asks is not run. It says so
/// loudly, and `MW_REQUIRE_SANDBOX=1` makes it a failure.
pub fn no_sandbox() -> bool {
    static LACKS: OnceLock<Option<String>> = OnceLock::new();
    not_run(LACKS.get_or_init(|| {
        let run = testing::TestDir::new("sandbox");
        testing::units::lacks_sandbox(&run, workshop::PROGRAM_USER).unwrap_or_else(Some)
    }))
}

/// [`no_sandbox`], for a test that asks at the annexes' port too. It has to ask from
/// an address that can be the bridge's, so not from loopback, and at port 80 of that
/// address the workshop asks Obeya, where a server of this machine may be.
pub fn no_sandbox_or_address() -> bool {
    static LACKS: OnceLock<Option<String>> = OnceLock::new();
    let lacks = LACKS.get_or_init(|| {
        let Some(ip) = testing::units::address() else {
            return Some("it has no address but loopback for the annexes' port".to_owned());
        };
        let at = SocketAddr::from((ip, 80));
        TcpStream::connect_timeout(&at, Duration::from_secs(2))
            .is_ok()
            .then(|| format!("a server answers at {at}, where the workshop would ask Obeya"))
    });
    no_sandbox() || not_run(lacks)
}

/// Says that a test is not run where this machine `lacks` something.
fn not_run(lacks: &Option<String>) -> bool {
    let Some(why) = lacks else { return false };
    assert!(
        std::env::var("MW_REQUIRE_SANDBOX").as_deref() != Ok("1"),
        "MW_REQUIRE_SANDBOX=1 and this machine cannot start the workshop as a host does: {why}"
    );
    let test = std::thread::current();
    let _ = writeln!(
        std::io::stderr().lock(),
        "\n*** SKIPPED: {}: this machine cannot start the workshop as a host does: {why} ***\n",
        test.name().unwrap_or("a test")
    );
    true
}

/// `industry-workshop` as the agent's unit starts it in a container whose
/// fence is loaded: the processes of others are hidden from it, as
/// `ProtectProc=invisible` makes them; it and all it starts can gain no
/// privilege, as `NoNewPrivileges=yes` makes it, can make no user namespace, as
/// `RestrictNamespaces=yes` makes it, and a packet it sends to an address is
/// refused with EPERM, as the packet filter refuses it. The agent's verb asks
/// all four of its own process and starts no pi without them.
pub fn workshop_fenced(home: &Path) -> Command {
    workshop_answered(home, &[("sendto", Errno::EPERM as i32)])
}

/// The same with no fence around its network.
pub fn workshop_unfenced(home: &Path) -> Command {
    workshop_answered(home, &[])
}

/// `industry-workshop` that can gain no privilege, where each call of
/// `answers` ([`testing::calls_answered`]) is answered with its errno, and 0 is the
/// answer that it was done. A user namespace is refused and the first process
/// hidden unless `answers` says otherwise: of two answers to one call the last
/// counts, so this holds in a container whose own filter refuses namespaces too.
pub fn workshop_answered(home: &Path, answers: &[(&str, i32)]) -> Command {
    let hidden = [("openat", Errno::ENOENT as i32)];
    let all: Vec<_> = hidden.iter().chain(answers).copied().collect();
    workshop_seeing(home, &all)
}

/// The same with this machine's `/proc` as it is, where the first process is
/// there, whose ever it is: what the agent looks at has no other place to be given.
pub fn workshop_seeing(home: &Path, answers: &[(&str, i32)]) -> Command {
    let refused = [("unshare", Errno::EPERM as i32)];
    let all: Vec<_> = refused.iter().chain(answers).copied().collect();
    let words = testing::calls_answered(&all);
    let mut c = Command::new(&words[0]);
    c.args(&words[1..]);
    c.arg(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}
