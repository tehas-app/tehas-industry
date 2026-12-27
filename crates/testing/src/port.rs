//! A port of this machine that a test keeps for the program it starts.

use std::net::{Ipv4Addr, SocketAddr};

use tokio::net::TcpSocket;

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
