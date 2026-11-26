//! The shapes GitHub's REST and GraphQL answers carry, and the bodies we
//! send, held once for the modules that write and read them.
//!
//! Each of these was declared in every module that used it, serde attributes
//! and all. The shapes are the wire's, not a module's business: the write of
//! a label and the read of its answer agree because they name the same
//! thing here, not because two copies were kept alike by hand.
//!
//! The reads of an issue (`issue_reads`) keep their own `PageInfo` and
//! `Who`, which carry optional fields the pages there answer with; and
//! `board`'s `ListedFile` keeps its own, which names `path` where this
//! module's file names `filename`.

use serde::{Deserialize, Serialize};

/// GitHub's answer to a comment made, or a label made.
#[derive(Deserialize)]
pub(crate) struct Made {
    pub(crate) id: u64,
    pub(crate) html_url: String,
}

/// GitHub's answer to an issue's or a pull request's state set.
#[derive(Deserialize)]
pub(crate) struct StateSet {
    pub(crate) state: String,
}

/// The body of a state set: which state, and why it closes, when it does.
#[derive(Serialize)]
pub(crate) struct StateBody<'a> {
    pub(crate) state: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) state_reason: Option<&'a str>,
}

/// The body of a label put on an issue or a pull request.
#[derive(Serialize)]
pub(crate) struct LabelsBody<'a> {
    pub(crate) labels: [&'a str; 1],
}

/// The body of a comment made.
#[derive(Serialize)]
pub(crate) struct CommentBody<'a> {
    pub(crate) body: &'a str,
}

/// The body of a pull request's or an issue's edit: only what changes.
#[derive(Serialize)]
pub(crate) struct EditBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<&'a str>,
}

/// The page cursor a GraphQL list answer carries.
#[derive(Deserialize)]
pub(crate) struct PageInfo {
    #[serde(rename = "hasNextPage")]
    pub(crate) more: bool,
    #[serde(rename = "endCursor")]
    pub(crate) cursor: Option<String>,
}

/// A person a GraphQL answer names: a commenter, an author, an editor.
#[derive(Deserialize)]
pub(crate) struct Who {
    #[serde(rename = "__typename")]
    pub(crate) kind: String,
    pub(crate) login: String,
    #[serde(rename = "databaseId", default)]
    pub(crate) id: Option<u64>,
}

/// A file as GitHub's REST list of a change's files answers it.
#[derive(Deserialize)]
pub(crate) struct RestFile {
    pub(crate) filename: String,
    pub(crate) additions: u32,
    pub(crate) deletions: u32,
}
