//! The reader: what the messages do, and what the reader refuses.
//!
//! A surface is created once and kept until deleted; its id may not come
//! back, not even after the delete, because ids are unique for the
//! renderer's lifetime. An update that names no surface it created is
//! refused. A component must be a kind the catalog declares, and a
//! function call a function the catalog declares or the renderer's own
//! `@index`; both, when absent, are refused with their name, never
//! dropped. The catalog and the copied protocol documents are the one
//! owner of every shape: the checks here read the schema data of the
//! catalog and of `api/a2ui/common_types.json` (embedded at compile
//! time, fetched by nothing at run time) rather than restating them.
//! Only two shapes are checked by hand: the function call, which only
//! the reader can judge against its catalog, and the extension key.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::OnceLock;

use crate::json::Json;
use crate::message::{
    CallRendererFunction, ChildList, Component, CreateSurface, DeleteSurface, FunctionCall,
    Message, Metadata, UpdateComponents, UpdateDataModel,
};
use crate::pointer;

/// The copied common types, embedded so the reader fetches nothing.
const COMMON_TYPES: &str = include_str!("../../../api/a2ui/common_types.json");

/// The schema keywords this reader reads. Anything else in a schema, the
/// reader leaves to the drawing: annotations, and constraints no case of
/// this protocol needs.
const KEY_REF: &str = "$ref";
const KEY_ALL_OF: &str = "allOf";
const KEY_ANY_OF: &str = "anyOf";
const KEY_ONE_OF: &str = "oneOf";
const KEY_TYPE: &str = "type";
const KEY_CONST: &str = "const";
const KEY_ENUM: &str = "enum";
const KEY_REQUIRED: &str = "required";
const KEY_PROPERTIES: &str = "properties";
const KEY_ADDITIONAL: &str = "additionalProperties";
const KEY_UNEVALUATED: &str = "unevaluatedProperties";
const KEY_ITEMS: &str = "items";
const KEY_MIN_ITEMS: &str = "minItems";
const KEY_MINIMUM: &str = "minimum";
const KEY_FORMAT: &str = "format";
const KEY_NOT: &str = "not";
const KEY_PATTERN: &str = "pattern";
const KEY_PATTERN_PROPERTIES: &str = "patternProperties";
const KEY_PROPERTY_NAMES: &str = "propertyNames";

/// The catalog's own keys.
const KEY_COMPONENTS: &str = "components";
const KEY_FUNCTIONS: &str = "functions";
const KEY_CATALOG_ID: &str = "catalogId";
const KEY_ID: &str = "id";
const KEY_COMPONENT: &str = "component";

/// The URI format, the one format asked of a string.
const URI: &str = "uri";

/// The pointer of the whole data model.
const ROOT: &str = "/";

/// The keys of a component envelope, beside the catalog's properties.
const ENVELOPE_KEYS: [&str; 5] = [
    "id",
    "@catalogId",
    "@accessibility",
    "@metadata",
    "component",
];

/// The protocol's own container: a catalog may not define it, and a
/// component may not be called it.
const SURFACE: &str = "Surface";

/// The renderer's own index function, the one call a catalog need not
/// declare.
const INDEX: &str = "@index";

/// The call's own key names, and the one argument of `@index`. `@@path`
/// and a plain `path` or `call` are literal keys, not references.
const ARGS: &str = "args";
const OFFSET: &str = "offset";

/// The pattern the property names of a literal dynamic object may not
/// match: a key that references with a single `@` belongs to a shape of
/// its own, `@path` or `@call`, never to a literal.
const SINGLE_AT: &str = "^@([^@]|$)";

/// The prefix of a reference into the common types, and the shape of a
/// reference within one document.
const COMMON_PREFIX: &str = "common_types.json#/$defs/";
/// The same prefix with the copied documents' own domain spelled out,
/// as the chat catalog names the common types it borrows.
const COMMON_URL: &str = "https://a2ui.org/specification/v1_0/common_types.json#/$defs/";
const LOCAL_DEFS: &str = "#/$defs/";

/// The name of the common type a reference points at, in either
/// spelling: the relative one of the copied documents, or the full one
/// of the domain they came from.
fn common_name(reference: &str) -> Option<&str> {
    reference
        .strip_prefix(COMMON_URL)
        .or_else(|| reference.strip_prefix(COMMON_PREFIX))
}
/// The two common types checked by hand: the call, which must be a
/// member of the catalog, and the child list, which is typed in its own
/// module.
const FUNCTION_CALL: &str = "FunctionCall";
const CHILD_LIST: &str = "ChildList";

