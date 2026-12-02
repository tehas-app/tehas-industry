//! The view list a part publishes, and the typed shape the workshop reads
//! it into (docs/specs/2026-12-01-ui-layer.md, section 7.2). The list says
//! which views the part offers; the shell draws what the lists declare, so
//! a new view needs no release of the shell.
//!
//! The schema and its sample are `api/view-list.schema.json` and
//! `api/view-list.sample.json`; the test module at the foot of this file
//! holds them to these types. The document is public: plugin builders write
//! against it, so within [`LIST`] a field or a value is only added. The
//! module is `pub(crate)` until the shell (#2098) reads the lists from
//! outside the workshop.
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

#[cfg(test)]
mod tests {
    use super::{Audience, LIST, PlaceKind, SourceKind, ViewList};
    use serde_json::{Value, json};
    use testing::schema::check;

    const SCHEMA: &str = include_str!("../../../api/view-list.schema.json");
    const SAMPLE: &str = include_str!("../../../api/view-list.sample.json");

    #[test]
    fn the_sample_is_valid() {
        let v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        let schema = serde_json::from_str::<Value>(SCHEMA).expect("schema");
        let errors = check(&schema, &v);
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        assert_eq!(v["list"], LIST);
    }

    /// The check is not one that passes everything: a field the schema does
    /// not name, another version, a missing field, and a place kind or a
    /// for value outside the closed sets each fail it.
    #[test]
    fn the_schema_refuses_what_is_not_the_list() {
        let schema = serde_json::from_str::<Value>(SCHEMA).expect("schema");

        let mut extra = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        extra["views"][0]["new"] = Value::Bool(true);
        assert!(!check(&schema, &extra).is_empty(), "extra passed");

        let mut other = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        other["list"] = 2.into();
        assert!(!check(&schema, &other).is_empty(), "other passed");

        let mut lacks = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        lacks["views"][0].as_object_mut().unwrap().remove("for");
        assert!(!check(&schema, &lacks).is_empty(), "lacks passed");

        let mut kind = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        kind["views"][0]["place"]["kind"] = "sidebar".into();
        assert!(!check(&schema, &kind).is_empty(), "kind passed");

        let mut audience = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        audience["views"][0]["for"] = "everyone signed in".into();
        assert!(!check(&schema, &audience).is_empty(), "audience passed");
    }

    /// Every field of the sample goes through the typed shape and comes out
    /// as it went in.
    #[test]
    fn the_reader_round_trips_the_sample() {
        let list: ViewList = serde_json::from_str(SAMPLE).expect("a list");
        assert_eq!(list.part, "obeya");
        assert_eq!(list.views[0].place.kind, PlaceKind::FactoryTab);
        assert_eq!(list.views[0].source.kind, SourceKind::Surface);
        assert_eq!(list.views[0].audience, Audience::RepositoryReaders);
        assert_eq!(
            serde_json::to_value(&list).unwrap(),
            serde_json::from_str::<Value>(SAMPLE).expect("sample")
        );
    }

    /// A reader takes only its version and its kinds, naming what it refused.
    #[test]
    fn a_reader_takes_only_what_it_knows() {
        for other in [0, 2] {
            let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
            v["list"] = other.into();
            let e = serde_json::from_value::<ViewList>(v)
                .unwrap_err()
                .to_string();
            assert!(e.contains(&format!("view-list list {other}")), "{e}");
        }
        let mut kind = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        kind["views"][0]["place"] = json!({"kind": "sidebar", "order": 1});
        assert!(
            serde_json::from_value::<ViewList>(kind).is_err(),
            "a place kind outside the set read"
        );
        let mut audience = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        audience["views"][0]["for"] = "everyone signed in".into();
        assert!(
            serde_json::from_value::<ViewList>(audience).is_err(),
            "a for value outside the set read"
        );
    }
}
