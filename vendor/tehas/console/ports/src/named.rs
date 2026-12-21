//! What a text or an address names: `Named`, `SitePage`, and `named`.
//! These are pure answers: they read the text or the address they are
//! given and the site's own words, and ask nothing of a supplier. Nothing
//! here says a named item exists; a caller that must know reads it.

use serde::{Deserialize, Serialize};

use crate::mark::unknown_tag;
use crate::{unknown, Filter, Item, ProjectName, Site, WebLink};

/// An item a text names, and where in the text it stands. Text alone:
/// what a text names may name nothing; no answer here proves it stands.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Named {
    /// The project, as its site names it.
    pub project: ProjectName,
    /// It is the asking site's own project.
    pub here: bool,
    /// The item there. A short form that could be a ticket or a change
    /// is read as a ticket: a caller that must tell the two apart asks
    /// `what_are`.
    pub item: Item,
    /// Where a person opens it.
    pub link: WebLink,
    /// Where in the text it stands, in bytes from its start.
    pub at: u32,
    /// How long the name is, in bytes.
    pub len: u32,
}

new!(Named {
    project: ProjectName,
    here: bool,
    item: Item,
    link: WebLink,
    at: u32,
    len: u32,
});

/// A page of the project that belongs to no item.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum SitePage {
    /// The project's own page.
    Project,
    /// Its tickets, narrowed as the filter says.
    Tickets(Filter),
    /// A page this copy does not know.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

/// What one whole address names: the one item of `link`, standing from
/// the text's first byte to its last. None where the site's reading of
/// the text names no single item whole: a text that names nothing, or
/// anything beside the address, names nothing here.
pub fn named(site: &dyn Site, link: &WebLink) -> Option<Named> {
    let text = link.as_str();
    site.names_in(text)
        .into_iter()
        .find(|n| n.at == 0 && usize::try_from(n.len).is_ok_and(|len| len == text.len()))
}
