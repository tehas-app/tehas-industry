//! The six agent-to-renderer messages of A2UI v1.0, typed after the
//! copied protocol documents in `api/a2ui/` (`agent_to_renderer.json` and
//! `common_types.json`). The wire shapes are private, as in `json.rs`;
//! what the crate hands out is typed. Each message is a version tag and
//! one payload key, so the six kinds are one untagged enum with each
//! variant closed to its own keys.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::json::Json;
use crate::reader::Error;

/// The version every message of this protocol carries.
pub const VERSION: &str = "1.0";

/// One message of the agent-to-renderer stream.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A new surface, with its catalog, its first components and its
    /// first data model.
    CreateSurface(CreateSurface),
    /// A new component list for an existing surface.
    UpdateComponents(UpdateComponents),
    /// A piece of the data model of an existing surface.
    UpdateDataModel(UpdateDataModel),
    /// A surface is gone.
    DeleteSurface(DeleteSurface),
    /// A function the renderer is to run on the agent's behalf.
    CallRendererFunction(CallRendererFunction),
    /// The return of a function the agent ran.
    AgentFunctionResponse(FunctionResponse),
}

impl Message {
    /// One message from its JSON text. Anything that is not exactly one
    /// of the six kinds, at version 1.0, with no key the envelope does
    /// not know, is refused here.
    pub fn parse(text: &str) -> Result<Message, Error> {
        // The untagged enum picks the kind and the wire forms read the
        // fields, but serde lets a payload carry keys its form does not
        // name from inside an untagged enum, so the closed envelopes are
        // also held here, on the datum.
        let datum: Json = serde_json::from_str(text).map_err(|e| Error::Parse(e.to_string()))?;
        closed(&datum)?;
        let wire: Wire = serde_json::from_str(text).map_err(|e| Error::Parse(e.to_string()))?;
        match wire {
            Wire::Create { version, body } => {
                same_version(&version)?;
                Ok(Message::CreateSurface(CreateSurface {
                    surface_id: body.surface_id,
                    catalog_id: body.catalog_id,
                    send_data_model: body.send_data_model.unwrap_or(false),
                    components: body.components,
                    data_model: body.data_model,
                    metadata: body.metadata,
                }))
            }
            Wire::Update { version, body } => {
                same_version(&version)?;
                Ok(Message::UpdateComponents(UpdateComponents {
                    surface_id: body.surface_id,
                    components: body.components,
                }))
            }
            Wire::Data { version, body } => {
                same_version(&version)?;
                Ok(Message::UpdateDataModel(UpdateDataModel {
                    surface_id: body.surface_id,
                    path: body.path,
                    value: body.value,
                }))
            }
            Wire::Delete { version, body } => {
                same_version(&version)?;
                Ok(Message::DeleteSurface(DeleteSurface {
                    surface_id: body.surface_id,
                }))
            }
            Wire::Call { version, body } => {
                same_version(&version)?;
                Ok(Message::CallRendererFunction(CallRendererFunction {
                    surface_id: body.surface_id,
                    function_call_id: body.function_call_id,
                    call: FunctionCall::from(body.call),
                }))
            }
            Wire::Respond { version, body } => {
                same_version(&version)?;
                Ok(Message::AgentFunctionResponse(body.into_response()?))
            }
        }
    }
}

fn same_version(version: &str) -> Result<(), Error> {
    if version == VERSION {
        Ok(())
    } else {
        Err(Error::Version(format!(
            "version {version} is not {VERSION}"
        )))
    }
}

/// The tag every message carries.
const KEY_VERSION: &str = "version";
/// The six payload keys: a message carries exactly one.
const KINDS: [&str; 6] = [
    "createSurface",
    "updateComponents",
    "updateDataModel",
    "deleteSurface",
    "callRendererFunction",
    "agentFunctionResponse",
];
const KEY_METADATA: &str = "metadata";
const KEY_COMPONENTS: &str = "components";
const KEY_CALL_FUNCTION: &str = "callFunction";
const KEY_ERROR: &str = "error";
const KEY_EXTENSIONS: &str = "extensions";

