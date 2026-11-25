//! The factories' bridge on the host and the fixed addresses on it. `init`
//! makes the bridge at `[gateway] listen`; the concierge, the wizard and
//! Obeya each run at an address fixed by the settings, so Caddy can be told
//! of them before their containers exist.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::Settings;

/// The bridge's prefix. Its address is `[gateway] listen`'s.
pub const PREFIX: u8 = 24;

/// The bridge's address: `[gateway] listen`, which must be IPv4.
pub fn bridge(s: &Settings) -> Result<(Ipv4Addr, u8), String> {
    bridge_at(s.gateway.as_ref().map(|g| g.listen))
}

/// [`bridge`] at `[gateway] listen`, `listen`, for a view that keeps it.
pub(crate) fn bridge_at(listen: Option<SocketAddr>) -> Result<(Ipv4Addr, u8), String> {
    let listen = listen.ok_or(
        "industry.toml has no [gateway]; init puts the factories' bridge at its listen address",
    )?;
    match listen.ip() {
        IpAddr::V4(ip) => Ok((ip, PREFIX)),
        IpAddr::V6(_) => Err("[gateway] listen must be an IPv4 address: the bridge's".to_owned()),
    }
}

/// The concierge's address on the bridge: the last one of the prefix, or the
/// one before it if the bridge has that. Fixed by the settings, so `init`
/// names it to Caddy before its container exists, and `concierge create` pins
/// it on the container's network device.
pub fn concierge_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[0]
}

/// The wizard's address on the bridge: the one below the concierge's, never
/// the bridge's. Fixed as the concierge's is, and for the same reason: Caddy
/// lets this one address reach the workshop's `/wizard/*`, and shuts every other
/// site to it.
pub fn wizard_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[1]
}

/// Obeya's address on the bridge: the one below the wizard's, never the
/// bridge's. Fixed as the wizard's is: Caddy lets this one address reach the
/// workshop's `/obeya/*`, and shuts every other site to it.
pub fn obeya_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[2]
}

/// Where the workshop asks Obeya for its bridge fragments: Caddy on the
/// bridge's own address, port 80, which sends `[obeya] url`'s name on to
/// Obeya. The workshop runs in a port-isolated container, as Obeya does, and
/// isolated ports on the bridge cannot reach each other, so Obeya's own
/// address is out of its reach. Asked here, Obeya's key stays on the host's
/// bridge. An error where there is no `[obeya]` or no IPv4 bridge.
pub fn obeya_door(s: &Settings) -> Result<SocketAddr, String> {
    if !s.obeya_on() {
        return Err("industry.toml has no [obeya]".to_owned());
    }
    let (b, _) = bridge(s)?;
    Ok(SocketAddr::new(IpAddr::V4(b), CADDY_PORT))
}

/// The port Caddy serves the sites on, on the bridge's address.
pub(crate) const CADDY_PORT: u16 = 80;

/// The top addresses of the bridge's prefix, below its broadcast, leaving out
/// the bridge's own: the concierge's, the wizard's, then Obeya's.
fn fixed_addresses(bridge: Ipv4Addr) -> [Ipv4Addr; 3] {
    let host = u32::MAX >> PREFIX;
    let top = (u32::from(bridge) | host) - 1;
    let mut free = (top - 3..=top).rev().filter(|a| *a != u32::from(bridge));
    let first = free.next().unwrap_or(top);
    let second = free.next().unwrap_or(top - 1);
    let third = free.next().unwrap_or(top - 2);
    [
        Ipv4Addr::from(first),
        Ipv4Addr::from(second),
        Ipv4Addr::from(third),
    ]
}
