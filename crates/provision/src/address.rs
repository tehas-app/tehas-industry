//! The one address of a machine on the bridge, held: the host gives it to that
//! machine alone, and lets it send from no other. So what a machine's address
//! says can be gone by, as the read interface's forwarder does.

use std::net::Ipv4Addr;

use crate::create::{ASK_BOUND, ISOLATED, Runner};
use crate::machines::{GuestCommand, Machines, Nic, Run, Target, Who};

/// Holds the machine `on` to the address that it has now, and gives it. One that
/// is held already stays so. The addresses that the settings give by themselves
/// are for others.
///
/// The machine is asked for its address, since the host's list of leases does
/// not name one that a person fixed inside. What it says is taken only where it
/// says one on the bridge. One that another machine is held to is refused by
/// Incus, so the workshop is held to its own before any factory is.
pub fn hold<R: Runner>(runner: &R, on: &Target, bridge: Ipv4Addr) -> Result<Ipv4Addr, String> {
    let machines = runner.machines();
    let name = on.name();
    let not_held = |why: String| format!("{name} is not held to one address: {why}");
    let nic = machines.nic(on).map_err(|e| not_held(e.to_string()))?;
    let nic = nic.unwrap_or_default();
    if let (Some(at), true) = (nic.ipv4, nic.ipv4_filtered) {
        return Ok(at);
    }
    let at = match nic.ipv4 {
        Some(at) => at,
        None => asked(&machines, on, bridge).map_err(not_held)?,
    };
    if settings::bridge::is_fixed(bridge, at) {
        return Err(not_held(format!(
            "it has {at}, which the settings give to another. Restart its container for a new one"
        )));
    }
    let want = Nic {
        ipv4: Some(at),
        ipv4_filtered: true,
        ..ISOLATED
    };
    machines
        .set_nic(on, &want)
        .map_err(|e| not_held(e.to_string()))?;
    Ok(at)
}

fn asked(machines: &impl Machines, on: &Target, bridge: Ipv4Addr) -> Result<Ipv4Addr, String> {
    let cmd = GuestCommand::new("hostname", &["-I"]).map_err(|e| e.to_string())?;
    let ran = machines.exec(on, &Run::new(Who::Root, cmd, ASK_BOUND));
    let ran = ran.map_err(|e| e.to_string())?;
    if !ran.ended.ok() {
        return Err(ran.failure());
    }
    let network = |at: Ipv4Addr| u32::from(at) >> (32 - settings::bridge::PREFIX);
    let said = String::from_utf8_lossy(&ran.stdout);
    let all = said.split_whitespace().filter_map(|at| at.parse().ok());
    let mut ours = all.filter(|at| network(*at) == network(bridge));
    match (ours.next(), ours.next()) {
        (Some(at), None) => Ok(at),
        (None, _) => Err("it has none on the bridge".to_owned()),
        (Some(_), Some(_)) => Err("it has several on the bridge".to_owned()),
    }
}