/// Why the reader refuses a message. The text of each says what was
/// refused and why, in the words of the protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The text is not one of the six messages.
    Parse(String),
    /// The message carries a version other than 1.0.
    Version(String),
    /// The surface is unknown, or its id is taken, or its metadata is
    /// refused.
    Surface(String),
    /// The component is refused: no such kind in the catalog, a key the
    /// catalog does not give it, or a shape the catalog does not allow.
    Component(String),
    /// The function call is refused: no such function in the catalog, a
    /// key beyond `@call`, `catalogId` and `args`, or arguments the
    /// declaration does not allow.
    Function(String),
    /// The data does not have the place the pointer names.
    Pointer(String),
    /// A value is refused for its shape at the message level: a data
    /// model that is not an object, a component list with nothing in it.
    Data(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Parse(m) => write!(f, "the message does not parse: {m}"),
            Error::Version(m) => write!(f, "the message is refused: {m}"),
            Error::Surface(m) => write!(f, "the surface is refused: {m}"),
            Error::Component(m) => write!(f, "the component is refused: {m}"),
            Error::Function(m) => write!(f, "the function call is refused: {m}"),
            Error::Pointer(m) => write!(f, "the data model has no such place: {m}"),
            Error::Data(m) => write!(f, "the data is refused: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// The catalog the reader checks against: the catalog document as data,
/// its components, its functions, its own `$defs`.
#[derive(Debug, Clone)]
pub struct Catalog {
    document: Json,
}

impl Catalog {
    /// A catalog from its JSON text.
    pub fn parse(text: &str) -> Result<Catalog, Error> {
        serde_json::from_str(text)
            .map(|document| Catalog { document })
            .map_err(|e| Error::Parse(format!("the catalog does not parse: {e}")))
    }

    /// The id the catalog gives itself.
    pub fn catalog_id(&self) -> Option<&str> {
        self.document.get(KEY_CATALOG_ID).and_then(Json::as_str)
    }

    fn definition(&self, section: &str, name: &str) -> Option<&Json> {
        self.document
            .get(section)
            .and_then(Json::as_object)
            .and_then(|items| items.get(name))
    }

    /// The catalog definition of one component kind, as data: the
    /// renderer reads its `allowedParents` and `allowedChildren`, the
    /// catalog being the one owner of what may stand where.
    pub fn component(&self, name: &str) -> Option<&Json> {
        self.definition(KEY_COMPONENTS, name)
    }

    /// Follow a `$ref` of a catalog or of the common types. A reference
    /// out of both is nothing this reader knows.
    fn resolve<'a>(&'a self, reference: &str) -> Option<&'a Json> {
        resolve(reference, &self.document)
    }
}

/// Follow a `$ref` of one document. `catalog` answers `#/...` of a
/// catalog; `home` answers it for the document the schema came from, so
/// the `#/...` references inside the common types land in the common
/// types. A reference out of every known document is nothing this reader
/// knows.
fn resolve<'a>(reference: &str, home: &'a Json) -> Option<&'a Json> {
    let target = match common_name(reference) {
        Some(name) => return walk(common_types(), &format!("$defs/{name}")),
        None if reference.starts_with("#/") => home,
        _ => return None,
    };
    walk(target, &reference[2..])
}

/// Walk tokens into a document.
fn walk<'a>(document: &'a Json, target: &str) -> Option<&'a Json> {
    let mut current = document;
    for token in target.split('/') {
        current = current.get(token)?;
    }
    Some(current)
}

/// The copied common types, parsed once.
fn common_types() -> &'static Json {
    static COMMON: OnceLock<Json> = OnceLock::new();
    COMMON
        .get_or_init(|| serde_json::from_str(COMMON_TYPES).expect("the copied common types parse"))
}

/// One surface: its components and its data model. The catalog every
/// check runs against belongs to the reader, not to the surface.
#[derive(Debug, Clone)]
pub struct Surface {
    id: String,
    components: Option<Vec<Component>>,
    data_model: Json,
}

impl Surface {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The components the surface has, once a message has set them.
    pub fn components(&self) -> Option<&[Component]> {
        self.components.as_deref()
    }

    pub fn data_model(&self) -> &Json {
        &self.data_model
    }
}

