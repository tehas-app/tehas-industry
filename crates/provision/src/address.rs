//! The one address of a machine on the bridge, held: the host gives it to that
//! machine alone, and lets it send from no other. So what a machine's address
//! says can be gone by, as the read interface's forwarder does.
//!
//! No machine gets another address by this, and one that is refused stays as it
//! was. All the same it changes the network device of a machine that runs, so it
//! is for one that nobody works on: a factory that is drained or new.

use std::net::Ipv4Addr;

use crate::create::{ASK_BOUND, ISOLATED, Runner};
use crate::machines::{Ended, Fault, Got, GuestCommand, Machines, Nic, Run, Service, Target, Who};

/// The address that the machine `on` is held to, or none.
pub fn held(machines: &impl Machines, on: &Target) -> Got<Option<Ipv4Addr>> {
    let nic = machines.nic(on)?;
    Ok(nic.filter(|nic| nic.ipv4_filtered).and_then(|nic| nic.ipv4))
}

/// Holds the machine `on` to the address that it has now, and gives it. One that
/// is held already stays so. The addresses that the settings give by themselves
/// are for others.
///
/// The machine is asked for its address, since the host's list does not name one
/// that a person fixed inside. Its word alone is not taken: it may name the
/// address of another machine, which would lose it. So the host's own list must
/// have that address for no other ([`Machines::leases`]), and no factory is held
/// before the workshop is, whose address may be in no list. `anew` is how a
/// person has the machine start again for another address, in the words of a
/// command.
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
    if let Some(whose) = anothers(&machines, on, bridge, at).map_err(not_held)? {
        return Err(not_held(format!(
            "it says that it has {at}, which is {whose}. For another address: {anew}"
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

/// Whose `at` is, where it is not free for the machine `on`. An error where that
/// is not known.
fn anothers(
    machines: &impl Machines,
    on: &Target,
    bridge: Ipv4Addr,
    at: Ipv4Addr,
) -> Result<Option<String>, String> {
    if at == bridge {
        return Ok(Some("the bridge's own".to_owned()));
    }
    if at == settings::bridge::obeya_address(bridge) {
        return Ok(Some("Obeya's by the settings".to_owned()));
    }
    if settings::bridge::is_fixed(bridge, at) {
        return Ok(Some("kept for the annexes by the settings".to_owned()));
    }
    let workshop = Target::Service(Service::Workshop);
    if *on != workshop && machines.exists(&workshop).map_err(|e| e.to_string())? {
        let its = held(machines, &workshop).map_err(|e| e.to_string())?;
        if its.is_none() {
            return Err(
                "the workshop is not held to its own yet, so this one could take it: sudo \
                 industry workshop create, then this again"
                    .to_owned(),
            );
        }
    }
    let leases = machines.leases().map_err(|e| {
        format!("the host does not say which addresses it gave to other machines: {e}")
    })?;
    let mut others = leases
        .iter()
        .filter(|lease| lease.at == at && lease.machine != on.name());
    Ok(others.next().map(|other| {
        // A name of the host's own list, and still no line of ours.
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
        match other.machine.chars().all(is_plain) && !other.machine.is_empty() {
            true => format!("that of the machine {}", other.machine),
            false => "that of another machine".to_owned(),
        }
    }))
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
        // Its own words stay out of a line of ours.
        false => Err(match ran.ended {
            Ended::Exit(status) => format!("its answer ended with {status}"),
            _ => "it gave no answer in time".to_owned(),
        }),
    }
}
