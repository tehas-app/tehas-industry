//! The view list a part publishes, and the typed shape the workshop reads
//! it into (docs/specs/2026-12-01-ui-layer.md, section 7.2). The list says
//! which views the part offers; the shell draws what the lists declare, so
//! a new view needs no release of the shell.
//!
//! The schema and its sample are `api/view-list.schema.json` and
//! `api/view-list.sample.json`; the test module at the foot of this file
//! holds them to these types. The document is public: plugin builders write
//! against it, so within [`LIST`] a field or a value is only added. The
//! typed shape is `wire`'s `view_list` module, which the status view
//! shares; reading a part's body into it is this module's, and stays
//! the shell (#2098) draws from: the keeper hands it the read lists, so
//! no reader outside this module touches a part's body.
//!
//! Fail closed, per view and per list (rules 3 and 4 of the spec).
//! [`read`] refuses a list of another version, not guessed, and answers
//! the version it holds before it types the shape. A view of a place kind,
//! a `for` value or a source kind this reader does not know is left out
//! and said, the rest of the list kept; a view with a field this shape
//! needs missing or of another type is left out too. `core` among them: the
//! shell's own views are compiled in, so a part's list that names `core`
//! is answered with that view left out and said. A field this shape does
//! not name is not the shape either: that view is left out and said, the
//! rest kept, as the closed schema holds the document.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::time::Duration;

use wire::view_list::{View, hides};

/// The list document's own version. A reader takes only this one.
pub(crate) const LIST: u64 = 1;

/// How often the workshop asks each part for its list.
pub(crate) const POLL: Duration = Duration::from_secs(30);

/// How long one ask may take. A slower part is left out.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(2);

/// The most of a list that is read.
pub(crate) const BODY_MAX: usize = 64 * 1024;

/// How long a kept list survives a run of transport failures, seconds past
/// its last good read, as [`crate::fragment::MAX_AGE`] for fragments: past
/// it a part that stayed unreachable loses its views too, and says so.
pub(crate) const MAX_AGE: i64 = 120;

/// A part's view list, as the part writes it and the workshop reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ViewList {
    /// The list document's version. Only [`LIST`] reads.
    #[serde(deserialize_with = "list_version")]
    pub(crate) list: u64,
    /// The part that wrote the list, as people name it.
    pub(crate) part: String,
    /// The part's own version that wrote the list.
    pub(crate) version: String,
    /// The views the part offers that this reader knows, each with its
    /// place and source.
    pub(crate) views: Vec<View>,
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

/// The document as it arrives: the whole-list fields typed, the views raw,
/// so one bad view is left out and the rest kept. The list version is not
/// among them: [`read`] compares it before it types any of this.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    part: String,
    version: String,
    views: Vec<Value>,
}

/// What a part's list reads into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    /// The list, with only the views this reader knows.
    pub(crate) list: ViewList,
    /// Each view this reader left out, one line saying which and why. The
    /// poller logs these, so a bad view is said and not guessed.
    pub(crate) left_out: Vec<String>,
}

/// Why a whole list is refused. Typed, so the reader of it can tell a
/// version apart from a body that is not a list at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// A list of another version: refused, not guessed.
    Version(u64),
    /// A body that is not a view list.
    Malformed(String),
    /// Kept text that hides: a control or a format character in the part,
    /// the version or a kept view's id, title or source path. The list is
    /// refused whole, as one that is not a list: what is kept must be safe
    /// to print whole, and one such character says the part's text cannot
    /// be trusted to say anything.
    Text,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Version(v) => {
                write!(f, "view-list list {v}, where this reader knows {LIST}")
            }
            Refused::Malformed(why) => write!(f, "view-list: {why}"),
            Refused::Text => write!(f, "view-list: unreadable text"),
        }
    }
}