/// The reader: the surfaces it holds, the ids it has ever seen, and the
/// catalog every check runs against.
pub struct Reader {
    catalog: Catalog,
    surfaces: BTreeMap<String, Surface>,
    seen: HashSet<String>,
}

impl Reader {
    pub fn new(catalog: Catalog) -> Reader {
        Reader {
            catalog,
            surfaces: BTreeMap::new(),
            seen: HashSet::new(),
        }
    }

    pub fn surface(&self, surface_id: &str) -> Option<&Surface> {
        self.surfaces.get(surface_id)
    }

    /// Apply one message, or refuse the whole of it.
    pub fn apply(&mut self, message: &Message) -> Result<(), Error> {
        match message {
            Message::CreateSurface(create) => self.create(create),
            Message::UpdateComponents(update) => self.update_components(update),
            Message::UpdateDataModel(update) => self.update_data_model(update),
            Message::DeleteSurface(delete) => self.delete_surface(delete),
            Message::CallRendererFunction(call) => self.call_renderer_function(call),
            // A response answers a call the renderer made elsewhere; its
            // shape is all there is to check, and `Message::parse` has
            // checked it: exactly one of value and error, or neither is
            // refused there.
            Message::AgentFunctionResponse(_) => Ok(()),
        }
    }

    fn create(&mut self, create: &CreateSurface) -> Result<(), Error> {
        if self.seen.contains(&create.surface_id) {
            return Err(Error::Surface(format!(
                "{} is taken: surface ids are unique for the renderer's lifetime",
                create.surface_id
            )));
        }
        if let Some(metadata) = &create.metadata {
            self.check_extensions(metadata).map_err(Error::Surface)?;
        }
        if let Some(components) = &create.components {
            if components.is_empty() {
                return Err(Error::Data(
                    "a component list has nothing in it".to_string(),
                ));
            }
            self.check_components(components)?;
        }
        if let Some(model) = &create.data_model
            && model.as_object().is_none()
        {
            return Err(Error::Data("the data model is not an object".to_string()));
        }
        if let Some(named) = &create.catalog_id
            && let Some(own) = self.catalog.catalog_id()
            && own != named
        {
            return Err(Error::Surface(format!(
                "the surface names the catalog {named}, not the one the reader holds"
            )));
        }
        self.seen.insert(create.surface_id.clone());
        self.surfaces.insert(
            create.surface_id.clone(),
            Surface {
                id: create.surface_id.clone(),
                components: create.components.clone(),
                data_model: create.data_model.clone().unwrap_or(Json::Null),
            },
        );
        Ok(())
    }

    fn update_components(&mut self, update: &UpdateComponents) -> Result<(), Error> {
        if !self.surfaces.contains_key(&update.surface_id) {
            return Err(Error::Surface(format!(
                "no surface {} was ever created to update",
                update.surface_id
            )));
        }
        if update.components.is_empty() {
            return Err(Error::Data(
                "a component list has nothing in it".to_string(),
            ));
        }
        self.check_components(&update.components)?;
        let surface = self
            .surfaces
            .get_mut(&update.surface_id)
            .expect("checked just above");
        // The copied protocol sends the pieces of a tree over several
        // lists and asks the root of the lists of a stream, not of every
        // message: a list adds its components and takes the ones it
        // names under their ids, in place, and the rest of the tree
        // stands.
        let list = surface.components.get_or_insert_with(Vec::new);
        for component in &update.components {
            match list.iter_mut().position(|held| held.id == component.id) {
                Some(at) => list[at] = component.clone(),
                None => list.push(component.clone()),
            }
        }
        Ok(())
    }

    fn update_data_model(&mut self, update: &UpdateDataModel) -> Result<(), Error> {
        let surface = self.surfaces.get_mut(&update.surface_id).ok_or_else(|| {
            Error::Surface(format!("no surface {} was ever created", update.surface_id))
        })?;
        if update.path.as_deref().is_none_or(|path| path == ROOT) {
            if update.value.as_object().is_none() {
                return Err(Error::Data("the data model is not an object".to_string()));
            }
            surface.data_model = update.value.clone();
            return Ok(());
        }
        let path = update.path.as_deref().expect("checked just above");
        let outcome = if update.value == Json::Null {
            pointer::remove(&mut surface.data_model, path)
        } else {
            // A surface that never carried a model has none to walk:
            // the first set gives it its empty object.
            if matches!(surface.data_model, Json::Null) {
                surface.data_model = Json::Object(BTreeMap::new());
            }
            pointer::set(&mut surface.data_model, path, update.value.clone())
        };
        outcome.map_err(|e| Error::Pointer(e.to_string()))
    }

