//! Which ticket a name and a number stand for. A factory can be pointed at
//! another repository, and then the same name and number are another ticket.

use tehas_ports::{Facts, Got, ProjectId, ProjectName, StableId, TicketDigest};

use crate::{Read, Seconds};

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

    /// Whether `facts` are of its project. A name can move, so it counts only
    /// where there is no id.
    fn is_of(&self, facts: &Facts) -> bool {
        match (&self.project_id, &facts.id) {
            (Some(kept), Some(now)) => kept == now,
            _ => {
                let (kept, now) = (self.project.as_str(), facts.name.as_str());
                kept.eq_ignore_ascii_case(now)
            }
        }
    }
}
