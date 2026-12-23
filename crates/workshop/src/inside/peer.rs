//! Who may ask: the one user the socket is for, by the peer's uid as the
//! kernel gives it (`SO_PEERCRED`), looked at before a byte is read.

use std::io;
use std::time::Duration;

use axum::serve::Listener;
use tokio::net::{UnixListener, UnixStream};

use super::ProgramSocket;

/// How long a failed accept waits before the next: a process with no
/// descriptor left would else spin.
const PAUSE: Duration = Duration::from_secs(1);

/// The socket, letting in the peers of one uid alone. Root is no exception.
pub(super) struct Vetted {
    listener: UnixListener,
    uid: u32,
    /// The uid refused last, so one that keeps asking is logged once.
    refused: Option<u32>,
}

impl Vetted {
    pub(super) fn new(socket: ProgramSocket) -> io::Result<Vetted> {
        socket.listener.set_nonblocking(true)?;
        Ok(Vetted {
            listener: UnixListener::from_std(socket.listener)?,
            uid: socket.uid,
            refused: None,
        })
    }

    /// Whether a peer of the uid the kernel gave is let in. One it does not
    /// name is not.
    fn admits(&mut self, peer: io::Result<u32>) -> bool {
        let uid = match peer {
            Ok(uid) => uid,
            Err(e) => {
                eprintln!("industry-workshop: the program's socket: a peer with no name: {e}");
                return false;
            }
        };
        if uid != self.uid && self.refused.replace(uid) != Some(uid) {
            eprintln!(
                "industry-workshop: the program's socket: refused uid {uid}: only {} may ask",
                self.uid
            );
        }
        uid == self.uid
    }
}

impl Listener for Vetted {
    type Io = UnixStream;
    type Addr = ();

    async fn accept(&mut self) -> (UnixStream, ()) {
        loop {
            match self.listener.accept().await {
                Ok((stream, _)) => {
                    // One refused is dropped unread, which closes it.
                    if self.admits(stream.peer_cred().map(|peer| peer.uid())) {
                        return (stream, ());
                    }
                }
                Err(e) => {
                    eprintln!("industry-workshop: the program's socket: accept: {e}");
                    tokio::time::sleep(PAUSE).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule alone: a test has one uid, so no peer here is another.
    #[tokio::test]
    async fn one_uid_is_let_in_and_neither_root_nor_a_peer_with_no_name() {
        let dir = testing::TestDir::new("inside-peer");
        let listener = std::os::unix::net::UnixListener::bind(dir.path().join("ui.sock")).unwrap();
        let mut vetted = Vetted::new(ProgramSocket { listener, uid: 990 }).unwrap();
        assert!(vetted.admits(Ok(990)));
        for uid in [0, 989, 991, u32::MAX] {
            assert!(!vetted.admits(Ok(uid)), "uid {uid}");
        }
        assert!(!vetted.admits(Err(io::ErrorKind::Other.into())), "no name");
        assert!(vetted.admits(Ok(990)), "after the refusals");
    }
}