    fn delete_surface(&mut self, delete: &DeleteSurface) -> Result<(), Error> {
        // The id stays seen: the surface may not come back under it.
        if self.surfaces.remove(&delete.surface_id).is_none() {
            return Err(Error::Surface(format!(
                "no surface {} was ever created to delete",
                delete.surface_id
            )));
        }
        Ok(())
    }

    fn call_renderer_function(&mut self, call: &CallRendererFunction) -> Result<(), Error> {
        if let Some(surface_id) = &call.surface_id
            && !self.surfaces.contains_key(surface_id)
        {
            return Err(Error::Surface(format!(
                "no surface {} was ever created to evaluate in",
                surface_id
            )));
        }
        // The message itself demands the catalog of the call, beside
        // whatever the function needs.
        if call.call.catalog_id.is_none() {
            return Err(Error::Function(
                "a call the agent sends names its catalog".to_string(),
            ));
        }
        self.check_call(&call.call).map_err(Error::Function)
    }

    /// The components of one message, each against the catalog. Ids are
    /// unique within the list: they name the tree the drawing walks, and
    /// the surface draws from the component called `root`.
    fn check_components(&self, components: &[Component]) -> Result<(), Error> {
        let mut ids: HashSet<&str> = HashSet::new();
        for component in components {
            if !ids.insert(component.id.as_str()) {
                return Err(Error::Component(format!(
                    "the component id {} is given twice",
                    component.id
                )));
            }
            self.check_component(component)?;
        }
        Ok(())
    }

    fn check_component(&self, component: &Component) -> Result<(), Error> {
        if component.name == SURFACE {
            return Err(Error::Component(format!(
                "{SURFACE} is the surface itself, never a component of one"
            )));
        }
        let definition = self
            .catalog
            .definition(KEY_COMPONENTS, &component.name)
            .ok_or_else(|| {
                Error::Component(format!("the catalog has no component {}", component.name))
            })?;
        let mut declared: BTreeSet<String> = BTreeSet::new();
        collect_declared(definition, &mut declared, &self.catalog.document);
        for key in component.properties.keys() {
            if !ENVELOPE_KEYS.contains(&key.as_str()) && !declared.contains(key) {
                return Err(Error::Component(format!(
                    "{}: the catalog gives no property {key}",
                    component.name
                )));
            }
        }
        if let Some(accessibility) = &component.accessibility {
            self.check_common("AccessibilityAttributes", accessibility)
                .map_err(Error::Component)?;
        }
        if let Some(metadata) = &component.metadata {
            self.check_extensions(metadata).map_err(Error::Component)?;
        }
        let mut object = component.properties.clone();
        object.insert(
            KEY_COMPONENT.to_string(),
            Json::String(component.name.clone()),
        );
        object.insert(KEY_ID.to_string(), Json::String(component.id.clone()));
        self.check_schema(definition, &Json::Object(object), &self.catalog.document)
            .map_err(Error::Component)
    }

    /// The extensions of one metadata block, under UAX #31 keys.
    fn check_extensions(&self, metadata: &Metadata) -> Result<(), String> {
        let Some(keys) = &metadata.extensions else {
            return Ok(());
        };
        for key in keys.keys() {
            if !is_identifier(key) {
                return Err(format!("{key} is not a UAX #31 identifier"));
            }
        }
        Ok(())
    }