/// The keys one payload may carry, beside the version tag.
fn payload_keys(kind: &str) -> &'static [&'static str] {
    match kind {
        "createSurface" => &[
            "surfaceId",
            "catalogId",
            "sendDataModel",
            "components",
            "dataModel",
            "metadata",
        ],
        "updateComponents" => &["surfaceId", "components"],
        "updateDataModel" => &["surfaceId", "path", "value"],
        "deleteSurface" => &["surfaceId"],
        "callRendererFunction" => &["surfaceId", "functionCallId", "callFunction"],
        _ => &["functionCallId", "value", "error"],
    }
}

/// The closed envelopes, read off the datum: one payload key, nothing
/// the envelope or a closed block does not name. The blocks serde cannot
/// close from inside an untagged enum, the payload itself, `metadata`,
/// `callFunction`, `error` and a component's `@metadata`, are closed
/// here.
fn closed(datum: &Json) -> Result<(), Error> {
    let fields = datum
        .as_object()
        .ok_or_else(|| Error::Parse("a message is not an object".to_string()))?;
    let kinds: Vec<&String> = fields
        .keys()
        .filter(|key| KINDS.contains(&key.as_str()))
        .collect();
    if kinds.len() != 1 {
        return Err(Error::Parse(format!(
            "a message carries exactly one of the six payloads, not {}",
            kinds.len()
        )));
    }
    for key in fields.keys() {
        if key != KEY_VERSION && !KINDS.contains(&key.as_str()) {
            return Err(Error::Parse(format!("the envelope does not know {key}")));
        }
    }
    let kind = kinds[0].as_str();
    let payload = fields
        .get(kind)
        .and_then(Json::as_object)
        .ok_or_else(|| Error::Parse(format!("{kind} is not an object")))?;
    let allowed = payload_keys(kind);
    for key in payload.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(Error::Parse(format!("{kind} does not know {key}")));
        }
    }
    if let Some(metadata) = payload.get(KEY_METADATA) {
        closed_object(metadata, &[KEY_EXTENSIONS], KEY_METADATA)?;
    }
    if let Some(call) = payload.get(KEY_CALL_FUNCTION) {
        closed_object(call, &["@call", "catalogId", "args"], KEY_CALL_FUNCTION)?;
    }
    if let Some(error) = payload.get(KEY_ERROR) {
        closed_object(error, &["code", "message"], KEY_ERROR)?;
    }
    if let Some(components) = payload.get(KEY_COMPONENTS).and_then(Json::as_array) {
        for component in components {
            if let Some(metadata) = component.get("@metadata") {
                closed_object(metadata, &[KEY_EXTENSIONS], "@metadata")?;
            }
        }
    }
    Ok(())
}

/// An object holding no key beyond the named ones.
fn closed_object(data: &Json, allowed: &[&str], what: &str) -> Result<(), Error> {
    let fields = data
        .as_object()
        .ok_or_else(|| Error::Parse(format!("{what} is not an object")))?;
    for key in fields.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(Error::Parse(format!("{what} does not know {key}")));
        }
    }
    Ok(())
}

/// A new surface. Its components and data model may come inline or in
/// later messages; the reader holds both once they have arrived.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateSurface {
    pub(crate) surface_id: String,
    pub(crate) catalog_id: Option<String>,
    pub(crate) send_data_model: bool,
    pub(crate) components: Option<Vec<Component>>,
    pub(crate) data_model: Option<Json>,
    pub(crate) metadata: Option<Metadata>,
}

/// A new component list for an existing surface. The lists of a stream
/// build one tree: a list adds its components and takes the ones it
/// names under their ids, and the copied protocol asks the root of the
/// lists of a stream, not of every message.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateComponents {
    pub(crate) surface_id: String,
    pub(crate) components: Vec<Component>,
}

/// A piece of the data model of an existing surface. A value of `Null`
/// at a path removes what the path names.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateDataModel {
    pub(crate) surface_id: String,
    pub(crate) path: Option<String>,
    pub(crate) value: Json,
}

/// A surface to delete.
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteSurface {
    pub(crate) surface_id: String,
}

