//! `Mark`: the acts, the factory's states, the choices and the epic mark, in
//! our words; `Kind`, the site's type of ticket; `MarkSpec` for a project's
//! own mark. How a site writes each one is the adapter's.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::checked;
use crate::{unknown, MarkName, Site};

/// Declares a closed set once: the enum with its variants, its `Unknown`
/// arm, and `ALL`, the closed variant list. A variant joins the enum only
/// by joining this one list, so a variant added to the set stands in `ALL`
/// from the same line. The host inverts the site's `mark-name` over such
/// a list, never over a hand kept table of words (#3325), and a new
/// variant joins the host's map the moment the site names it.
macro_rules! closed_set {
    (
        $(#[$doc:meta])*
        $name:ident {
            $($(#[$vdoc:meta])* $variant:ident,)+
        },
        $unknown:literal,
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
            #[doc = $unknown]
            #[serde(other)]
            Unknown,
        }

        impl $name {
            /// Every variant this copy knows, in the order of the
            /// declaration. `Unknown` is not one: it names nothing.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
        }
    };
}

/// What a ticket or a change carries, in tehas's words. How a site writes
/// each one is the adapter's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Mark {
    /// What a person does to ask the factory for work.
    Act(Act),
    /// The factory's state.
    State(State),
    /// A choice made beside an act.
    Choice(Choice),
    /// The epic mark, apart from the type `epic`. Each has its own
    /// history; the port folds neither into the other.
    Epic,
    /// A project's own mark, carried through by name.
    Project(MarkName),
    /// A mark this copy does not know. It authorises nothing.
    #[serde(
        untagged,
        deserialize_with = "mark_unknown",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

fn mark_unknown<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    unknown::read_any(d)
}

pub(crate) fn unknown_tag<S: Serializer>(s: S) -> Result<S::Ok, S::Error> {
    unknown::write(s)
}

impl Mark {
    /// Every mark of the closed `mark` variant that can name a word: each
    /// act, each state, each choice and the epic mark. `Project` carries
    /// its own name and needs no row of a list; `Unknown` names nothing
    /// and authorises nothing. The host inverts the site's `mark-name`
    /// over exactly this list (#3325), so a variant added to one of
    /// the closed sets joins the host's map the moment the site names it.
    pub fn closed() -> Vec<Mark> {
        Act::ALL
            .iter()
            .map(|a| Mark::Act(*a))
            .chain(State::ALL.iter().map(|s| Mark::State(*s)))
            .chain(Choice::ALL.iter().map(|c| Mark::Choice(*c)))
            .chain(std::iter::once(Mark::Epic))
            .collect()
    }
}

/// The word to mark map the host builds at a site open: the site's
/// `mark-name` inverted over [`Mark::closed`] (#3325). The host
/// keeps no word table of its own: every word comes from the site that
/// owns it, and one open asks the site once per variant, as `mark-name`
/// makes no handle and no request (10.2).
pub struct Marks {
    /// Each word a closed mark names, held to the mark that names it.
    words: std::collections::BTreeMap<String, Mark>,
}

impl Marks {
    /// Build the map of `site`: one `mark-name` answer for every variant
    /// of the closed list. A mark the site does not name answers `""` and
    /// joins no row; of two marks naming one word, the first of the list
    /// holds the word.
    pub fn open(site: &dyn Site) -> Marks {
        let mut words = std::collections::BTreeMap::new();
        for mark in Mark::closed() {
            let word = site.mark_name(&mark);
            if !word.is_empty() {
                words.entry(word).or_insert(mark);
            }
        }
        Marks { words }
    }

    /// The mark a label word is: the mark of the closed list that this
    /// site names the word with; else a project's own mark carrying the
    /// name, as the site carries its own; else `None`, the word no mark
    /// names, which the consumer refuses as it refused it before
    /// (#3325). No new refusal class is made here.
    pub fn word(&self, label: &str) -> Option<Mark> {
        self.words
            .get(label)
            .cloned()
            .or_else(|| MarkName::new(label).ok().map(Mark::Project))
    }
}

closed_set! {
    /// What a person does to ask the factory for work. Authorisation reads who.
    Act {
        /// Approve the ticket for work.
        Approve,
        /// Ask for a plan first.
        Plan,
        /// Ask for the ticket to be refined.
        Refine,
        /// Ask for a stopped cycle's work to be finished.
        Finish,
        /// Start once every ticket its Blocked marker names is closed; hold
        /// until then.
        Block,
        /// Pause the factory. Kept for the 2.0 port freeze, no host asks
        /// it: pause is the host flag alone since 2.0.
        Pause,
    },
    "An act this copy does not know. It authorises nothing.",
}

closed_set! {
    /// The factory's state. Written by the factory alone; another account that
    /// writes one is not the factory.
    State {
        /// A cycle works on it.
        Running,
        /// A plan is being made.
        Planning,
        /// Its change is being brought up to date.
        Refreshing,
        /// Its change waits for a merge.
        AwaitingMerge,
        /// Its change is merged.
        Shipped,
        /// The factory asked a question and waits for the answer.
        Question,
        /// A person must look at it.
        NeedsPerson,
        /// Other tickets took its place.
        Replaced,
        /// It was refined.
        Refined,
        /// The millwright left it to a person; the factory does nothing on it.
        Escalated,
        /// A ticket the factory filed as a proposal, held until a person acts.
        Proposal,
    },
    "A state this copy does not know. It holds the ticket.",
}

closed_set! {
    /// A choice made beside an act: the driver.
    Choice {
        /// The lean driver.
        Lean,
        /// The classic driver.
        Classic,
    },
    "A choice this copy does not know.",
}

/// The site's type of ticket, as the site names it. The type `epic` is a
/// type like any other; the epic mark is the mark `epic`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Kind {
    /// A feature.
    Feature,
    /// A bug.
    Bug,
    /// A task.
    Task,
    /// An epic, as a type.
    Epic,
    /// Another type, by the site's name.
    Other(MarkName),
    /// A type this copy does not know.
    #[serde(
        untagged,
        deserialize_with = "kind_unknown",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

impl Kind {
    /// The kind a site's type of ticket names, or a setting names: the
    /// four of ours by their names as written (`Feature`, `Bug`, `Task`,
    /// `Epic`), any other name a mark's name can be as `Other`, and a name
    /// that cannot be one as `Unknown`. Pure: no case is folded, so a
    /// setting matches a site's type exactly as the adapter reads it.
    pub fn named(name: &str) -> Kind {
        match name {
            "Feature" => Kind::Feature,
            "Bug" => Kind::Bug,
            "Task" => Kind::Task,
            "Epic" => Kind::Epic,
            other => MarkName::new(other).map_or(Kind::Unknown, Kind::Other),
        }
    }
}

fn kind_unknown<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    unknown::read_any(d)
}

