//! The view list a part publishes, and the typed shape the workshop reads
//! it into (docs/specs/2026-12-01-ui-layer.md, section 7.2). The list says
//! which views the part offers; the shell draws what the lists declare, so
//! a new view needs no release of the shell.
//!
//! The schema and its sample are `api/view-list.schema.json` and
//! `api/view-list.sample.json`; the test that holds them to these types is
//! `tests/it/view_list.rs`. The document is public: plugin builders write
//! against it, so within [`LIST`] a field or a value is only added.
//!
//! Fail closed: a list of another version is refused, not guessed. A view
//! of a place kind or a for value this reader does not know is refused too,
//! and the reader of a list leaves that view out and says so (rule 3 of the
//! spec). A field this shape does not name is ignored, the tolerant reader.

use serde::{Deserialize, Deserializer, Serialize};

/// The list document's own version. A reader takes only this one.
pub const LIST: u64 = 1;

/// A part's view list, as the part writes it and the workshop reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewList {
    /// The list document's version. Only [`LIST`] reads.
    #[serde(deserialize_with = "list_version")]
    pub list: u64,
    /// The part that wrote the list, as people name it.
    pub part: String,
    /// The part's own version that wrote the list.
    pub version: String,
    /// The views the part offers, each with its place and source.
    pub views: Vec<View>,
}

/// One view a part offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// Names the view within its part's list.
    pub id: String,
    /// The label the shell shows for the view.
    pub title: String,
    /// Where the view sits.
    pub place: Place,
    /// Where the view's content comes from.
    pub source: Source,
    /// Who may see the view. The source checks again, as rule 5 of the
    /// spec says.
    #[serde(rename = "for")]
    pub audience: Audience,
}

/// Where a view sits, and its place among the views of that kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub kind: PlaceKind,
    /// Smaller first.
    pub order: u64,
}

/// The places the shell knows. A kind outside this set is refused at read,
/// never guessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceKind {
    /// The shell's menu.
    Menu,
    /// A tab of a factory.
    FactoryTab,
    /// A ticket.
    Ticket,
    /// The landing page.
    Landing,
}

/// Where a view's content comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub kind: SourceKind,
    /// For a surface where on the part's API the stream is, for a plugin
    /// where its files are. `{factory}` stands for the factory's name.
    pub path: String,
}

/// The three kinds of source (section 7.1 of the spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    /// Industry's own templates and islands. A part's list does not name
    /// it; the core's views are compiled in.
    Core,
    /// An A2UI v1.0 stream from the part's API, drawn by the shell's
    /// renderer and catalog.
    Surface,
    /// A plugin's framed view on its own origin, under plugin standard v3
    /// section 9.
    Plugin,
}

/// Who may see a view. One value per view; the source checks again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Audience {
    /// Everyone signed in.
    SignedIn,
    /// Those who may read the factory's repository.
    RepositoryReaders,
    /// The instance's admins.
    Admins,
}

/// `list` as a reader takes it: [`LIST`], or an error that names the version.
fn list_version<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let v = u64::deserialize(d)?;
    if v == LIST {
        Ok(v)
    } else {
        Err(serde::de::Error::custom(format!(
            "view-list list {v}, where this reader knows {LIST}"
        )))
    }
}
