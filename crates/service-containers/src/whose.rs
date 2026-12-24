//! Whose machine it is: before an annex's apply changes, starts or fills the
//! container of its name, that container carries the annex's mark, and no
//! other machine has the address its slot stands for (#3224). The container
//! gets the annex's key and secrets, and the proxy trusts the address.

use std::net::Ipv4Addr;

use provision::create::Runner;
use provision::{MachineName, MachineState, Machines, Note, Service, Target};
use settings::Settings;
use settings::view::annex::Spec;

use crate::service;

/// Why the machine of `spec`'s name may not be touched as its annex's
/// container; None when it may, or is not there. Obeya's is asked nothing: no
/// factory can have its name, and those that run have no mark.
pub fn not_its_own<R: Runner>(r: &R, spec: &Spec) -> Result<Option<String>, String> {
    let Some(own @ Service::Annex(_)) = Service::annex(spec) else {
        return Ok(None);
    };
    let name = own.name();
    let of = |f: provision::Fault| format!("whose machine {name} is: {f}");
    if r.machines().exists(&Target::Service(own)).map_err(of)? {
        let m = MachineName::new(name).map_err(|e| e.to_string())?;
        if r.machines().note(&m, Note::Annex).map_err(of)?.as_deref() != Some(name) {
            return Ok(Some(format!(
                "the machine {name} is there already, and industry did not make it for annex \
                 {name}: a factory of that name may have left it. Nothing on it was changed. \
                 Look at what it holds; when nobody needs it, delete it with incus delete \
                 --force {name} and run this again"
            )));
        }
    }
    Ok(None)
}

/// Why an apply may not give `spec`'s annex `address`: the machine that has
/// it, by name, and how it lets go of it. None when no machine industry knows
/// answers that it has it, and for Obeya. An address another machine keeps is
/// then refused after the launch, as the container is not found at it.
pub fn held<R: Runner>(r: &R, s: &Settings, spec: &Spec, address: Ipv4Addr) -> Option<String> {
    let own = Service::annex(spec).filter(|own| matches!(own, Service::Annex(_)))?;
    let name = own.name();
    holder(r, s, own, address).map(|t| {
        let held = t.name();
        let has = format!(
            "the machine {held} has {address}, the address the slot of annex {name} stands for"
        );
        // A cycle that runs is never cut (AGENTS.md rule 3), so a factory is
        // drained first; the container of an annex keeps its address over a
        // stop.
        match t {
            Target::Factory(_) => format!(
                "{has}. Run industry factory drain {held}, which waits for the cycles that \
                 run, and industry factory stop {held}; run this again; then industry \
                 factory start {held}, which gives it another address, and industry factory \
                 undrain {held}"
            ),
            Target::Service(Service::Obeya | Service::Annex(_)) => format!(
                "{has}, and keeps it over a stop. Run industry annex apply {held} first, \
                 which moves it to its own address"
            ),
            _ => format!(
                "{has}. Stop it with incus stop {held}, which ends the chats that are open, \
                 run this again, start it with incus start {held}, which gives it another \
                 address, and run this once more"
            ),
        }
    })
}

/// The machine industry knows, other than `own`, that answers that it has
/// `address`. One that does not run, or does not answer, is passed over.
fn holder<R: Runner>(r: &R, s: &Settings, own: Service, address: Ipv4Addr) -> Option<Target> {
    let services = std::iter::once(Service::Workshop)
        .chain(s.registry.iter().filter_map(Service::annex))
        .map(Target::Service);
    let factories = s
        .factories
        .keys()
        .filter_map(|f| MachineName::new(f).ok())
        .map(Target::Factory);
    services
        .chain(factories)
        .filter(|t| t.name() != own.name())
        .find(|t| service::has_address(r, t, address))
}
