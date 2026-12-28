//! The one address of a machine on the bridge, held: the host gives it to that
//! machine alone, and lets it send from no other. So what a machine's address
//! says can be gone by, as the read interface's forwarder does.
//!
//! No machine gets another address by this, and one that is refused stays as it
//! was. All the same it changes the network device of a machine that runs, so it
//! is for one that nobody works on: a factory that is drained or new.

use std::net::Ipv4Addr;

use crate::create::{ASK_BOUND, ISOLATED, Runner};
use crate::machines::{Fault, Got, GuestCommand, Machines, Nic, Run, Target, Who};

/// The address that the machine `on` is held to, or none.
pub fn held(machines: &impl Machines, on: &Target) -> Got<Option<Ipv4Addr>> {
    let nic = machines.nic(on)?;
    Ok(nic.filter(|nic| nic.ipv4_filtered).and_then(|nic| nic.ipv4))
}

/// Holds the machine `on` to the address that it has now, and gives it. One that
/// is held already stays so. The addresses that the settings give by themselves
/// are for others.
///
/// The machine is asked for its address, since the host's list of leases does
/// not name one that a person fixed inside. What it says is taken only where it
/// says one on the bridge. Incus refuses one that another machine is held to, so
/// the workshop is held to its own before any factory is. `anew` is how a person
/// has the machine start again for another address, in the words of a command.
pub fn hold<R: Runner>(
    runner: &R,
    on: &Target,
    bridge: Ipv4Addr,
    anew: &str,
) -> Result<Ipv4Addr, String> {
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
            "it has {at}, which the settings give to another. For another address: {anew}"
        )));
    }
    let want = Nic {
        ipv4: Some(at),
        ipv4_filtered: true,
        ..ISOLATED
    };
    machines.set_nic(on, &want).map_err(|e| {
        not_held(match e {
            Fault::NoAnswer { .. } | Fault::Lost { .. } => {
                format!("the host gave no answer, so it may be by now: {e}. Run this again")
            }
            _ => format!(
                "the host refused {at}, and the machine stays as it was: {e}. If another machine \
                 is held to that address, this one needs another: {anew}"
            ),
        })
    })?;
    Ok(at)
}

/// The one address on the bridge that the machine `on` says it has.
fn asked(machines: &impl Machines, on: &Target, bridge: Ipv4Addr) -> Result<Ipv4Addr, String> {
    let said = addresses(machines, on)?;
    let said = String::from_utf8(said).map_err(|_| "its answer is no text")?;
    let network = |at: Ipv4Addr| u32::from(at) >> (32 - settings::bridge::PREFIX);
    let all = said.split_whitespace().filter_map(|at| at.parse().ok());
    let mut ours = all.filter(|at| network(*at) == network(bridge));
    match (ours.next(), ours.next()) {
        (Some(at), None) => Ok(at),
        (None, _) => Err("it has none on the bridge".to_owned()),
        (Some(_), Some(_)) => Err("it has several on the bridge".to_owned()),
    }
}

/// What the machine answers of all its addresses, with spaces between them.
fn addresses(machines: &impl Machines, on: &Target) -> Result<Vec<u8>, String> {
    let cmd = GuestCommand::new("hostname", &["-I"]).map_err(|e| e.to_string())?;
    let ran = machines.exec(on, &Run::new(Who::Root, cmd, ASK_BOUND));
    let ran = ran.map_err(|e| e.to_string())?;
    match ran.ended.ok() {
        true => Ok(ran.stdout),
        false => Err(ran.failure()),
    }
}
