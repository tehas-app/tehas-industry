//! A reference from a work order to an object in another system.

use std::fmt;

use tehas_ports::{At, NotValid, StableId};

use crate::words::words;

words!(
    /// What the outside object was when it was first seen. Some sites keep a
    /// ticket and its blueprint as one item with one id, and that is one
    /// reference.
    #[non_exhaustive]
    Kind,
    "kind of reference",
    /// A ticket.
    Ticket = "ticket",
    /// A blueprint.
    Blueprint = "blueprint",
    /// A change to the product, waiting to be merged or merged.
    Change = "change",
);

words!(
    /// What the outside object is to its work order.
    Role,
    "role of a reference",
    /// The object that defined the work order, at its live address. It has one
    /// at most.
    Origin = "origin",
    /// Any other object that belongs to it, and an old address of the origin.
    Linked = "linked",
);

/// A site's host. Hosts are the same in capital and small letters, so it is
/// held in small ones, whatever it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Site(String);

impl Site {
    /// The site at `host`, which may not be empty.
    pub fn new(host: &str) -> Result<Site, NotValid> {
        if host.is_empty() {
            return Err(NotValid { what: "site" });
        }
        Ok(Site(host.to_ascii_lowercase()))
    }

    /// The host, in small letters.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An object in another system, as a read of it said.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteRef {
    /// The adapter's name for the system.
    pub system: String,
    /// The site.
    pub site: Site,
    /// What the object is.
    pub kind: Kind,
    /// The site's own id of the object, which stays when it moves. None when
    /// the site has none or the read did not ask.
    pub stable_id: Option<StableId>,
    /// The key people see. It names the project too, as `owner/name#12`: a
    /// bare `12` is another ticket in each project of a site, and this crate
    /// cannot tell them apart.
    ///
    /// `system` and this key are compared as they are written. Whether
    /// `Owner/Name` and `owner/name` are one project is the site's own rule,
    /// which only its adapter knows, so the caller hands in one spelling.
    /// Without a stable id, two spellings are two objects.
    pub display_key: String,
    /// The object's page.
    pub url: Option<String>,
}

/// A reference a work order holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HeldRef {
    /// The object, as its latest read said.
    pub remote: RemoteRef,
    /// What it is to the work order.
    pub role: Role,
    /// False for an old address of an object that moved on.
    pub live: bool,
    /// When that read was.
    pub verified_at: At,
    /// When the read was that [`Store::take`](crate::Store::take) last made a
    /// change by, at this address.
    pub taken_at: Option<At>,
}
