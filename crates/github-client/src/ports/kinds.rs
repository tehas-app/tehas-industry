//! `Tickets::kinds` on GitHub: the types of issue the project offers.
//!
//! `kinds` reads the project's own list of issue types
//! (`Repository.issueTypes`, the field 1.x's fields pass read with the
//! App's installation token, which asks repository permissions only),
//! pages of a hundred, whole up to `ALL_MAX`: past it `Unread(Cut)`. An
//! organisation's project lists the organisation's types; a person's
//! project lists the types GitHub gives every project (Task, Bug and
//! Feature, as GitHub answered it live). A type turned off is no kind a
//! ticket can be given, and is left out. A type whose name no kind can be
//! (`Kind::named` gives `Unknown`) is left out and reported, once a read,
//! as `Unread(Malformed)` (Decided 120): the read itself stands.

use serde::Deserialize;
use tehas_ports::{ALL_MAX, Got, Kind, Outcome, Unread, Whole};

use super::issue_reads::{Items, Page};

/// The question of a page of the project's types. A project that cannot
/// be seen is answered as any read of it is.
pub(crate) const KINDS: &str = "query($owner: String!, $name: String!, $cursor: String) { repository(owner: $owner, name: $name) { issueTypes(first: 100, after: $cursor) { totalCount pageInfo { hasNextPage endCursor } nodes { name isEnabled } } } }";

/// The project, as the question of the types reads it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Offered {
    #[serde(default)]
    issue_types: Option<Page<TypeNode>>,
}

/// One issue type the project offers.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TypeNode {
    name: String,
    is_enabled: bool,
}

/// The page of types an answer gives. An answer without its page is a
/// page that gives no count, which `paged` reads as `Unread(Malformed)`.
fn types_page(offered: Offered) -> Page<TypeNode> {
    offered.issue_types.unwrap_or(Page {
        total_count: None,
        page_info: None,
        nodes: Vec::new(),
    })
}

impl Items {
    /// The project's types as kinds, in GitHub's order (`kinds`).
    pub(crate) fn kinds_of(&mut self) -> Got<Whole<Kind>> {
        let types = self.paged(KINDS, ALL_MAX, types_page)?;
        let mut kinds = Vec::new();
        let mut left_out = false;
        for t in types.into_iter().filter(|t| t.is_enabled) {
            match Kind::named(&t.name) {
                Kind::Unknown => left_out = true,
                kind if kinds.contains(&kind) => {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                kind => kinds.push(kind),
            }
        }
        if left_out {
            self.h.report(&Outcome::Unread(Unread::Malformed));
        }
        Ok(Whole::new(kinds))
    }
}
