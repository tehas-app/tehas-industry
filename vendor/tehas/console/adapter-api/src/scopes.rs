//! What an actor may ask of the host: which ports it may open a handle
//! on, which writes that handle makes, and whether it is given a remote to
//! push to. The ports say it of `Actor` and `Scope`; here it is the host's
//! rule, held on every socket before the component is asked. A scope that
//! is not named here opens nothing, and a write that a narrow scope's list
//! does not name is refused, one added to a port later too.

use tehas_ports::{Actor, MarkerEdit, NewTicket, Priority, Scope};

use crate::sockets::{Port, AGENT_CHANGE_WRITES};

/// The writes on changes of a cycle and of a session: they push branches,
/// propose, and make a change a draft or ready, and mark, close, merge and
/// tag nothing.
const CYCLE_CHANGES: &[&str] = &[
    "propose",
    "open-change",
    "edit-change",
    "comment-change",
    "set-draft",
];
/// The same, with the product's merge grant ([`merges_its_own_alone`]):
/// both merges, the one that sets a subject or drops the head among them.
const GRANTED_CHANGES: &[&str] = &[
    "propose",
    "open-change",
    "edit-change",
    "comment-change",
    "set-draft",
    "merge",
    "merge-as",
];
/// The writes on tickets and on blueprints of a cycle, with text alone
/// ([`text_alone`]).
const CYCLE_TICKETS: &[&str] = &["file", "note", "edit"];
const CYCLE_BLUEPRINTS: &[&str] = &["open-blueprint", "edit", "comment"];

/// The write words of each write port: the words its handle answers as
/// writes. A word on a write handle that is not one of these is asked of
/// the port's reads, as the host's dispatch asks it.
pub(crate) const TICKET_WRITE_WORDS: &[&str] = &[
    "apply",
    "prepare",
    "prepare-one",
    "ensure-mark",
    "mark",
    "unmark",
    "close",
    "close-at",
    "note",
    "file",
    "edit",
    "set-kind",
    "wait-on",
    "stop-waiting",
    "assign",
    "add-part",
    "new-target",
    "edit-target",
    "set-target",
];
pub(crate) const BLUEPRINT_WRITE_WORDS: &[&str] =
    &["open-blueprint", "edit", "comment", "edit-comment"];
pub(crate) const CODE_HOST_WRITE_WORDS: &[&str] = &[
    "open-change",
    "edit-change",
    "mark-change",
    "unmark-change",
    "comment-change",
    "close-change",
    "merge",
    "propose",
    "tag",
    "set-draft",
    "merge-as",
];

/// The write words of `port`: none for a port that only reads.
pub(crate) fn write_words(port: Port) -> &'static [&'static str] {
    match port {
        Port::TicketWrites => TICKET_WRITE_WORDS,
        Port::BlueprintWrites => BLUEPRINT_WRITE_WORDS,
        Port::CodeHostWrites => CODE_HOST_WRITE_WORDS,
        _ => &[],
    }
}

/// Whether `by` may ask `method` of a handle on `port`, as this module
/// rules it: the handle opens for `by`, and the word is a write its
/// scope names, or no write of the port at all. The host asks such a
/// word of the port's reads (`serve`), so a read on a write handle, as a
/// change read before a merge, is allowed here too. Never wider than
/// [`opens`] and [`writes`]: what the host's arguments check
/// (`serve::held_to`) refuses on top is the host's alone.
pub fn may(by: &Actor, port: Port, method: &str) -> bool {
    if !opens(by, port) {
        return false;
    }
    match writes(by, port) {
        Writes::All => true,
        Writes::Only(listed) => listed.contains(&method) || !write_words(port).contains(&method),
    }
}

/// The writes a handle makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writes {
    /// Every write of its port.
    All,
    /// These alone, beside the port's reads.
    Only(&'static [&'static str]),
}

/// Whether a port's handle writes. The runs handle reads alone: no runs
/// write handle exists, so every actor that reads opens it.
fn is_write(port: Port) -> bool {
    matches!(
        port,
        Port::TicketWrites | Port::BlueprintWrites | Port::CodeHostWrites
    )
}

