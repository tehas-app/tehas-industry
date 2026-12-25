//! `industry-workshop fence`: whether the container's network fence holds for
//! the user who asks (`industry-fence.service`, `/etc/industry-fence.nft`).
//!
//! It asks the fence itself. A packet that the filter refuses is refused to
//! the program that sends it, so one is sent where nobody is meant to hear
//! it: to an address outside, and to a port the fence opens to nobody at an
//! address where it opens another. What a unit or a file says proves nothing.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs as _, UdpSocket};

/// What a person reads where the fence is not there, in the chat too.
pub const MISSING: &str = "Not started: the workshop's network fence is not there. On the \
                           workshop's host, run: sudo industry workshop create";

/// The discard port, which the fence opens at no address.
const NOBODY: u16 = 9;
/// Addresses of documentation: nobody has them (RFC 5737, RFC 3849).
const OUTSIDE: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 1);
const OUTSIDE_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);

/// `--refused ADDRESS`, and nothing else.
pub fn parse(rest: &[String]) -> Result<IpAddr, String> {
    match rest {
        [flag, at] if flag == "--refused" => address(at),
        _ => Err("fence needs --refused and an address".into()),
    }
}

pub fn address(at: &str) -> Result<IpAddr, String> {
    at.parse()
        .map_err(|_| format!("--refused {at:?} is not an address"))
}

/// Why nothing starts: the fence is not there, or it could not be asked.
#[derive(Debug, PartialEq, Eq)]
pub enum Shut {
    Open(String),
    NotAsked(String),
}

impl Shut {
    /// What a person reads, in the chat too.
    pub fn why(&self) -> &str {
        let (Shut::Open(why) | Shut::NotAsked(why)) = self;
        why
    }
}

/// Ok where the fence refuses this user's packets to the outside and to
/// `refused`.
pub fn holds(refused: IpAddr) -> Result<(), Shut> {
    asked(refused, sent)
}

fn asked(refused: IpAddr, sent: impl Fn(IpAddr) -> std::io::Result<Sent>) -> Result<(), Shut> {
    let open = |at: IpAddr| Shut::Open(format!("{MISSING} (a packet to {at} is not refused)"));
    for at in [OUTSIDE.into(), refused] {
        match sent(at) {
            Ok(Sent::Refused) => {}
            Ok(Sent::Left) => return Err(open(at)),
            Err(e) => {
                return Err(Shut::NotAsked(format!(
                    "Not started: the workshop's container has no network, so its network fence \
                     cannot be asked. On the workshop's host, look at the container workshop (a \
                     packet to {at}: {e})"
                )));
            }
        }
    }
    // Without a way out over IPv6 the send fails with another error, and
    // reaches nobody either.
    match sent(OUTSIDE_V6.into()) {
        Ok(Sent::Left) => Err(open(OUTSIDE_V6.into())),
        _ => Ok(()),
    }
}

/// What became of a packet: any other end says nothing of a fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    Refused,
    Left,
}

fn sent(to: IpAddr) -> std::io::Result<Sent> {
    let any: IpAddr = match to {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    // An EPERM of the socket itself is not the filter's.
    let socket = UdpSocket::bind((any, 0))?;
    became(socket.send_to(&[], (to, NOBODY)))
}

/// The filter answers a send it drops or rejects with EPERM. Every other
/// error, no route among them, says nothing of a fence.
fn became(sent: std::io::Result<usize>) -> std::io::Result<Sent> {
    match sent {
        Ok(_) => Ok(Sent::Left),
        Err(e) if e.raw_os_error() == Some(nix::errno::Errno::EPERM as i32) => Ok(Sent::Refused),
        Err(e) => Err(e),
    }
}

/// Why pi would not read the factory's records at `url`, where it would not:
/// they are not at the host's front, on `refused`.
pub fn records_shut(url: &str, refused: IpAddr) -> Option<String> {
    let find = |host: &str| {
        let found = (host, 0).to_socket_addrs().into_iter().flatten();
        found.map(|a| a.ip()).collect()
    };
    let why = port_site::name_at_the_front(url, refused, find).err()?;
    Some(format!(
        "This session does not read the factory's records: {why}. On the workshop's host, sudo \
         industry doctor names the setting."
    ))
}

/// The verb: 0 where the fence holds, 78 where it does not, and 75 where it
/// could not be asked.
pub fn command(refused: IpAddr) -> u8 {
    let Err(shut) = holds(refused) else {
        return 0;
    };
    eprintln!("industry-workshop: fence: {}", shut.why());
    match shut {
        Shut::Open(_) => 78,
        Shut::NotAsked(_) => 75,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nix::errno::Errno;

    const BRIDGE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

    fn failed<T>(e: Errno) -> std::io::Result<T> {
        Err(std::io::Error::from_raw_os_error(e as i32))
    }

    #[test]
    fn only_the_filters_own_error_is_a_refusal() {
        assert_eq!(became(failed(Errno::EPERM)).unwrap(), Sent::Refused);
        assert_eq!(became(Ok(0)).unwrap(), Sent::Left);
        for e in [Errno::ENETUNREACH, Errno::EACCES, Errno::ECONNREFUSED] {
            assert!(became(failed(e)).is_err(), "{e}");
        }
    }

    /// The fence holds only where each packet is refused: to the outside, to
    /// the bridge, and over IPv6 wherever that has a way out.
    #[test]
    fn a_packet_that_leaves_to_any_of_the_three_is_an_open_fence() {
        assert_eq!(asked(BRIDGE, |_| Ok(Sent::Refused)), Ok(()));
        for open in [OUTSIDE.into(), BRIDGE, OUTSIDE_V6.into()] {
            let left = |at: IpAddr| {
                let to_it = at == open;
                Ok(if to_it { Sent::Left } else { Sent::Refused })
            };
            let Err(Shut::Open(why)) = asked(BRIDGE, left) else {
                panic!("{open}: the fence holds");
            };
            assert!(why.starts_with(MISSING) && why.contains(&open.to_string()));
        }
    }

    /// No route is no fence that is missing, and nothing starts either. IPv6
    /// alone may have none. A socket that cannot be made asks nothing, with
    /// whatever error.
    #[test]
    fn without_a_network_the_fence_is_not_asked() {
        for cut in [OUTSIDE.into(), BRIDGE] {
            for e in [Errno::ENETUNREACH, Errno::EPERM] {
                let sent = |at: IpAddr| match at == cut {
                    true => failed(e),
                    false => Ok(Sent::Refused),
                };
                let Err(Shut::NotAsked(why)) = asked(BRIDGE, sent) else {
                    panic!("{cut}: the fence was asked");
                };
                assert!(why.contains("has no network"), "{why}");
            }
        }
        let sent = |at: IpAddr| match at {
            IpAddr::V6(_) => failed(Errno::ENETUNREACH),
            IpAddr::V4(_) => Ok(Sent::Refused),
        };
        assert_eq!(asked(BRIDGE, sent), Ok(()));
    }
}