    /// A call of a catalog function, or of the renderer's `@index`.
    fn check_call(&self, call: &FunctionCall) -> Result<(), String> {
        if call.call == INDEX {
            if call.catalog_id.is_some() {
                return Err(format!(
                    "{INDEX} is the renderer's own: it takes no {KEY_CATALOG_ID}"
                ));
            }
            if let Some(args) = &call.args {
                let fields = args
                    .as_object()
                    .ok_or_else(|| format!("{INDEX} takes an object of args"))?;
                for (key, value) in fields {
                    if key != OFFSET {
                        return Err(format!("{INDEX} takes no argument {key}"));
                    }
                    self.check_common("DynamicNumber", value)?;
                }
            }
            return Ok(());
        }
        let definition = self
            .catalog
            .definition(KEY_FUNCTIONS, &call.call)
            .ok_or_else(|| format!("the catalog has no function {}", call.call))?;
        let fields = definition
            .as_object()
            .ok_or_else(|| "the function is not defined by an object".to_string())?;
        let properties = fields.get(KEY_PROPERTIES).and_then(Json::as_object);
        let args_schema = properties.and_then(|given| given.get(ARGS));
        let wants_args = fields
            .get(KEY_REQUIRED)
            .and_then(Json::as_array)
            .is_some_and(|needed| needed.iter().any(|token| token.as_str() == Some(ARGS)));
        match (&call.args, args_schema) {
            (Some(args), Some(schema)) => {
                self.check_schema(schema, args, &self.catalog.document)?
            }
            (Some(_), None) => return Err(format!("{} takes no arguments", call.call)),
            (None, _) if wants_args => return Err(format!("{} needs its arguments", call.call)),
            (None, _) => {}
        }
        Ok(())
    }

    /// A datum against one of the copied common types.
    fn check_common(&self, name: &str, data: &Json) -> Result<(), String> {
        let reference = format!("{COMMON_PREFIX}{name}");
        let schema = self
            .catalog
            .resolve(&reference)
            .ok_or_else(|| format!("no common type {name}"))?;
        self.check_schema(schema, data, common_types())
    }

