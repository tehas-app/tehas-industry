//! The markers millwright reads and writes, as tehas's ports type them
//! (I4 slice 14): the factory's park (`Marker::Park`), millwright's own
//! decision (`Marker::Millwright`) and the mark of a question the script
//! asked (`Marker::Project` of `industry:asked`). How each is written in a
//! comment is the adapter's: its reader takes them out of the text, so
//! nothing here parses a marker's words. 1.0's comments read the same, by
//! the adapter's reader of 1.0's forms.
//! A marker proves nothing by itself: the caller checks who wrote the comment.

use serde::{Deserialize, Serialize};
use tehas_ports::{
    BlueprintNo, MarkName, Marker, MarkerKey, MarkerKind, MillwrightAction, MillwrightMarker,
    ParkMarker,
};

/// What a park says of how the cycle stopped, as the model reads it. The
/// free text of the park is in `sig` only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Park {
    pub step: String,
    pub kind: String,
    pub provider: bool,
    pub sig: String,
}

impl Park {
    /// The park a park marker says.
    pub fn of(p: &ParkMarker) -> Park {
        Park {
            step: p.step.as_str().to_owned(),
            kind: p.kind.as_str().to_owned(),
            provider: p.provider,
            sig: p.sig.as_str().to_owned(),
        }
    }
}

/// What millwright decided. A `retry` is a start from the host, by
/// `tehas start`; `person` and `ask` leave the issue to a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Retry,
    Person,
    Ask,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Action::Retry => "retry",
            Action::Person => "person",
            Action::Ask => "ask",
        }
    }

    pub fn from_word(s: &str) -> Option<Action> {
        match s {
            "retry" => Some(Action::Retry),
            "person" => Some(Action::Person),
            "ask" => Some(Action::Ask),
            _ => None,
        }
    }

    /// The decision as tehas's ports name it.
    pub fn of_port(self) -> MillwrightAction {
        match self {
            Action::Retry => MillwrightAction::Retry,
            Action::Person => MillwrightAction::Person,
            Action::Ask => MillwrightAction::Ask,
        }
    }

    /// Millwright's action a port's decision is. An older comment's
    /// `change` was a start too, so it counts as one: reading it as nothing
    /// would count fewer starts. `answer` and `finish` are tehas's, never
    /// millwright's.
    pub fn of(a: MillwrightAction) -> Option<Action> {
        // The port's words, apart from this enum's own.
        use MillwrightAction as Port;
        match a {
            Port::Retry | Port::Change => Some(Action::Retry),
            Port::Person => Some(Action::Person),
            Port::Ask => Some(Action::Ask),
            Port::Answer | Port::Finish => None,
        }
    }
}

/// The marker every comment of millwright's carries: its decision on
/// `issue`. None for an issue number no blueprint can have.
pub fn decision_marker(issue: u64, action: Action) -> Option<Marker> {
    let no = BlueprintNo::new(issue)?;
    Some(Marker::Millwright(MillwrightMarker::new(
        no,
        action.of_port(),
    )))
}

/// The mark of a question the script asked, not the model, by `key`.
/// Millwright knows its own question by it, not by its words, so the words
/// may change without asking a live issue again. None for a key no marker
/// can hold.
pub fn asked_marker(key: &str) -> Option<Marker> {
    let name = MarkName::new(queue::ticket::ASKED).ok()?;
    let found = MarkerKey::new(format!("{ASKED_FIELD}={key}")).ok()?;
    Some(Marker::Project {
        name,
        key: Some(found),
        fields: vec![(ASKED_FIELD.to_owned(), key.to_owned())],
    })
}

/// The field of the question's mark that holds its key.
const ASKED_FIELD: &str = "asked";

/// The key of the script's question `markers` carry, if any.
pub fn asked(markers: &[Marker]) -> Option<String> {
    markers.iter().find_map(|m| match m {
        Marker::Project { name, fields, .. } if name.as_str() == queue::ticket::ASKED => fields
            .iter()
            .find(|(k, _)| k == ASKED_FIELD)
            .map(|(_, v)| v.clone()),
        _ => None,
    })
}

/// Millwright's decision on `issue` in `markers`: its first decision
/// marker. One of another issue says nothing about this one.
pub fn decision(markers: &[Marker], issue: u64) -> Option<Action> {
    markers.iter().find_map(|m| match m {
        Marker::Millwright(d) if d.blueprint.get() == issue => Action::of(d.action),
        _ => None,
    })
}

/// Whether `m` is one of millwright's own: a decision, one of millwright's
/// kind that does not read, or its question's mark. A bare mention of its
/// words is no marker of anyone's.
pub fn is_millwrights(m: &Marker) -> bool {
    match m {
        Marker::Millwright(_) => true,
        Marker::Unreadable { kind } => {
            *kind == MarkerKind::Millwright
                || matches!(kind, MarkerKind::Project(n) if n.as_str() == queue::ticket::ASKED)
        }
        Marker::Project { name, .. } => name.as_str() == queue::ticket::ASKED,
        _ => false,
    }
}

/// The park sig `markers` carry for `issue`, as the index keeps it.
pub fn park_sig(markers: &[Marker], issue: u64) -> Option<String> {
    markers.iter().find_map(|m| match m {
        Marker::Park(p) if p.blueprint.get() == issue => Some(p.sig.as_str().to_owned()),
        _ => None,
    })
}