/// Whether `by` may open a handle on `port`. A token handed in (`Given`)
/// names no scope to the host, so the token itself is its bound. A person
/// opens no board, whatever credential the open carries
/// (`lend::PERSON_METHODS`).
pub(crate) fn opens(by: &Actor, port: Port) -> bool {
    match by {
        Actor::Operator | Actor::Given(_) => true,
        Actor::Person(_) => port != Port::Board,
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

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::PersonKey;

    /// Every actor the host knows, each scope among them.
    fn actors() -> Vec<Actor> {
        let mut all: Vec<Actor> = [
            Scope::Full,
            Scope::Cycle,
            Scope::CycleMerge,
            Scope::Session,
            Scope::Read,
            Scope::Files,
            Scope::Agent,
            Scope::Unknown,
        ]
        .into_iter()
        .map(Actor::Ours)
        .collect();
        all.extend([
            Actor::Anonymous,
            Actor::Operator,
            Actor::Person(PersonKey::new("person")),
            Actor::Deploy(PersonKey::new("deploy")),
            Actor::Given(PersonKey::new("given")),
        ]);
        all
    }

    /// Every port a handle opens on.
    const PORTS: [Port; 9] = [
        Port::Tickets,
        Port::TicketWrites,
        Port::Blueprints,
        Port::BlueprintWrites,
        Port::CodeHost,
        Port::CodeHostWrites,
        Port::Identity,
        Port::Board,
        Port::Runs,
    ];

    /// Every write word, some reads and words no port has.
    fn words() -> Vec<&'static str> {
        let mut all = Vec::new();
        all.extend_from_slice(TICKET_WRITE_WORDS);
        all.extend_from_slice(BLUEPRINT_WRITE_WORDS);
        all.extend_from_slice(CODE_HOST_WRITE_WORDS);
        all.extend(["change", "facts", "diff", "blueprint", "recent", "me"]);
        all.extend(["", "open", "drop", "Merge", "merge_as", "nothing"]);
        all
    }

    /// `may` is never wider than the scopes: an actor asks a port only
    /// where it opens, and a write word only where its scope names it.
    #[test]
    fn may_is_never_wider_than_the_scopes() {
        for by in actors() {
            for port in PORTS {
                for word in words() {
                    if !may(&by, port, word) {
                        continue;
                    }
                    assert!(opens(&by, port), "{by:?} {port:?} {word}");
                    if write_words(port).contains(&word) {
                        match writes(&by, port) {
                            Writes::All => {}
                            Writes::Only(listed) => {
                                assert!(listed.contains(&word), "{by:?} {port:?} {word}")
                            }
                        }
                    }
                }
            }
        }
    }

    /// A read on a write handle is asked of the port's reads, as the host
    /// asks it: a cycle reads a change before it merges, and a write its
    /// scope does not name stays refused.
    #[test]
    fn may_lets_a_read_through_a_write_handle_and_holds_the_writes() {
        let cycle = Actor::Ours(Scope::Cycle);
        let merge = Actor::Ours(Scope::CycleMerge);
        let session = Actor::Ours(Scope::Session);
        let read = Actor::Ours(Scope::Read);
        let w = Port::CodeHostWrites;
        assert!(may(&cycle, w, "change"));
        assert!(may(&merge, w, "change"));
        assert!(may(&cycle, w, "set-draft"));
        assert!(!may(&cycle, w, "merge"));
        assert!(!may(&cycle, w, "merge-as"));
        assert!(!may(&cycle, w, "mark-change"));
        assert!(may(&merge, w, "merge"));
        assert!(may(&merge, w, "merge-as"));
        assert!(!may(&merge, w, "tag"));
        assert!(may(&session, w, "propose"));
        assert!(!may(&session, w, "merge-as"));
        assert!(!may(&session, Port::BlueprintWrites, "comment"));
        assert!(!may(&session, Port::BlueprintWrites, "blueprint"));
        assert!(!may(&read, w, "change"));
        assert!(may(&read, Port::CodeHost, "change"));
        assert!(may(&cycle, Port::BlueprintWrites, "comment"));
        assert!(may(&cycle, Port::BlueprintWrites, "blueprint"));
        assert!(!may(&cycle, Port::BlueprintWrites, "edit-comment"));
        assert!(may(&cycle, Port::TicketWrites, "edit"));
        assert!(!may(&cycle, Port::TicketWrites, "mark"));
        assert!(may(&Actor::Ours(Scope::Full), w, "tag"));
        assert!(may(&Actor::Person(PersonKey::new("p")), w, "merge"));
        assert!(!may(&Actor::Anonymous, w, "change"));
        assert!(!may(&Actor::Ours(Scope::Unknown), Port::CodeHost, "change"));
    }

    /// The runs handle is a read: each scope that reads opens it and
    /// writes nothing through it, `files` opens it not, and the actors
    /// that name no scope open it here and are held elsewhere, a person
    /// by the methods a person's token serves.
    #[test]
    fn the_runs_open_where_a_read_does() {
        assert!(!is_write(Port::Runs));
        for scope in [
            Scope::Full,
            Scope::Cycle,
            Scope::CycleMerge,
            Scope::Session,
            Scope::Agent,
            Scope::Read,
        ] {
            let by = Actor::Ours(scope);
            assert!(opens(&by, Port::Runs), "{scope:?}");
            // The wide scopes name every write of the port, and the port
            // has none; the narrow ones name none.
            let want = match scope {
                Scope::Full | Scope::Agent => Writes::All,
                _ => Writes::Only(&[]),
            };
            assert_eq!(writes(&by, Port::Runs), want, "{scope:?}");
        }
        for scope in [Scope::Files, Scope::Unknown] {
            assert!(!opens(&Actor::Ours(scope), Port::Runs), "{scope:?}");
        }
        for by in [
            Actor::Anonymous,
            Actor::Deploy(PersonKey::new("deploy")),
            Actor::Operator,
            Actor::Person(PersonKey::new("person")),
            Actor::Given(PersonKey::new("given")),
        ] {
            assert!(opens(&by, Port::Runs), "{by:?}");
        }
    }
}