/// Read a part's list body. A list of another version, or a body that is
/// not a list, is refused whole; the version is compared before the shape
/// is typed. A view of a place kind, a `for` value or a source kind this
/// reader does not know - `core` among them, which a part's list does not
/// name - is left out and said, the rest kept; so is a view with a field
/// this shape needs missing or of another type. Kept text that hides, a
/// control or a format character in the part, the version or a kept view,
/// refuses the whole list: what is kept must be safe to print whole.
pub(crate) fn read(body: &[u8]) -> Result<Read, Refused> {
    let mut value: Value =
        serde_json::from_slice(body).map_err(|e| Refused::Malformed(e.to_string()))?;
    // The version is compared before the shape is typed, so a list of
    // another version that also changed its shape still answers with the
    // version it holds and not as a body that is not a list.
    let given = value
        .get("list")
        .and_then(Value::as_u64)
        .ok_or_else(|| Refused::Malformed("no list version".to_owned()))?;
    if given != LIST {
        return Err(Refused::Version(given));
    }
    // The version is the reader's, not the shape's: it is out of the
    // document before the closed shape types the rest of it.
    if let Some(map) = value.as_object_mut() {
        map.remove("list");
    }
    let wire: Wire =
        serde_json::from_value(value).map_err(|e| Refused::Malformed(e.to_string()))?;
    let mut views = Vec::new();
    let mut left_out = Vec::new();
    for (n, v) in wire.views.into_iter().enumerate() {
        let named = v
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("view {n}"));
        match serde_json::from_value::<View>(v) {
            Ok(view) => views.push(view),
            Err(e) => left_out.push(format!("{named}: {e}")),
        }
    }
    // Fail closed on text the log would have to hide: one character in
    // the kept text says the part's words cannot be trusted whole, and
    // the list is refused like one that is not a list at all. Text of a
    // view that failed to type is not kept text; it is only ever logged
    // escaped, as a left-out line.
    if std::iter::once(wire.part.as_str())
        .chain(std::iter::once(wire.version.as_str()))
        .chain(
            views
                .iter()
                .flat_map(|v| [v.id.as_str(), v.title.as_str(), v.source.path.as_str()]),
        )
        .any(hides)
    {
        return Err(Refused::Text);
    }
    Ok(Read {
        list: ViewList {
            list: LIST,
            part: wire.part,
            version: wire.version,
            views,
        },
        left_out,
    })
}

