//! Who may ask: the one user the socket is for, by the peer's uid as the
//! kernel gives it (`SO_PEERCRED`), looked at before a byte is read.

use std::io;
use std::os::unix::net;
use std::time::Duration;

use axum::serve::Listener;
use tokio::net::{UnixListener, UnixStream};

/// How long a failed accept waits before the next: a process with no
/// descriptor left would else spin.
pub(super) const PAUSE: Duration = Duration::from_secs(1);

/// The socket, letting in the peers of one uid alone. Root is no exception.
pub(super) struct Vetted {
    listener: UnixListener,
    uid: u32,
    /// What the log calls the socket.
    called: &'static str,
    /// The uid refused last, so one that keeps asking is logged once.
    refused: Option<u32>,
}

impl Vetted {
    pub(super) fn new(
        listener: net::UnixListener,
        uid: u32,
        called: &'static str,
    ) -> io::Result<Vetted> {
        listener.set_nonblocking(true)?;
        Ok(Vetted {
            listener: UnixListener::from_std(listener)?,
            uid,
            called,
            refused: None,
        })
    }

    /// Whether a peer of the uid the kernel gave is let in. One it does not
    /// name is not.
    fn admits(&mut self, peer: io::Result<u32>) -> bool {
        let called = self.called;
        let uid = match peer {
            Ok(uid) => uid,
            Err(e) => {
                eprintln!("industry-workshop: {called}: a peer with no name: {e}");
                return false;
            }
        };
        if uid != self.uid && self.refused.replace(uid) != Some(uid) {
            eprintln!(
                "industry-workshop: {called}: refused uid {uid}: only {} may ask",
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
                    eprintln!("industry-workshop: {}: accept: {e}", self.called);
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
        let listener = net::UnixListener::bind(dir.path().join("ui.sock")).unwrap();
        let mut vetted = Vetted::new(listener, 990, "the socket").unwrap();
        assert!(vetted.admits(Ok(990)));
        for uid in [0, 989, 991, u32::MAX] {
            assert!(!vetted.admits(Ok(uid)), "uid {uid}");
        }
        assert!(!vetted.admits(Err(io::ErrorKind::Other.into())), "no name");
        assert!(vetted.admits(Ok(990)), "after the refusals");
    }
}
