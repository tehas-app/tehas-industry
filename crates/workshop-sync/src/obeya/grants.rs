//! What an annex's grants must hold for each route under its door,
//! `/annex/<name>/...` (epic #2155 item 5, #2271). The admin writes the
//! grants in `[annex.<name>] grants`; the words are the annex module's
//! ([`settings::view::annex::GRANTS`]) and this reads them into [`Grant`].
//!
//! A route the grants do not hold is refused with one sentence for every
//! annex ([`GRANT_REFUSED`](super::GRANT_REFUSED)), after the key and
//! before anything else of the request is read. A factory's route asks
//! for its own grant and for `person`, as the person is who acts, with
//! their token, through the code the pages use. A few of those reads
//! may also be made by the annex as itself, with no person, when it
//! holds `factory.read`: what an annex reading across factories needs.

use std::collections::BTreeSet;

/// One grant an `[annex.<name>] grants` entry may hold, in the order of
/// [`settings::view::annex::GRANTS`], whose words they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grant {
    /// Act for a signed-in person: `who`, `take`, `signout`, the frame
    /// session and what the person's chat may use.
    Person,
    /// A factory's tickets, a ticket, its entries, its history, its
    /// console and the millwright's acts on it.
    TicketsRead,
    /// Text, comment, change, act, withdraw and file.
    TicketsWrite,
    /// The work order.
    QueueRead,
    /// A move in the work order.
    QueueWrite,
    /// The releases board.
    ReleasesRead,
    /// Plan, prepare, move, apply and release.
    ReleasesWrite,
    /// The factory's event stream, per person.
    Events,
    /// Read a factory as the annex itself, with no person.
    FactoryRead,
}

impl Grant {
    /// Every grant, in the order of [`settings::view::annex::GRANTS`].
    pub const ALL: [Grant; 9] = [
        Grant::Person,
        Grant::TicketsRead,
        Grant::TicketsWrite,
        Grant::QueueRead,
        Grant::QueueWrite,
        Grant::ReleasesRead,
        Grant::ReleasesWrite,
        Grant::Events,
        Grant::FactoryRead,
    ];

    /// The word an admin writes for this grant: the annex module's own,
    /// at this grant's place in its list.
    pub fn word(self) -> &'static str {
        settings::view::annex::GRANTS[self as usize]
    }

    /// The grant `word` names, or None for a word that is not one. The
    /// load refuses such a word, so a booted workshop meets none.
    pub fn of(word: &str) -> Option<Grant> {
        Grant::ALL.into_iter().find(|g| g.word() == word)
    }
}

/// What one route under an annex's door asks of the annex's grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    /// The key alone: `GET serves`, the factories the annex is on for,
    /// which the recipe asks to see that the plant reaches industry.
    Key,
    /// `person`: `POST take`, `GET who` and `POST signout`.
    Person,
    /// A factory's route under `f/<factory>/`: `grant`, and `person` for a
    /// person's session; with `as_itself`, `factory.read` in place of
    /// `person` when the annex asks with no session.
    Factory { grant: Grant, as_itself: bool },
}

/// What `method` on `rest`, the path under `/annex/<name>/`, asks of the
/// grants; None for a path that is no route, which is answered as it
/// was before grants (a session asked for, then 404).
pub fn asks(method: &str, rest: &str) -> Option<Asks> {
    let factory = |grant, as_itself| Some(Asks::Factory { grant, as_itself });
    let parts: Vec<&str> = rest.split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["serves"]) => Some(Asks::Key),
        ("POST", ["take"]) | ("GET", ["who"]) | ("POST", ["signout"]) => Some(Asks::Person),
        (_, ["f", _, tail @ ..]) => match (method, tail) {
            ("GET", ["tickets"] | ["activity"]) => factory(Grant::TicketsRead, true),
            (
                "GET",
                ["ticket", _]
                | ["ticket", _, "entry", _]
                | ["ticket", _, "debug"]
                | ["ticket", _, "session"],
            ) => factory(Grant::TicketsRead, false),
            (
                "POST",
                [
                    "ticket",
                    _,
                    "act" | "comment" | "withdraw" | "change" | "text",
                ]
                | ["file"],
            ) => factory(Grant::TicketsWrite, false),
            ("GET", ["queue"]) => factory(Grant::QueueRead, true),
            ("POST", ["queue"]) => factory(Grant::QueueWrite, false),
            ("GET", ["releases"]) => factory(Grant::ReleasesRead, true),
            (
                "POST",
                [
                    "releases",
                    "plan" | "prepare" | "move" | "apply" | "release",
                ],
            ) => factory(Grant::ReleasesWrite, false),
            ("GET", ["events"]) => factory(Grant::Events, false),
            // What the person's chat may use, and a debug output the
            // person files in the annex's own repository: the person's
            // acts, not the factory's tickets.
            ("GET", ["skills"]) | ("GET" | "POST", ["report"]) => factory(Grant::Person, false),
            _ => None,
        },
        _ => None,
    }
}

/// What the door does with a route its grants were asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    /// Go on as before grants: the key was enough, or a person's session
    /// is read next.
    AsBefore,
    /// Served to the annex as itself, with no person (`factory.read`).
    AsItself,
    /// Refused with [`GRANT_REFUSED`](super::GRANT_REFUSED).
    Refused,
}

/// The grants of one annex, as its `[annex.<name>] grants` says them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(BTreeSet<Grant>);

impl Grants {
    /// These `grants`.
    pub fn of(grants: impl IntoIterator<Item = Grant>) -> Grants {
        Grants(grants.into_iter().collect())
    }

    /// The grants `words` name; a word that is no grant gives none.
    pub fn of_words<S: AsRef<str>>(words: &[S]) -> Grants {
        Grants(words.iter().filter_map(|w| Grant::of(w.as_ref())).collect())
    }

    /// Whether these hold `g`.
    pub fn hold(&self, g: Grant) -> bool {
        self.0.contains(&g)
    }

    /// What the door does with `asks` for an annex holding these, asked
    /// with a person's session or (`person` false) without one.
    pub fn admit(&self, asks: Asks, person: bool) -> Admit {
        match asks {
            Asks::Key => Admit::AsBefore,
            Asks::Person => when(self.hold(Grant::Person), Admit::AsBefore),
            Asks::Factory { grant, as_itself } => {
                if !self.hold(grant) {
                    Admit::Refused
                } else if person {
                    when(self.hold(Grant::Person), Admit::AsBefore)
                } else if as_itself && self.hold(Grant::FactoryRead) {
                    Admit::AsItself
                } else {
                    // A person's session is asked for next, which an annex
                    // that may not act for one could never give.
                    when(self.hold(Grant::Person), Admit::AsBefore)
                }
            }
        }
    }
}

/// `then` when `held`, else refused.
fn when(held: bool, then: Admit) -> Admit {
    if held { then } else { Admit::Refused }
}