#[cfg(test)]
mod tests {
    use super::{LIST, Refused, ViewList, read};
    use serde_json::{Value, json};
    use testing::check;
    use wire::view_list::{Audience, PlaceKind, SourceKind};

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
        assert_eq!(list.part, settings::view::annex::NAME);
        assert_eq!(list.views[0].place.kind, PlaceKind::FactoryTab);
        assert_eq!(list.views[0].source.kind, SourceKind::Surface);
        assert_eq!(list.views[0].audience, Audience::RepositoryReaders);
        assert_eq!(
            serde_json::to_value(&list).unwrap(),
            serde_json::from_str::<Value>(SAMPLE).expect("sample")
        );
    }

    /// A list of another version is refused whole, typed, not guessed.
    #[test]
    fn a_list_of_another_version_is_refused_whole() {
        for other in [0, 2] {
            let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
            v["list"] = other.into();
            let body = serde_json::to_vec(&v).unwrap();
            assert!(
                matches!(read(&body), Err(Refused::Version(got)) if got == other),
                "list {other} read"
            );
        }
        for body in [b"not a list at all".as_slice(), b"{".as_slice()] {
            assert!(matches!(read(body), Err(Refused::Malformed(_))));
        }
        // A list of another version that also changed its shape still
        // answers with the version it holds, not as a malformed body.
        let mut changed = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        changed["list"] = 2.into();
        changed.as_object_mut().unwrap().remove("part");
        let body = serde_json::to_vec(&changed).unwrap();
        assert!(
            matches!(read(&body), Err(Refused::Version(2))),
            "a changed list 2 did not answer its version"
        );
    }

    /// Rule 3 of the spec, per view: a view with a place kind, a `for`
    /// value or a source kind this reader does not know - `core` among
    /// them - is left out and said, and the rest of the list is kept.
    #[test]
    fn a_bad_view_is_left_out_and_the_rest_is_kept() {
        let sample = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        let good = || sample["views"][0].clone();
        let mut v = sample.clone();
        let mut bad_kind = good();
        bad_kind["id"] = "bad-kind".into();
        bad_kind["place"] = json!({"kind": "sidebar", "order": 1});
        let mut bad_for = good();
        bad_for["id"] = "bad-for".into();
        bad_for["for"] = "everyone signed in".into();
        let mut names_core = good();
        names_core["id"] = "names-core".into();
        names_core["source"]["kind"] = "core".into();
        let mut unnamed = good();
        unnamed["id"] = "".into();
        unnamed["source"]["kind"] = "stream".into();
        let mut second = good();
        second["id"] = "second".into();
        let mut extra = good();
        extra["id"] = "extra-field".into();
        extra["colour"] = Value::Bool(true);
        v["views"] = json!([
            bad_kind,
            bad_for,
            names_core,
            unnamed,
            good(),
            second,
            extra
        ]);
        let body = serde_json::to_vec(&v).unwrap();
        let read = read(&body).expect("the list reads");
        assert_eq!(read.list.views.len(), 2, "kept: {:?}", read.list.views);
        assert_eq!(read.list.views[0].id, "room");
        assert_eq!(read.list.views[1].id, "second");
        assert_eq!(read.left_out.len(), 5, "said: {:?}", read.left_out);
        // The tolerant reader is closed: a field the shape does not name
        // is not the shape, as the closed schema holds the document.
        assert!(
            read.left_out[4].starts_with("extra-field")
                && read.left_out[4].contains("unknown field"),
            "{}",
            read.left_out[4]
        );
        assert!(
            read.left_out[0].starts_with("bad-kind"),
            "{}",
            read.left_out[0]
        );
        assert!(read.left_out[0].contains("sidebar"), "{}", read.left_out[0]);
        assert!(
            read.left_out[1].starts_with("bad-for"),
            "{}",
            read.left_out[1]
        );
        assert!(
            read.left_out[2].starts_with("names-core"),
            "{}",
            read.left_out[2]
        );
        assert!(read.left_out[2].contains("core"), "{}", read.left_out[2]);
        assert!(
            read.left_out[3].starts_with("view 3"),
            "{}",
            read.left_out[3]
        );
    }

    /// The closed shape holds to its depth: a field the document does not
    /// name inside a place or a source is not the shape, and the view is
    /// left out and said, as one with a field of its own unnamed.
    #[test]
    fn a_field_inside_a_place_or_a_source_leaves_the_view_out() {
        let sample = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        let mut v = sample.clone();
        let mut bad_place = sample["views"][0].clone();
        bad_place["id"] = "bad-place".into();
        bad_place["place"]["orderx"] = 1.into();
        let mut bad_source = sample["views"][0].clone();
        bad_source["id"] = "bad-source".into();
        bad_source["source"]["kindx"] = "surface".into();
        v["views"] = json!([bad_place, bad_source]);
        let body = serde_json::to_vec(&v).unwrap();
        let read = read(&body).expect("the list reads");
        assert!(read.list.views.is_empty(), "kept: {:?}", read.list.views);
        assert_eq!(read.left_out.len(), 2, "said: {:?}", read.left_out);
        assert!(
            read.left_out[0].starts_with("bad-place") && read.left_out[0].contains("unknown field"),
            "{}",
            read.left_out[0]
        );
        assert!(
            read.left_out[1].starts_with("bad-source")
                && read.left_out[1].contains("unknown field"),
            "{}",
            read.left_out[1]
        );
    }

    /// A field the closed document does not name at its top says the body
    /// is not a list at all: the whole list is refused, as one of another
    /// version is.
    #[test]
    fn a_field_at_the_top_of_the_document_refuses_the_list() {
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["extra"] = true.into();
        assert!(
            matches!(
                read(&serde_json::to_vec(&v).unwrap()),
                Err(Refused::Malformed(_))
            ),
            "a top-level field outside the document read"
        );
    }

    /// Fail closed on text the log would have to hide: a control or a
    /// format character in the part, the version or a kept view's id,
    /// title or source path refuses the whole list, not one view left
    /// out. What is kept must be safe to print whole.
    #[test]
    fn text_that_hides_refuses_the_whole_list() {
        fn assert_hides(body: &[u8]) {
            assert!(
                matches!(read(body), Err(Refused::Text)),
                "hiding text read as it is: {}",
                String::from_utf8_lossy(body)
            );
        }
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["part"] = "o\u{202e}beya".into();
        assert_hides(&serde_json::to_vec(&v).unwrap());
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["version"] = "1.0\u{7}".into();
        assert_hides(&serde_json::to_vec(&v).unwrap());
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["views"][0]["id"] = "roo\u{200b}m".into();
        assert_hides(&serde_json::to_vec(&v).unwrap());
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["views"][0]["title"] = "Roo\u{2066}m".into();
        assert_hides(&serde_json::to_vec(&v).unwrap());
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["views"][0]["source"]["path"] = "/o\u{7f}beya/{factory}".into();
        assert_hides(&serde_json::to_vec(&v).unwrap());
    }

    /// The rule is about kept text alone: a view that fails to type for
    /// another reason hides nothing by itself, it is left out and said,
    /// its line escaped where it is logged.
    #[test]
    fn hiding_text_in_a_view_that_does_not_type_leaves_it_out_said() {
        let mut v = serde_json::from_str::<Value>(SAMPLE).expect("sample");
        v["views"].as_array_mut().unwrap().push(json!({
            "id": "b\u{202e}ad",
            "title": "B\u{200b}ad",
            "place": {"kind": "sidebar", "order": 1},
            "source": {"kind": "surface", "path": "/x\u{7}"},
            "for": "admins",
        }));
        let body = serde_json::to_vec(&v).unwrap();
        let read = read(&body).expect("the list reads: the hiding view is not kept");
        assert_eq!(read.list.views.len(), 1, "kept: {:?}", read.list.views);
        assert_eq!(read.left_out.len(), 1, "said: {:?}", read.left_out);
    }
}
