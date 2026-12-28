//! The factories' bridge on the host and the fixed addresses on it. `init`
//! makes the bridge at `[gateway] listen`; Obeya runs at an address fixed
//! by the settings, so Caddy can be told of it before its container
//! exists.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::Settings;
use crate::view::annex::SLOTS;

/// The bridge's prefix. Its address is `[gateway] listen`'s.
pub const PREFIX: u8 = 24;

/// The header in which the host's Caddy, on the bridge's address, names to
/// whoever answers people, the workshop or the Interface's program, the address
/// a request came from. Caddy sets it on every request it sends there, so no
/// value a caller wrote gets through, and it is read from the bridge's address
/// and beside [`CALLER_WORD`]'s word alone.
pub const CALLER_HEADER: &str = "x-industry-caller";

/// The header beside it with the word by which they know their Caddy from any
/// other connection that comes from the bridge's address. The program has the
/// word from the workshop, in `hello`. The file of the workshop's secrets that
/// holds the word has this name too.
///
/// The word says that Caddy took the request in: that Caddy wrote the
/// address, which helps to COUNT, and that the `Host` is a whole name of
/// Caddy's list, by which a site's name is taken. It never says who a person
/// is, and no right may rest on it.
pub const CALLER_WORD: &str = "x-industry-caller-word";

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

/// Obeya's address on the bridge: the third of `fixed_addresses`, never the
/// bridge's. Fixed by the settings, so `init` names it to Caddy before its
/// container exists, and `annex apply` pins it on the container's network
/// device. Caddy lets this one address reach the workshop's
/// `/annex/obeya/*`, and shuts every other site to it. The 16 addresses
/// below it, the bridge's own left out, are the slots' of the annexes the
/// settings register (#3224; service-containers' `names`).
pub fn obeya_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[2]
}

/// Whether `at` is one of the addresses that the settings give by themselves,
/// used or not: no other machine is to be held to it.
pub fn is_fixed(bridge: Ipv4Addr, at: Ipv4Addr) -> bool {
    // One more, since the bridge's own is left out of the slots.
    let lowest = u32::from(obeya_address(bridge)) - u32::from(SLOTS) - 1;
    let host = u32::MAX >> PREFIX;
    let last = u32::from(bridge) | host;
    at == bridge || (lowest..=last).contains(&u32::from(at))
}

/// Where the workshop asks Obeya for its bridge fragments: Caddy on the
/// bridge's own address, port 80, which sends `[annex.obeya] url`'s name on to
/// Obeya. The workshop runs in a port-isolated container, as Obeya does, and
/// isolated ports on the bridge cannot reach each other, so Obeya's own
/// address is out of its reach. Asked here, Obeya's key stays on the host's
/// bridge. An error where there is no `[annex.obeya]` or no IPv4 bridge.
pub fn obeya_door(s: &Settings) -> Result<SocketAddr, String> {
    if !s.obeya_on() {
        return Err(format!(
            "industry.toml has no {}",
            crate::view::annex::section(crate::view::annex::NAME, None)
        ));
    }
    let (b, _) = bridge(s)?;
    Ok(SocketAddr::new(IpAddr::V4(b), CADDY_PORT))
}

/// The port Caddy serves the sites on, on the bridge's address.
pub(crate) const CADDY_PORT: u16 = 80;

/// The port of the workshop's container where the annexes and the senders are
/// answered, once the Interface's program has `[workshop] listen`
/// (`inside/door.rs` of the workshop). It is below 1024.
pub const ANNEXES_PORT: u16 = 811;
const _: () = assert!(ANNEXES_PORT < 1024);

/// The top addresses of the bridge's prefix, below its broadcast, leaving out
/// the bridge's own: the 1.x concierge's, the 2.0 ticket wizard's, then
/// Obeya's. The first two stay held, so Obeya's does not move and no new
/// container takes the address a 1.x concierge or a 2.0 wizard had.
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
