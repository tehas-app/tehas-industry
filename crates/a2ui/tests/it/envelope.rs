//! The envelopes: the six kinds, the version tag, the closed keys, and
//! the call and response shapes of the protocol.

use a2ui::{FunctionResponse, Json, Message, Reader};

use crate::conformance::{BASIC, catalog};

fn kind(message: &Message) -> &'static str {
    match message {
        Message::CreateSurface(_) => "CreateSurface",
        Message::UpdateComponents(_) => "UpdateComponents",
        Message::UpdateDataModel(_) => "UpdateDataModel",
        Message::DeleteSurface(_) => "DeleteSurface",
        Message::CallRendererFunction(_) => "CallRendererFunction",
        Message::AgentFunctionResponse(_) => "AgentFunctionResponse",
    }
}

#[test]
fn the_six_kinds_parse() {
    let texts = [
        (
            r#"{"version":"1.0","createSurface":{"surfaceId":"s"}}"#,
            "CreateSurface",
        ),
        (
            r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"root","component":"Text","text":"hi"}]}}"#,
            "UpdateComponents",
        ),
        (
            r#"{"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/a","value":1}}"#,
            "UpdateDataModel",
        ),
        (
            r#"{"version":"1.0","deleteSurface":{"surfaceId":"s"}}"#,
            "DeleteSurface",
        ),
        (
            r#"{"version":"1.0","callRendererFunction":{"functionCallId":"c","callFunction":{"@call":"f","catalogId":"cat"}}}"#,
            "CallRendererFunction",
        ),
        (
            r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","value":true}}"#,
            "AgentFunctionResponse",
        ),
    ];
    for (text, expected) in texts {
        let message = Message::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(kind(&message), expected);
    }
}

#[test]
fn only_version_one_is_read() {
    let error = Message::parse(r#"{"version":"0.9","deleteSurface":{"surfaceId":"s"}}"#)
        .expect_err("an old version is not this protocol");
    assert!(matches!(error, a2ui::Error::Version(_)), "{error}");
}

#[test]
fn the_envelope_is_closed() {
    // Two payload keys at once match no kind.
    assert!(
        Message::parse(
            r#"{"version":"1.0","createSurface":{"surfaceId":"s"},"deleteSurface":{"surfaceId":"s"}}"#
        )
        .is_err()
    );
    // A key the envelope does not know.
    assert!(
        Message::parse(r#"{"version":"1.0","createSurface":{"surfaceId":"s"},"extra":1}"#).is_err()
    );
    // The version is not optional, and the payload neither is one object.
    assert!(Message::parse(r#"{"createSurface":{"surfaceId":"s"}}"#).is_err());
    assert!(
        Message::parse(r#"{"version":"1.0","createSurface":"s"}"#).is_err(),
        "the payload is an object, not a string"
    );
    // A missing required key of a payload.
    assert!(Message::parse(r#"{"version":"1.0","createSurface":{}}"#).is_err());
}

#[test]
fn a_response_carries_exactly_one_of_value_and_error() {
    match Message::parse(
        r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","value":[1,2]}}"#,
    )
    .expect("a value")
    {
        Message::AgentFunctionResponse(FunctionResponse::Returned {
            function_call_id,
            value,
        }) => {
            assert_eq!(function_call_id, "c");
            assert_eq!(value.as_array().expect("an array").len(), 2);
        }
        other => panic!("not a returned response: {other:?}"),
    }
    match Message::parse(
        r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","error":{"code":"E","message":"bad"}}}"#,
    )
    .expect("an error")
    {
        Message::AgentFunctionResponse(FunctionResponse::Failed { error, .. }) => {
            assert_eq!(error.code, "E");
            assert_eq!(error.message, "bad");
        }
        other => panic!("not a failed response: {other:?}"),
    }
    // Both, neither, or an unknown key: none is a response.
    assert!(Message::parse(
        r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","value":1,"error":{"code":"E","message":"m"}}}"#
    )
    .is_err());
    assert!(
        Message::parse(r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c"}}"#)
            .is_err()
    );
    assert!(Message::parse(
        r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","value":1,"extra":1}}"#
    )
    .is_err());
    // The error object is closed and needs both its keys.
    assert!(Message::parse(
        r#"{"version":"1.0","agentFunctionResponse":{"functionCallId":"c","error":{"code":"E"}}}"#
    )
    .is_err());
}

#[test]
fn a_component_keeps_its_catalog_properties_along_the_envelope() {
    let mut reader = Reader::new(catalog(BASIC));
    reader
        .apply(&Message::parse(r#"{"version":"1.0","createSurface":{"surfaceId":"s"}}"#).unwrap())
        .expect("the surface is born");
    reader
        .apply(
            &Message::parse(
                r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"t","component":"Text","text":"hi","@catalogId":"cat"}]}}"#,
            )
            .expect("the update parses"),
        )
        .expect("the update is applied");
    let surface = reader.surface("s").expect("the surface");
    let component = &surface.components().expect("a list")[0];
    assert_eq!(component.id, "t");
    assert_eq!(component.name, "Text");
    assert_eq!(component.catalog_id.as_deref(), Some("cat"));
    assert_eq!(
        component.properties.get("text").and_then(Json::as_str),
        Some("hi")
    );
}
