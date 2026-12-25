//! Whose sign-ins count together: a person's address.

use std::net::{IpAddr, Ipv6Addr};

/// The address a sign-in counts under. An IPv6 one is its /64, which one
/// connection to the network holds whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Caller(IpAddr);

impl From<IpAddr> for Caller {
    fn from(ip: IpAddr) -> Caller {
        Caller(match ip.to_canonical() {
            IpAddr::V6(v6) => {
                let [a, b, c, d, ..] = v6.segments();
                IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
            }
            v4 => v4,
        })
    }
}
