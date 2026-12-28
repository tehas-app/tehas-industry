//! Which ticket a name and a number stand for. A factory can be pointed at
//! another repository, and then the same name and number are another ticket.

use tehas_ports::{Facts, Got, ProjectId, ProjectName, StableId, TicketDigest};

use crate::{Read, Seconds, Visibility};

/// The project and the item as the site itself keeps them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub project: ProjectName,
    /// None: the site gives none.
    pub project_id: Option<ProjectId>,
    /// The item's lasting id. None: it was not read, or the site gives none.
    pub id: Option<StableId>,
}

/// The asking ticket as it was first read for its request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asker {
    pub item: Item,
    /// When it was last touched then, by the site's clock. What a person did
    /// to it later than this, they did while it waited.
    pub seen: Seconds,
}

impl Item {
    /// Whether the site's answers are of this project and this item. None:
    /// that cannot be told now.
    pub fn is(&self, facts: &Got<Facts>, seen: Option<&TicketDigest>) -> Read<bool> {
        let facts = facts.as_ref().ok();
        if facts.is_some_and(|facts| !self.is_of(facts)) {
            return Some(false);
        }
        let seen = seen.and_then(|seen| seen.stable_id.as_ref());
        match self.id.as_ref().zip(seen) {
            Some((kept, seen)) => Some(kept == seen),
            None => facts.map(|_| true),
        }
    }

    /// The project that `facts` are of, with no item.
    pub fn project(facts: &Facts) -> Item {
        Item {
            project: facts.name.clone(),
            project_id: facts.id.clone(),
            id: None,
        }
    }

    /// Whether both are of one project. A name can move, so it counts only
    /// where there is no id.
    pub fn is_in(&self, other: &Item) -> bool {
        match (&self.project_id, &other.project_id) {
            (Some(one), Some(two)) => one == two,
            _ => {
                let (one, two) = (self.project.as_str(), other.project.as_str());
                one.eq_ignore_ascii_case(two)
            }
        }
    }

    fn is_of(&self, facts: &Facts) -> bool {
        self.is_in(&Item::project(facts))
    }
}

/// One side of a message at one moment: which repository its factory works
/// on, and who can read that. A factory can be pointed at another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side {
    /// The project, with no item. None: it was not read.
    pub project: Option<Item>,
    /// None: it was not read.
    pub seen: Option<Visibility>,
}

impl Side {
    pub const UNKNOWN: Side = Side {
        project: None,
        seen: None,
    };

    /// The side as the site says.
    pub fn read(facts: &Got<Facts>) -> Side {
        match facts {
            Ok(facts) => Side {
                project: Some(Item::project(facts)),
                seen: Some(if facts.public {
                    Visibility::Public
                } else {
                    Visibility::Private
                }),
            },
            Err(_) => Side::UNKNOWN,
        }
    }

    /// Whether both are known to be of one repository.
    pub fn is_that(&self, other: &Side) -> bool {
        let both = self.project.as_ref().zip(other.project.as_ref());
        both.is_some_and(|(one, two)| one.is_in(two))
    }
}

/// The two sides of a message at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sides {
    pub from: Side,
    pub to: Side,
}