    /// A datum against a schema of a catalog or of the common types.
    /// `oneOf` is read as `anyOf`: the branches of this protocol are
    /// shapes that cannot both match, so a catalog whose branches do
    /// overlap is a broken catalog, not a verdict on the data.
    fn check_schema(&self, schema: &Json, data: &Json, home: &Json) -> Result<(), String> {
        let fields = schema
            .as_object()
            .ok_or_else(|| "a catalog entry is not an object".to_string())?;
        if let Some(reference) = fields.get(KEY_REF).and_then(Json::as_str) {
            // The common types are also named from inside their own
            // document, `#/$defs/FunctionCall`: the two hand-checked
            // shapes are reached by either spelling.
            if common_name(reference).is_some() || reference.starts_with(LOCAL_DEFS) {
                if reference.ends_with(FUNCTION_CALL) {
                    let call = FunctionCall::parse(data).map_err(|e| e.to_string())?;
                    return self.check_call(&call);
                }
                if reference.ends_with(CHILD_LIST) {
                    ChildList::parse(data).map_err(|e| e.to_string())?;
                    return Ok(());
                }
            }
            let inside = common_name(reference).is_some();
            let target =
                resolve(reference, home).ok_or_else(|| format!("unknown reference {reference}"))?;
            self.check_schema(target, data, if inside { common_types() } else { home })?;
        }
        if let Some(branches) = fields.get(KEY_ALL_OF).and_then(Json::as_array) {
            for branch in branches {
                self.check_schema(branch, data, home)?;
            }
        }
        for choice in [KEY_ANY_OF, KEY_ONE_OF] {
            if let Some(branches) = fields.get(choice).and_then(Json::as_array) {
                let mut reasons: Vec<String> = Vec::new();
                let mut matched = false;
                for branch in branches {
                    match self.check_schema(branch, data, home) {
                        Ok(()) => {
                            matched = true;
                            break;
                        }
                        Err(why) => reasons.push(why),
                    }
                }
                if !matched {
                    // Every branch speaks: among the shapes of a dynamic
                    // value, the reason of the function branch names the
                    // missing member, and the reason of a format says why
                    // a string is not a URI.
                    return Err(format!(
                        "no branch of the {choice} matches: {}",
                        reasons.join("; ")
                    ));
                }
            }
        }
        if let Some(want) = fields.get(KEY_TYPE).and_then(Json::as_str)
            && !matches_type(want, data)
        {
            return Err(format!("the data is not a {want}"));
        }
        if let Some(want) = fields.get(KEY_CONST)
            && data != want
        {
            return Err(format!("the data is not the one value {want:?}"));
        }
        if let Some(options) = fields.get(KEY_ENUM).and_then(Json::as_array)
            && !options.contains(data)
        {
            return Err("the data is none of the allowed values".to_string());
        }
        if let Some(needed) = fields.get(KEY_REQUIRED).and_then(Json::as_array) {
            let object = data
                .as_object()
                .ok_or_else(|| "the data is not an object".to_string())?;
            for token in needed {
                if let Some(key) = token.as_str()
                    && !object.contains_key(key)
                {
                    return Err(format!("the data has no {key}"));
                }
            }
        }
        let properties = fields.get(KEY_PROPERTIES).and_then(Json::as_object);
        if let Some(properties) = properties {
            for (key, given) in properties {
                if let Some(value) = data.get(key) {
                    self.check_schema(given, value, home)?;
                }
            }
        }
        if fields.contains_key(KEY_PATTERN_PROPERTIES) {
            // The Extensions map: every key a UAX #31 identifier.
            if let Some(object) = data.as_object() {
                for key in object.keys() {
                    if !is_identifier(key) {
                        return Err(format!("{key} is not a UAX #31 identifier"));
                    }
                }
            }
        } else {
            for closed in [KEY_ADDITIONAL, KEY_UNEVALUATED] {
                if fields.get(closed).and_then(Json::as_bool) == Some(false)
                    && let Some(object) = data.as_object()
                {
                    // A closed block counts every key the schema and its
                    // branches declare: the common keys a catalog entry
                    // borrows through `allOf` and a `$ref` are declared
                    // keys too, not strays.
                    let mut declared: BTreeSet<String> = properties
                        .into_iter()
                        .flat_map(|given| given.keys().cloned())
                        .collect();
                    collect_declared(schema, &mut declared, home);
                    for key in object.keys() {
                        if !declared.contains(key) {
                            return Err(format!("the data has an unknown key {key}"));
                        }
                    }
                }
            }
        }
        if let Some(items) = fields.get(KEY_ITEMS)
            && let Some(every) = data.as_array()
        {
            for item in every {
                self.check_schema(items, item, home)?;
            }
        }
        if let Some(Json::Number(want)) = fields.get(KEY_MIN_ITEMS)
            && let Some(every) = data.as_array()
            && (every.len() as f64) < *want
        {
            return Err(format!("the list has fewer than {want} items"));
        }
        if let Some(Json::Number(floor)) = fields.get(KEY_MINIMUM)
            && let Json::Number(value) = data
            && value < floor
        {
            return Err(format!("the value is under {floor}"));
        }
        if fields.get(KEY_FORMAT).and_then(Json::as_str) == Some(URI)
            && let Some(text) = data.as_str()
            && !is_uri(text)
        {
            return Err(format!("{text} is not a URI"));
        }
        if let Some(names) = fields.get(KEY_PROPERTY_NAMES)
            && let Some(object) = data.as_object()
        {
            for key in object.keys() {
                self.check_schema(names, &Json::String(key.clone()), home)?;
            }
        }
        if let Some(pattern) = fields.get(KEY_PATTERN).and_then(Json::as_str)
            && let Some(text) = data.as_str()
        {
            // A pattern asks the string to match it. The reader runs
            // the shape this protocol uses: anchors, literals, `.`
            // for any, `\d` for a digit, and `?`, `+`, `*` on them;
            // the single-@ reference shape is the special one it
            // knows by name. A richer pattern is refused as one the
            // reader cannot run, never guessed past.
            if pattern != SINGLE_AT {
                match runs_pattern(pattern, text) {
                    Some(true) => {}
                    Some(false) => {
                        return Err(format!("{text} does not match {pattern}"));
                    }
                    None => {
                        return Err(format!("this reader cannot run the pattern {pattern}"));
                    }
                }
            } else if !is_single_at(text) {
                return Err(format!("{text} does not reference with a single @"));
            }
        }
        if let Some(forbidden) = fields.get(KEY_NOT)
            && self.check_schema(forbidden, data, home).is_ok()
        {
            return Err("the data is a shape the schema forbids".to_string());
        }
        Ok(())
    }
}

/// One atom of a supported pattern: a fixed character, any character,
/// or a digit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atom {
    Lit(char),
    Any,
    Digit,
}

impl Atom {
    fn fits(self, ch: char) -> bool {
        match self {
            Atom::Lit(want) => ch == want,
            Atom::Any => true,
            Atom::Digit => ch.is_ascii_digit(),
        }
    }
}

/// How often an atom repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quant {
    One,
    Opt,
    Many,
    Plus,
}

/// Whether a pattern of the supported shape matches the text: `^` and
/// `$` anchors when written, literals, `.` any, `\d` a digit, with
/// `?`, `+`, `*` on any atom. `None` says the pattern asks more than
/// this reader runs.
fn runs_pattern(pattern: &str, text: &str) -> Option<bool> {
    let atoms = parse_pattern(pattern)?;
    // Without the closing anchor the pattern asks the shape of the
    // opening, not the whole: `^https?://` opens a web address.
    let anchored = pattern.ends_with('$');
    let chars: Vec<char> = text.chars().collect();
    Some(match_here(&atoms, &chars, anchored))
}

