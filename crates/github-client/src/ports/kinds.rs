//! `Tickets::kinds` on GitHub: the types of issue of the project's owner.
//!
//! GitHub keeps issue types on an organisation, so `kinds` reads the
//! types of the organisation that owns the project, pages of a hundred,
//! whole up to `ALL_MAX`: past it `Unread(Cut)`. A project owned by a
//! person has no organisation and so no types: its kinds are an empty
//! whole list, never a failure. A type the organisation turned off is no
//! kind a ticket can be given, and is left out. A type whose name no kind
//! can be (`Kind::named` gives `Unknown`) is left out and reported, once a
//! read, as `Unread(Malformed)` (Decided 120): the read itself stands.

use serde::Deserialize;
use tehas_ports::{ALL_MAX, Got, Kind, Outcome, Unread, Whole};

use super::issue_reads::{Items, Page, PageInfo};

/// The question of a page of the owner's types. The owner is read through
/// the project, so a project that cannot be seen is answered as any read
/// of it is.
pub(crate) const KINDS: &str = "query($owner: String!, $name: String!, $cursor: String) { repository(owner: $owner, name: $name) { owner { __typename ... on Organization { issueTypes(first: 100, after: $cursor) { totalCount pageInfo { hasNextPage endCursor } nodes { name isEnabled } } } } } }";

/// The project, as the question of the types reads it.
#[derive(Deserialize)]
pub(crate) struct Owned {
    owner: Owner,
}

/// The project's owner: an organisation with its page of types, or a
/// person, who has none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    #[serde(rename = "__typename")]
    typename: String,
    #[serde(default)]
    issue_types: Option<Page<TypeNode>>,
}

/// One issue type of the organisation.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TypeNode {
    name: String,
    is_enabled: bool,
}

/// The page of types an answer gives. A person's project has none: one
/// empty last page. An organisation's answer without its page, or an owner
/// of any other type, is a page that gives no count, which `paged` reads
/// as `Unread(Malformed)`.
fn types_page(owned: Owned) -> Page<TypeNode> {
    let none = || Page {
        total_count: None,
        page_info: None,
        nodes: Vec::new(),
    };
    match (owned.owner.typename.as_str(), owned.owner.issue_types) {
        ("Organization", Some(page)) => page,
        ("User", None) => Page {
            total_count: Some(0),
            page_info: Some(PageInfo {
                has_next_page: Some(false),
                ..PageInfo::default()
            }),
            nodes: Vec::new(),
        },
        _ => none(),
    }
}

impl Items {
    /// The owner's types as kinds, in GitHub's order (`kinds`).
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
