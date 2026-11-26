//! `industry-millwright` run with no GitHub to reach: a `gh` on its PATH
//! that gives a token, and an API root on this machine where nothing
//! listens. A verb that reads GitHub then exits 2 having written nothing;
//! one that stops before any read exits as it always would.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

use testing::TestDir;

/// A port nothing listens on.
pub const NOWHERE: &str = "http://127.0.0.1:9";

/// A scratch directory with the `gh` in it.
pub fn dir(name: &str) -> TestDir {
    crate::github_reach::dir(name)
}

/// The binary, with the `gh` of `dir` first on its PATH and [`NOWHERE`]
/// for GitHub.
pub fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
    cmd.env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env(millwright::API_SETTING, NOWHERE);
    cmd
}

/// An API root on this machine that answers nothing and counts who came:
/// a verb that stops before any read leaves it unasked. Each connection is
/// closed at once, so a verb that does read fails at once instead of
/// waiting.
pub struct Watched {
    addr: SocketAddr,
    came: Receiver<SocketAddr>,
}

impl Watched {
    pub fn bind() -> Watched {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, came) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((stream, peer)) = listener.accept() {
                drop(stream);
                if tx.send(peer).is_err() {
                    return;
                }
            }
        });
        Watched { addr, came }
    }

    /// [`command`], with this root for GitHub.
    pub fn command(&self, dir: &Path) -> Command {
        let mut cmd = command(dir);
        cmd.env(millwright::API_SETTING, format!("http://{}", self.addr));
        cmd
    }

    /// How many connections the root took, once the verbs are done. The
    /// test's own connection comes last: the listener takes them in order,
    /// so every one before it is counted.
    pub fn asked(&self) -> usize {
        let marker = TcpStream::connect(self.addr).unwrap().local_addr().unwrap();
        self.came.iter().take_while(|peer| *peer != marker).count()
    }
}
