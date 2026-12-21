//! What an actor may ask of the host: which ports it may open a handle
//! on, which writes that handle makes, and whether it is given a remote to
//! push to. The ports say it of `Actor` and `Scope`; here it is the host's
//! rule, held on every socket before the component is asked. A scope that
//! is not named here opens nothing, and a write that a narrow scope's list
//! does not name is refused, one added to a port later too.

use tehas_ports::{Actor, MarkerEdit, NewTicket, Priority, Scope};

use crate::sockets::{Port, AGENT_CHANGE_WRITES};

/// The writes on changes of a cycle and of a session: they push branches
/// and propose, and mark, close, merge and tag nothing.
const CYCLE_CHANGES: &[&str] = &["propose", "open-change", "edit-change", "comment-change"];
/// The same, with the product's merge grant ([`merges_its_own_alone`]).
const GRANTED_CHANGES: &[&str] = &[
    "propose",
    "open-change",
    "edit-change",
    "comment-change",
    "merge",
];
/// The writes on tickets and on blueprints of a cycle, with text alone
/// ([`text_alone`]).
const CYCLE_TICKETS: &[&str] = &["file", "note", "edit"];
const CYCLE_BLUEPRINTS: &[&str] = &["open-blueprint", "edit", "comment"];

/// The writes a handle makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writes {
    /// Every write of its port.
    All,
    /// These alone, beside the port's reads.
    Only(&'static [&'static str]),
}

/// Whether a port's handle writes.
fn is_write(port: Port) -> bool {
    matches!(
        port,
        Port::TicketWrites | Port::BlueprintWrites | Port::CodeHostWrites
    )
}

/// Whether `by` may open a handle on `port`. A token handed in (`Given`)
/// names no scope to the host, so the token itself is its bound.
pub(crate) fn opens(by: &Actor, port: Port) -> bool {
    match by {
        Actor::Operator | Actor::Person(_) | Actor::Given(_) => true,
        Actor::Anonymous => !is_write(port),
        Actor::Deploy(_) => !is_write(port) && port != Port::Identity,
        Actor::Ours(scope) => match scope {
            Scope::Full | Scope::Agent | Scope::Cycle | Scope::CycleMerge => true,
            Scope::Session => !is_write(port) || port == Port::CodeHostWrites,
            Scope::Read => !is_write(port),
            Scope::Files => matches!(port, Port::CodeHost | Port::Identity),
            _ => false,
        },
    }
}

/// The writes that a handle of `by` on `port` makes.
pub(crate) fn writes(by: &Actor, port: Port) -> Writes {
    let Actor::Ours(scope) = by else {
        return if opens(by, port) {
            Writes::All
        } else {
            Writes::Only(&[])
        };
    };
    match (scope, port) {
        (Scope::Full, _) => Writes::All,
        (Scope::Agent, Port::CodeHostWrites) => Writes::Only(&AGENT_CHANGE_WRITES),
        (Scope::Agent, _) => Writes::All,
        (Scope::Cycle | Scope::Session, Port::CodeHostWrites) => Writes::Only(CYCLE_CHANGES),
        (Scope::CycleMerge, Port::CodeHostWrites) => Writes::Only(GRANTED_CHANGES),
        (Scope::Cycle | Scope::CycleMerge, Port::TicketWrites) => Writes::Only(CYCLE_TICKETS),
        (Scope::Cycle | Scope::CycleMerge, Port::BlueprintWrites) => Writes::Only(CYCLE_BLUEPRINTS),
        _ => Writes::Only(&[]),
    }
}

/// Whether `by` is given a remote to push to: the actors that write files.
pub(crate) fn pushes(by: &Actor) -> bool {
    match by {
        Actor::Operator | Actor::Person(_) | Actor::Deploy(_) | Actor::Given(_) => true,
        Actor::Anonymous => false,
        Actor::Ours(scope) => matches!(
            scope,
            Scope::Full | Scope::Cycle | Scope::CycleMerge | Scope::Session
        ),
    }
}

/// Whether the tickets and blueprints of `by` carry text alone: no marker,
/// mark, type, priority, target or parent.
pub(crate) fn text_alone(by: &Actor) -> bool {
    matches!(by, Actor::Ours(Scope::Cycle | Scope::CycleMerge))
}

/// Whether `by` merges a change the factory's own account opened, and no
/// other: the product's merge grant.
pub(crate) fn merges_its_own_alone(by: &Actor) -> bool {
    matches!(by, Actor::Ours(Scope::CycleMerge))
}

/// Whether a new ticket is text alone.
pub(crate) fn bare_ticket(new: &NewTicket) -> bool {
    new.markers.is_empty()
        && new.marks.is_empty()
        && new.kind.is_none()
        && new.priority == Priority::Normal
        && new.target.is_none()
        && new.parent.is_none()
}

/// Whether an edit touches no marker.
pub(crate) fn bare_edit(markers: &MarkerEdit) -> bool {
    markers.set.is_empty() && markers.drop.is_empty()
}
