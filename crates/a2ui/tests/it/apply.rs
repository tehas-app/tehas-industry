//! The apply order and the refusals: surfaces over their lifetime, the
//! root rules, the data model under its pointers, and the catalog
//! membership that is refused and never dropped.

use a2ui::{Error, Json, Message, Reader};

use crate::conformance::{BASIC, catalog};

fn reader() -> Reader {
    Reader::new(catalog(BASIC))
}

fn apply(reader: &mut Reader, text: &str) -> Result<(), Error> {
    let message = Message::parse(text).expect("the test message parses");
    reader.apply(&message)
}

const ROOT_TEXT: &str = r#"{"version":"1.0","createSurface":{"surfaceId":"s"}}"#;

#[test]
fn surface_ids_are_unique_for_the_lifetime() {
    let mut reader = reader();
    apply(&mut reader, ROOT_TEXT).expect("the first create");
    assert!(matches!(
        apply(&mut reader, ROOT_TEXT),
        Err(Error::Surface(_))
    ));
    apply(
        &mut reader,
        r#"{"version":"1.0","deleteSurface":{"surfaceId":"s"}}"#,
    )
    .expect("the delete");
    assert!(
        matches!(apply(&mut reader, ROOT_TEXT), Err(Error::Surface(_))),
        "a deleted id may not come back"
    );
    assert!(matches!(
        apply(
            &mut reader,
            r#"{"version":"1.0","deleteSurface":{"surfaceId":"s"}}"#
        ),
        Err(Error::Surface(_))
    ));
}

#[test]
fn updates_need_a_surface_that_was_created() {
    let mut reader = reader();
    for text in [
        r#"{"version":"1.0","updateComponents":{"surfaceId":"ghost","components":[{"id":"root","component":"Text","text":"x"}]}}"#,
        r#"{"version":"1.0","updateDataModel":{"surfaceId":"ghost","value":1}}"#,
        r#"{"version":"1.0","deleteSurface":{"surfaceId":"ghost"}}"#,
    ] {
        assert!(
            matches!(apply(&mut reader, text), Err(Error::Surface(_))),
            "an update of a surface nobody created: {text}"
        );
    }
}

#[test]
fn lists_of_a_stream_build_one_tree() {
    // The copied protocol sends the pieces of a tree over several lists
    // and asks the root of the lists of a stream, not of every message:
    // a later list adds its components and takes the ones it names under
    // their ids, in place, and the rest of the tree stands.
    let mut reader = reader();
    apply(
        &mut reader,
        r#"{"version":"1.0","createSurface":{"surfaceId":"s","components":[
            {"id":"root","component":"Text","text":"one"},
            {"id":"side","component":"Text","text":"two"}]}}"#,
    )
    .expect("the first list");
    apply(
        &mut reader,
        r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[
            {"id":"root","component":"Text","text":"one again"},
            {"id":"late","component":"Text","text":"three"}]}}"#,
    )
    .expect("the later list");
    let held: Vec<(&str, &str)> = reader
        .surface("s")
        .expect("the surface")
        .components()
        .expect("a list")
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.properties
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        held,
        [("root", "one again"), ("side", "two"), ("late", "three"),],
        "the tree is the stream: replaced under its ids, kept beside them"
    );
}

#[test]
fn the_root_rules_hold_the_reserved_name_and_unique_ids() {
    let mut reader = reader();
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","createSurface":{"surfaceId":"a","components":[{"id":"root","component":"Surface"}]}}"#
            ),
            Err(Error::Component(_))
        ),
        "Surface is the surface, never a component"
    );
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateComponents":{"surfaceId":"b","components":[{"id":"root","component":"Surface"}]}}"#
            ),
            Err(Error::Surface(_))
        ),
        "the unknown surface is refused before the component is read"
    );
    apply(&mut reader, ROOT_TEXT).expect("the surface");
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"root","component":"Text","text":"a"},{"id":"root","component":"Text","text":"b"}]}}"#
            ),
            Err(Error::Component(_))
        ),
        "ids are unique within the list"
    );
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[]}}"#
            ),
            Err(Error::Data(_))
        ),
        "an empty list arrives as nothing"
    );
}

#[test]
fn an_unknown_component_or_function_names_itself() {
    let mut reader = reader();
    apply(&mut reader, ROOT_TEXT).expect("the surface");
    let error = apply(
        &mut reader,
        r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"x","component":"Nope","text":"x"}]}}"#,
    )
    .expect_err("a component the catalog has is refused, not dropped");
    let Error::Component(reason) = error else {
        panic!("not a component refusal: {error}");
    };
    assert!(reason.contains("Nope"), "{reason}");

    let error = apply(
        &mut reader,
        r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"t","component":"TextField","label":"L","value":"","@checks":[{"condition":{"@call":"nowhere","args":{}},"message":"m"}]}]}}"#,
    )
    .expect_err("a function the catalog has is refused, not dropped");
    let Error::Component(reason) = error else {
        panic!("not a component refusal: {error}");
    };
    assert!(reason.contains("nowhere"), "{reason}");
}

