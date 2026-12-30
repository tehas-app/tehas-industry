//! A port of this machine that a test keeps for the program it starts.

use std::io;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::os::fd::AsFd as _;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::net::{TcpListener, TcpSocket};

/// A port of 127.0.0.1 held for a program under test, which is told its number
/// and listens there itself. While this lives the port is given to nobody else
/// who asks for any free one, and nothing answers on it but that program, which
/// may stop and listen again.
///
/// The hold is a socket that is bound and does not listen, with `SO_REUSEADDR`.
/// Linux lets another socket with that option listen beside it, and gives such
/// a port to no bind to port 0 and to no outgoing connection. The listeners of
/// `std` and of tokio set the option.
#[derive(Debug)]
pub struct Port {
    at: SocketAddr,
    _held: TcpSocket,
}

impl Port {
    pub fn hold() -> Port {
        Port::hold_at(Ipv4Addr::LOCALHOST)
    }

    /// The same of another address, `ip`, which is this machine's.
    pub fn hold_at(ip: Ipv4Addr) -> Port {
        let hold = || {
            let held = TcpSocket::new_v4()?;
            held.set_reuseaddr(true)?;
            held.bind(SocketAddr::from((ip, 0)))?;
            Ok::<_, std::io::Error>((held.local_addr()?, held))
        };
        let (at, held) = hold().expect("a port of this machine");
        Port { at, _held: held }
    }

    /// Where the program is to listen.
    pub fn at(&self) -> SocketAddr {
        self.at
    }

    pub fn number(&self) -> u16 {
        self.at.port()
    }
}

/// The port of a stand-in for a server that stops and starts again. It is this one's for
/// as long as it lives, also while it is shut: a connection is refused then, and nobody
/// else can take the port in between.
///
/// It is one socket, which listens or does not. It has `SO_REUSEADDR` only while it
/// listens: so no other is ever bound beside it, and connections that are still being
/// closed do not keep it from listening again.
#[derive(Debug)]
pub struct Door {
    at: SocketAddr,
    socket: TcpStream,
    is_open: AtomicBool,
}

impl Door {
    /// Err where `at` is another's.
    pub fn hold(at: SocketAddr) -> io::Result<Door> {
        let held = TcpSocket::new_v4()?;
        held.bind(at)?;
        let socket = TcpStream::from(held.as_fd().try_clone_to_owned()?);
        let is_open = AtomicBool::new(false);
        Ok(Door {
            at,
            socket,
            is_open,
        })
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    /// It takes connections from now on. Called in a runtime.
    pub fn opens(&self) -> io::Result<TcpListener> {
        let socket = self.may_be_shared(true)?;
        let listener = socket.listen(128)?;
        self.is_open.store(true, Ordering::SeqCst);
        Ok(listener)
    }

    /// It refuses each connection when this returns, whoever has its listener still.
    pub fn shuts(&self) {
        // A shutdown of one that does not listen would stay with it when it listens again.
        if self.is_open.swap(false, Ordering::SeqCst) {
            self.may_be_shared(false).expect("a socket of this process");
            self.socket.shutdown(Shutdown::Both).expect("it listens");
        }
    }

    fn may_be_shared(&self, is_so: bool) -> io::Result<TcpSocket> {
        let socket = TcpSocket::from_std_stream(self.socket.try_clone()?);
        socket.set_reuseaddr(is_so)?;
        Ok(socket)
    }
}