/// A function call the renderer is to run. A call of this kind names its
/// catalog: the reader refuses one without a `catalogId`.
#[derive(Debug, Clone, PartialEq)]
pub struct CallRendererFunction {
    pub surface_id: Option<String>,
    pub function_call_id: String,
    pub call: FunctionCall,
}

/// The return of a function call: exactly one of a value or an error.
#[derive(Debug, Clone, PartialEq)]
pub enum FunctionResponse {
    /// The function returned.
    Returned {
        function_call_id: String,
        value: Json,
    },
    /// The function failed.
    Failed {
        function_call_id: String,
        error: FunctionError,
    },
}

/// The failure a function response carries.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionError {
    pub code: String,
    pub message: String,
}

/// A component of a surface: the envelope keys the protocol fixes, and
/// the properties the catalog defines for this kind of component, which
/// the reader checks and the drawing reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Component {
    pub id: String,
    #[serde(rename = "@catalogId")]
    pub catalog_id: Option<String>,
    #[serde(rename = "@accessibility")]
    pub accessibility: Option<Json>,
    #[serde(rename = "@metadata")]
    pub metadata: Option<Metadata>,
    #[serde(rename = "component")]
    pub name: String,
    #[serde(flatten)]
    pub properties: BTreeMap<String, Json>,
}

/// Optional metadata, surface-level or component-level: extensions
/// under UAX #31 keys, and nothing else.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub extensions: Option<BTreeMap<String, Json>>,
}

/// A function call: the name, an optional catalog override, and optional
/// arguments. Only these three keys have a place in it.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionCall {
    pub call: String,
    pub catalog_id: Option<String>,
    pub args: Option<Json>,
}

impl FunctionCall {
    /// A function call from a datum, refusing any key beyond `@call`,
    /// `catalogId` and `args`.
    pub(crate) fn parse(data: &Json) -> Result<FunctionCall, Error> {
        from_data::<FunctionCallWire>(data).map(FunctionCall::from)
    }
}

/// The children of a container: a static list of component ids, or a
/// template that draws one component per item of a data model list.
#[derive(Debug, Clone, PartialEq)]
pub enum ChildList {
    Ids(Vec<String>),
    Template { component_id: String, path: String },
}

impl ChildList {
    /// A child list from a datum: an array of ids, or a template with a
    /// `componentId` and a `path`, and nothing else.
    pub(crate) fn parse(data: &Json) -> Result<ChildList, Error> {
        from_data::<ChildListWire>(data).map(ChildList::from)
    }
}