fn parse_pattern(pattern: &str) -> Option<Vec<(Atom, Quant)>> {
    let body = pattern.strip_prefix('^').unwrap_or(pattern);
    let body = body.strip_suffix('$').unwrap_or(body);
    let chars: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let atom = match chars[at] {
            '\\' => {
                let escaped = *chars.get(at + 1)?;
                match escaped {
                    'd' => Atom::Digit,
                    c if is_meta(c) => return None,
                    c => Atom::Lit(c),
                }
            }
            '.' => Atom::Any,
            c if is_meta(c) => return None,
            c => Atom::Lit(c),
        };
        at += if chars[at] == '\\' { 2 } else { 1 };
        let quant = match chars.get(at) {
            Some('?') => {
                at += 1;
                Quant::Opt
            }
            Some('+') => {
                at += 1;
                Quant::Plus
            }
            Some('*') => {
                at += 1;
                Quant::Many
            }
            _ => Quant::One,
        };
        out.push((atom, quant));
    }
    Some(out)
}

fn is_meta(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$' | '*' | '+' | '?'
    )
}

/// Walk the atoms against the text, giving any quantifier's surplus
/// back on the way through.
fn match_here(atoms: &[(Atom, Quant)], text: &[char], anchored: bool) -> bool {
    let Some(((atom, quant), rest)) = atoms.split_first() else {
        return text.is_empty() || !anchored;
    };
    let head = !text.is_empty() && atom.fits(text[0]);
    match quant {
        Quant::One => head && match_here(rest, &text[1..], anchored),
        Quant::Opt => {
            match_here(rest, text, anchored) || (head && match_here(rest, &text[1..], anchored))
        }
        Quant::Plus => {
            head && (match_here(rest, &text[1..], anchored)
                || match_here(atoms, &text[1..], anchored))
        }
        Quant::Many => {
            match_here(rest, text, anchored) || (head && match_here(atoms, &text[1..], anchored))
        }
    }
}

/// The property names a component definition declares, its branches and
/// its `$ref`s followed, `Checkable` among them.
fn collect_declared(schema: &Json, declared: &mut BTreeSet<String>, home: &Json) {
    let Some(fields) = schema.as_object() else {
        return;
    };
    if let Some(properties) = fields.get(KEY_PROPERTIES).and_then(Json::as_object) {
        declared.extend(properties.keys().cloned());
    }
    if let Some(branches) = fields.get(KEY_ALL_OF).and_then(Json::as_array) {
        for branch in branches {
            collect_declared(branch, declared, home);
        }
    }
    if let Some(reference) = fields.get(KEY_REF).and_then(Json::as_str) {
        let inside = common_name(reference).is_some();
        if let Some(target) = resolve(reference, home) {
            let inside_home = if inside { common_types() } else { home };
            collect_declared(target, declared, inside_home);
        }
    }
}

/// Whether the datum has the type the schema names.
fn matches_type(want: &str, data: &Json) -> bool {
    match want {
        "object" => data.as_object().is_some(),
        "array" => data.as_array().is_some(),
        "string" => data.as_str().is_some(),
        "number" => matches!(data, Json::Number(_)),
        "integer" => matches!(data, Json::Number(value) if value.fract() == 0.0),
        "boolean" => matches!(data, Json::Bool(_)),
        "null" => matches!(data, Json::Null),
        _ => true,
    }
}

/// Whether a key is a UAX #31 identifier: a letter or an underscore,
/// then letters, digits and underscores, across the whole alphabet, not
/// ASCII alone.
fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first == '_' || first.is_alphabetic()) && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Whether a key references with a single `@`: `@path` and `@call` do,
/// `@@path` and `@` do not.
fn is_single_at(key: &str) -> bool {
    let Some(rest) = key.strip_prefix('@') else {
        return false;
    };
    !rest.starts_with('@')
}

/// Whether a string reads as a URI: a scheme, a colon, and something
/// after the colon.
fn is_uri(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    !rest.is_empty()
        && !scheme.is_empty()
        && scheme.chars().next().is_some_and(|c| c.is_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '+' | '-' | '.'))
}