#[test]
fn the_data_model_grows_under_its_pointers() {
    let mut reader = reader();
    apply(
        &mut reader,
        r#"{"version":"1.0","createSurface":{"surfaceId":"s","dataModel":{"a":{"b":1}}}}"#,
    )
    .expect("the create with its model");
    apply(
        &mut reader,
        r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/a/c","value":"new"}}"#,
    )
    .expect("a set beside an existing key");
    assert_eq!(
        at(&model(&reader), "/a/c").and_then(Json::as_str),
        Some("new")
    );
    apply(
        &mut reader,
        r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/a/b","value":null}}"#,
    )
    .expect("a null removes");
    assert!(at(&model(&reader), "/a/b").is_none());
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/a/gone","value":null}}"#
            ),
            Err(Error::Pointer(_))
        ),
        "removing nothing is refused"
    );
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/deep/key","value":1}}"#
            ),
            Err(Error::Pointer(_))
        ),
        "a set builds no way through the model"
    );
    apply(
        &mut reader,
        r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/","value":{"only":true}}}"#,
    )
    .expect("the root path replaces the whole model");
    assert!(at(&model(&reader), "/only").is_some());
    assert!(at(&model(&reader), "/a").is_none());
}

/// The data model of the one surface these cases keep.
fn model(reader: &Reader) -> Json {
    reader
        .surface("s")
        .expect("the surface")
        .data_model()
        .clone()
}

/// An object path read off the data model. These cases name object
/// paths only; the full RFC 6901 grammar is tested beside its source.
fn at<'d>(data: &'d Json, path: &str) -> Option<&'d Json> {
    path.trim_start_matches('/')
        .split('/')
        .try_fold(data, |current, token| current.get(token))
}

#[test]
fn a_data_model_must_be_an_object() {
    let mut reader = reader();
    assert!(matches!(
        apply(
            &mut reader,
            r#"{"version":"1.0","createSurface":{"surfaceId":"s","dataModel":"not an object"}}"#
        ),
        Err(Error::Data(_))
    ));
    apply(&mut reader, ROOT_TEXT).expect("the surface");
    for value in ["1", "\"text\"", "true", "[]", "null"] {
        let text =
            format!(r#"{{"version":"1.0","updateDataModel":{{"surfaceId":"s","value":{value}}}}}"#);
        assert!(
            matches!(apply(&mut reader, &text), Err(Error::Data(_))),
            "a root model of {value} was accepted"
        );
    }
}

#[test]
fn the_agents_call_names_its_catalog_and_its_surface() {
    let mut reader = reader();
    let mut call = |extra: &str, function: &str| {
        let text = format!(
            r#"{{"version":"1.0","callRendererFunction":{{{extra}"functionCallId":"c","callFunction":{{{function}}}}}}}"#
        );
        apply(&mut reader, &text)
    };
    let without_catalog = call("", r#""@call":"required","args":{"value":1}"#);
    assert!(
        matches!(without_catalog, Err(Error::Function(_))),
        "the message demands the catalog: {without_catalog:?}"
    );
    let named = call(
        r#""surfaceId":"ghost","#,
        r#""@call":"required","catalogId":"cat","args":{"value":1}"#,
    );
    assert!(
        matches!(named, Err(Error::Surface(_))),
        "the surface must exist to evaluate in"
    );
}

#[test]
fn system_and_member_rules_reach_the_call() {
    let mut reader = reader();
    apply(&mut reader, ROOT_TEXT).expect("the surface");
    // @index takes no catalogId.
    assert!(
        matches!(
            apply(
                &mut reader,
                r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"sl","component":"Slider","max":10,"value":{"@call":"@index","catalogId":"cat","args":{"offset":1}}}]}}"#,
            ),
            Err(Error::Component(_))
        ),
        "the renderer's own function takes no catalog"
    );
    // openUrl wants a URI, in an action.
    let error = apply(
        &mut reader,
        r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"b","component":"Button","child":"t","action":{"functionCall":{"@call":"openUrl","args":{"url":"not a uri"}}}}]}}"#,
    )
    .expect_err("a plain word is not a URI");
    let Error::Component(reason) = error else {
        panic!("not a component refusal: {error}");
    };
    assert!(reason.contains("URI"), "{reason}");
}

#[test]
fn the_testing_catalog_is_not_the_basic_one() {
    let testing = catalog("testing_catalog.json");
    let mut reader = Reader::new(testing);
    let text = r#"{"version":"1.0","callRendererFunction":{"functionCallId":"c","callFunction":{"@call":"required","catalogId":"cat","args":{"value":{"nested":"object"}}}}}"#;
    let error = apply(&mut reader, text).expect_err("required is not in the testing catalog");
    let Error::Function(reason) = error else {
        panic!("not a function refusal: {error}");
    };
    assert!(reason.contains("required"), "{reason}");
}

#[test]
fn a_deleted_surface_leaves_nothing_behind() {
    let mut reader = reader();
    apply(&mut reader, ROOT_TEXT).expect("the create");
    apply(
        &mut reader,
        r#"{"version":"1.0","deleteSurface":{"surfaceId":"s"}}"#,
    )
    .expect("delete");
    assert!(reader.surface("s").is_none());
}