/// Parse a typed form out of a datum by its wire deserializers.
fn from_data<T: DeserializeOwned>(data: &Json) -> Result<T, Error> {
    let text = serde_json::to_string(data).map_err(|e| Error::Parse(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| Error::Parse(e.to_string()))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Wire {
    Create {
        version: String,
        #[serde(rename = "createSurface")]
        body: CreateWire,
    },
    Update {
        version: String,
        #[serde(rename = "updateComponents")]
        body: UpdateComponentsWire,
    },
    Data {
        version: String,
        #[serde(rename = "updateDataModel")]
        body: UpdateDataModelWire,
    },
    Delete {
        version: String,
        #[serde(rename = "deleteSurface")]
        body: DeleteWire,
    },
    Call {
        version: String,
        #[serde(rename = "callRendererFunction")]
        body: CallWire,
    },
    Respond {
        version: String,
        #[serde(rename = "agentFunctionResponse")]
        body: ResponseWire,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateWire {
    #[serde(rename = "surfaceId")]
    surface_id: String,
    #[serde(rename = "catalogId")]
    catalog_id: Option<String>,
    #[serde(rename = "sendDataModel")]
    send_data_model: Option<bool>,
    components: Option<Vec<Component>>,
    #[serde(rename = "dataModel")]
    data_model: Option<Json>,
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateComponentsWire {
    #[serde(rename = "surfaceId")]
    surface_id: String,
    components: Vec<Component>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateDataModelWire {
    #[serde(rename = "surfaceId")]
    surface_id: String,
    path: Option<String>,
    value: Json,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteWire {
    #[serde(rename = "surfaceId")]
    surface_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallWire {
    #[serde(rename = "surfaceId")]
    surface_id: Option<String>,
    #[serde(rename = "functionCallId")]
    function_call_id: String,
    #[serde(rename = "callFunction")]
    call: FunctionCallWire,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionCallWire {
    #[serde(rename = "@call")]
    call: String,
    #[serde(rename = "catalogId")]
    catalog_id: Option<String>,
    args: Option<Json>,
}

impl From<FunctionCallWire> for FunctionCall {
    fn from(wire: FunctionCallWire) -> FunctionCall {
        FunctionCall {
            call: wire.call,
            catalog_id: wire.catalog_id,
            args: wire.args,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ChildListWire {
    Ids(Vec<String>),
    Template(ChildTemplateWire),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChildTemplateWire {
    #[serde(rename = "componentId")]
    component_id: String,
    path: String,
}

impl From<ChildListWire> for ChildList {
    fn from(wire: ChildListWire) -> ChildList {
        match wire {
            ChildListWire::Ids(ids) => ChildList::Ids(ids),
            ChildListWire::Template(template) => ChildList::Template {
                component_id: template.component_id,
                path: template.path,
            },
        }
    }
}

/// The response wire form. A response carries exactly one of `value`
/// and `error`: the closed struct admits no other key, and
/// `into_response` refuses both and neither.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResponseWire {
    #[serde(rename = "functionCallId")]
    function_call_id: String,
    value: Option<Json>,
    error: Option<FunctionError>,
}

impl ResponseWire {
    fn into_response(self) -> Result<FunctionResponse, Error> {
        match (self.value, self.error) {
            (Some(value), None) => Ok(FunctionResponse::Returned {
                function_call_id: self.function_call_id,
                value,
            }),
            (None, Some(error)) => Ok(FunctionResponse::Failed {
                function_call_id: self.function_call_id,
                error,
            }),
            (Some(_), Some(_)) => Err(Error::Parse(
                "a function response carries a value or an error, not both".to_string(),
            )),
            (None, None) => Err(Error::Parse(
                "a function response carries neither a value nor an error".to_string(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ChildList, FunctionCall, Json};

    fn datum(text: &str) -> Json {
        serde_json::from_str(text).expect("the test datum parses")
    }

    #[test]
    fn a_function_call_has_three_keys_and_optional_args() {
        let bare = FunctionCall::parse(&datum(r#"{"@call":"f"}"#)).expect("args are optional");
        assert_eq!(bare.call, "f");
        assert!(bare.args.is_none());
        let with = FunctionCall::parse(&datum(r#"{"@call":"f","catalogId":"cat","args":{"a":1}}"#))
            .expect("the three keys are the shape");
        assert_eq!(with.catalog_id.as_deref(), Some("cat"));
        assert!(with.args.is_some());
        // Anything else, `returnType` among them, is not a call.
        assert!(FunctionCall::parse(&datum(r#"{"@call":"f","returnType":"string"}"#)).is_err());
        assert!(FunctionCall::parse(&datum(r#"{"@call":"f","extra":1}"#)).is_err());
        assert!(FunctionCall::parse(&datum(r#"{"call":"f"}"#)).is_err());
        FunctionCall::parse(&datum(r#"{"@call":"f","args":"a string"}"#))
            .expect("args are a datum the reader judges, not the envelope");
    }

    #[test]
    fn a_child_list_is_ids_or_a_template() {
        match ChildList::parse(&datum(r#"["a","b"]"#)).expect("a list of ids") {
            ChildList::Ids(ids) => assert_eq!(ids, ["a", "b"]),
            other => panic!("not ids: {other:?}"),
        }
        match ChildList::parse(&datum(r#"{"componentId":"t","path":"/items"}"#))
            .expect("a template")
        {
            ChildList::Template { component_id, path } => {
                assert_eq!(component_id, "t");
                assert_eq!(path, "/items");
            }
            other => panic!("not a template: {other:?}"),
        }
        assert!(ChildList::parse(&datum(r#"{"componentId":"t"}"#)).is_err());
        assert!(ChildList::parse(&datum(r#"{"componentId":"t","path":"/i","extra":1}"#)).is_err());
        assert!(ChildList::parse(&datum(r#"["a",1]"#)).is_err());
    }
}
