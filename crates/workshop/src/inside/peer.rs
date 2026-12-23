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

    /// Whether `stream` is of the uid let in. A peer the kernel does not
    /// name is not.
    fn admits(&mut self, stream: &UnixStream) -> bool {
        let uid = match stream.peer_cred() {
            Ok(peer) => peer.uid(),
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
                    if self.admits(&stream) {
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