/// How soon a ticket is to be worked on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Priority {
    /// Before the rest.
    Urgent,
    /// In its turn.
    #[default]
    Normal,
}

/// A project's own mark, as a project asks for it to exist. `colour` and
/// `about` are best effort: an adapter whose site has no colour or text for
/// a mark ignores them, and the mark is still made. `name` alone is the
/// contract.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MarkSpec {
    /// The mark's name.
    pub name: MarkName,
    /// Its colour, if the site has one.
    pub colour: Option<Colour>,
    /// Its text, if the site has one.
    pub about: Option<String>,
}

checked!(
    /// A colour. Six hex digits, checked when made.
    Colour,
    "colour",
    colour_ok
);

fn colour_ok(s: &str) -> bool {
    s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_named_as_written() {
        assert_eq!(Kind::named("Feature"), Kind::Feature);
        assert_eq!(Kind::named("Bug"), Kind::Bug);
        assert_eq!(Kind::named("Task"), Kind::Task);
        assert_eq!(Kind::named("Epic"), Kind::Epic);
        assert_eq!(
            Kind::named("Spike"),
            Kind::Other(MarkName::new("Spike").unwrap())
        );
        // No case is folded.
        assert_eq!(
            Kind::named("bug"),
            Kind::Other(MarkName::new("bug").unwrap())
        );
        assert_eq!(Kind::named(""), Kind::Unknown);
    }

    #[test]
    fn a_colour_is_six_hex_digits() {
        assert!(Colour::new("0e8a16").is_ok());
        assert!(Colour::new("ABCDEF").is_ok());
        assert!(Colour::new("abcde").is_err());
        assert!(Colour::new("abcdefa").is_err());
        assert!(Colour::new("#abcde").is_err());
        assert!(Colour::new("abcdeg").is_err());
    }

    use crate::{
        Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites, Got,
        Identity, MeterRow, Outcome, Realm, TicketWrites, Tickets,
    };
    use std::sync::Arc;

    /// A site that names only the marks it was given, each by the word
    /// beside it, and names nothing else. The map's laws read `mark-name`
    /// alone, which makes no handle and asks no request, so every other
    /// method here refuses by itself.
    #[derive(Clone)]
    struct WordSite {
        /// Each named mark with the word this site spells it by.
        named: Vec<(Mark, String)>,
    }

    impl Site for WordSite {
        fn realms(&self) -> &[Realm] {
            &[]
        }
        fn tickets(&self, _: &Actor, _: Caller) -> Got<Box<dyn Tickets + Send>> {
            Err(Outcome::Forbidden)
        }
        fn ticket_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn TicketWrites + Send>> {
            Err(Outcome::Forbidden)
        }
        fn blueprints(&self, _: &Actor, _: Caller) -> Got<Box<dyn Blueprints + Send>> {
            Err(Outcome::Forbidden)
        }
        fn blueprint_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
            Err(Outcome::Forbidden)
        }
        fn code_host(&self, _: &Actor, _: Caller) -> Got<Box<dyn CodeHost + Send>> {
            Err(Outcome::Forbidden)
        }
        fn code_host_writes(&self, _: &Actor, _: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
            Err(Outcome::Forbidden)
        }
        fn identity(&self, _: &Actor, _: Caller) -> Got<Box<dyn Identity + Send>> {
            Err(Outcome::Forbidden)
        }
        fn board(&self, _: &Actor, _: Caller) -> Got<Box<dyn Board + Send>> {
            Err(Outcome::Forbidden)
        }
        fn meter(&self) -> Vec<MeterRow> {
            Vec::new()
        }
        fn mark_name(&self, mark: &Mark) -> String {
            self.named
                .iter()
                .find(|(m, _)| m == mark)
                .map(|(_, w)| w.clone())
                .unwrap_or_default()
        }
        /// It holds no names and no pages: the readings of an empty
        /// site answer `Ok`.
        fn read_names(&self, _: &str) -> Got<Vec<crate::Named>> {
            Ok(Vec::new())
        }
        fn read_page(&self, _: &crate::SitePage) -> Got<Option<crate::WebLink>> {
            Ok(None)
        }
        fn until(&self, _: At) -> Arc<dyn Site> {
            Arc::new(self.clone())
        }
    }

    /// The closed list holds one entry per variant of each closed set,
    /// each once, plus the epic mark: neither `Project` nor `Unknown`.
    #[test]
    fn the_closed_list_holds_every_variant_once() {
        let closed = Mark::closed();
        assert_eq!(
            closed.len(),
            Act::ALL.len() + State::ALL.len() + Choice::ALL.len() + 1
        );
        for a in Act::ALL {
            assert_eq!(closed.iter().filter(|m| **m == Mark::Act(*a)).count(), 1);
        }
        for s in State::ALL {
            assert_eq!(closed.iter().filter(|m| **m == Mark::State(*s)).count(), 1);
        }
        for c in Choice::ALL {
            assert_eq!(closed.iter().filter(|m| **m == Mark::Choice(*c)).count(), 1);
        }
        assert_eq!(closed.iter().filter(|m| **m == Mark::Epic).count(), 1);
        assert!(!closed
            .iter()
            .any(|m| matches!(m, Mark::Unknown | Mark::Project(_))));
    }

    /// A word the site names a closed mark with answers that mark: the
    /// host's map is the site's `mark-name` turned around, over the
    /// closed list.
    #[test]
    fn the_host_answers_a_known_word_with_the_mark_the_site_names() {
        let site = WordSite {
            named: vec![
                (Mark::State(State::Running), "state:running".into()),
                (Mark::Epic, "mark:epic".into()),
            ],
        };
        let marks = Marks::open(&site);
        assert_eq!(
            marks.word("state:running"),
            Some(Mark::State(State::Running))
        );
        assert_eq!(marks.word("mark:epic"), Some(Mark::Epic));
    }

    /// A mark the site spells by another word is answered by that word
    /// only: the host keeps no table of words of its own, so a rename by
    /// the site moves the answer with it, and the old word reads as the
    /// project's own, as any word no mark names does.
    #[test]
    fn a_mark_the_site_renames_is_answered_by_the_new_word_only() {
        let named = vec![(Mark::Act(Act::Approve), "act:ready".to_string())];
        assert_eq!(
            Marks::open(&WordSite {
                named: named.clone()
            })
            .word("act:ready"),
            Some(Mark::Act(Act::Approve))
        );
        let renamed = vec![(Mark::Act(Act::Approve), "ready".to_string())];
        let marks = Marks::open(&WordSite { named: renamed });
        assert_eq!(marks.word("ready"), Some(Mark::Act(Act::Approve)));
        assert_eq!(
            marks.word("act:ready"),
            Some(Mark::Project(MarkName::new("act:ready").unwrap()))
        );
    }

    /// Every mark of the closed list is asked of the site at the open:
    /// a site that names them all is answered for them all. A variant
    /// that joins a closed set joins this law the turn it stands in the
    /// set's declaration, with no line of its own written here.
    #[test]
    fn every_mark_of_the_closed_list_is_asked_of_the_site() {
        let named: Vec<(Mark, String)> = Mark::closed()
            .into_iter()
            .enumerate()
            .map(|(i, m)| (m, format!("w{i}")))
            .collect();
        let marks = Marks::open(&WordSite { named });
        for (i, m) in Mark::closed().into_iter().enumerate() {
            assert_eq!(marks.word(&format!("w{i}")), Some(m));
        }
    }

    /// A word no mark names is the project's own when its name can be
    /// one, and nothing at all when it cannot: the consumer's own refusal
    /// of such a word is the one that stood before (#3325).
    #[test]
    fn a_word_no_mark_names_is_the_projects_own_or_none() {
        let marks = Marks::open(&WordSite { named: Vec::new() });
        assert_eq!(
            marks.word("my-project"),
            Some(Mark::Project(MarkName::new("my-project").unwrap()))
        );
        assert_eq!(marks.word("no good word!"), None);
        assert_eq!(marks.word(""), None);
    }

    /// Of two marks naming one word, the first of the closed list holds
    /// the word: the map answers one mark for a word, never two.
    #[test]
    fn one_word_of_two_marks_is_held_by_the_first_of_the_list() {
        let site = WordSite {
            named: vec![
                (Mark::State(State::Running), "go".into()),
                (Mark::Act(Act::Approve), "go".into()),
            ],
        };
        assert_eq!(Marks::open(&site).word("go"), Some(Mark::Act(Act::Approve)));
    }
}
