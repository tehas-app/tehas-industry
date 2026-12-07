//! The served APIs' records (docs/specs/2026-12-01-ui-layer.md, section 11,
//! #2226). Each served API, `obeya`, `view-list`, `a2ui` and `gateway`, has
//! a version `major.minor`, named in `api/versions.toml` and compiled into
//! `wire::SERVED_APIS`, and one record per version,
//! `api/versions/<api>/<major>.<minor>.txt`: one item per line, sorted,
//! plain text, written by `cargo xtask api-versions` from the code, the
//! recorded samples and the schemas, never by hand. Each record's sha256 is
//! in `api/versions.lock`.
//!
//! A line is a name (`route GET /annex/obeya/who`, `header ...`,
//! `obeya-sentence ...`, `gateway-status 404`), a shape (`shape <answer>
//! <path> <types>`, with `optional` after a field the samples show absent
//! at times or a schema does not require), a word (`word <answer> <path>
//! <value>`) or a closed object (`closed <answer> <path>`). An answer from
//! the samples is named by its file and its status (`queue 200`), a
//! gateway answer by its status and content type.
//!
//! [`api_check`] is pure: the files in, the problems out. Within a major a
//! record only adds; a removal or a changed shape moves the major.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// The records' folder, from the repository's root.
const DIR: &str = "api/versions";

/// The sha256 of every record, one `<sha256>  <api>/<version>.txt` a line.
const LOCK: &str = "api/versions.lock";

/// Obeya's samples: `{status, body}` of each `/annex/obeya/*` answer and
/// the events stream.
const OBEYA_SAMPLES: &str = "crates/workshop/tests/samples/obeya";

/// The gateway's own answers per route arm, `{status, headers, body}`.
const GATEWAY_SAMPLES: &str = "crates/gateway/tests/samples-routes";

/// The gateway samples that are not the gateway's own shapes: answers
/// passed on as a model server sent them (the surface's
/// `gateway-passthrough` line holds those), and the HEAD answers, whose
/// body the test writes as a digest.
const GATEWAY_NOT_OWN: [&str; 4] = ["relayed", "fallthrough", "passthrough", "gateway.head."];

/// The wizard's own code, whose key header is in the surface and is not
/// Obeya's. The wizard's module is private to its crate, so the header is
/// read from its const the way the surface reads the annex module's.
const WIZARD: &str = "crates/wizard/src/workshop.rs";

/// A served API's version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApiVersion {
    pub major: u32,
    pub minor: u32,
}

impl ApiVersion {
    /// `major.minor`, each plain digits; None for anything else.
    pub fn parse(text: &str) -> Option<ApiVersion> {
        let (major, minor) = text.split_once('.')?;
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(major) || !digits(minor) {
            return None;
        }
        Some(ApiVersion {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
        })
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// What the check reads: the version each API is at, the lines the code
/// makes for it, every record on disk and the lock's text.
#[derive(Clone, Debug, Default)]
pub struct ApiTree {
    /// Each served API and the version it is at.
    pub current: BTreeMap<String, ApiVersion>,
    /// Each served API's lines as the code, the samples and the schemas
    /// make them.
    pub made: BTreeMap<String, BTreeSet<String>>,
    /// Each record on disk by API and version, as its text.
    pub records: BTreeMap<(String, ApiVersion), String>,
    /// `api/versions.lock`'s text.
    pub lock: String,
}

/// A record's text for `lines`: one a line, sorted.
fn text(lines: &BTreeSet<String>) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The lock's line for a record.
fn lock_line(api: &str, version: ApiVersion, text: &str) -> String {
    format!(
        "{}  {api}/{version}.txt",
        crate::sha256_hex(text.as_bytes())
    )
}

fn lines_of(text: &str) -> BTreeSet<&str> {
    text.lines().filter(|l| !l.is_empty()).collect()
}

/// Every problem of `tree`; empty when the records hold.
pub fn api_check(tree: &ApiTree) -> Vec<String> {
    let mut problems = Vec::new();
    for (api, &now) in &tree.current {
        let made = text(tree.made.get(api).unwrap_or(&BTreeSet::new()));
        match tree.records.get(&(api.clone(), now)) {
            None => problems.push(format!(
                "{api} {now} has no record {DIR}/{api}/{now}.txt: run cargo xtask api-versions"
            )),
            Some(record) if *record != made => {
                let (have, want) = (lines_of(record), lines_of(&made));
                let gone: Vec<&&str> = have.difference(&want).collect();
                let added: Vec<&&str> = want.difference(&have).collect();
                if gone.is_empty() {
                    problems.push(format!(
                        "{api} {now}: the code adds {} line(s) with no new version, first `{}`: \
                         move {api}'s minor in api/versions.toml and run cargo xtask api-versions",
                        added.len(),
                        added.first().map_or("", |l| **l)
                    ));
                } else {
                    problems.push(format!(
                        "{api} {now}: the code no longer makes {} line(s) of its record, first \
                         `{}`: a removed or changed line moves {api}'s major (run cargo xtask \
                         api-versions once api/versions.toml names it)",
                        gone.len(),
                        gone[0]
                    ));
                }
            }
            Some(_) => {}
        }
        for ((other, v), record) in &tree.records {
            if other != api {
                continue;
            }
            if *v > now {
                problems.push(format!(
                    "{api} {v}: a record above the version api/versions.toml names, {now}"
                ));
                continue;
            }
            if v.major != now.major || *v == now {
                continue;
            }
            let Some(current) = tree.records.get(&(api.clone(), now)) else {
                continue;
            };
            let current = lines_of(current);
            for line in lines_of(record) {
                if !current.contains(line) {
                    problems.push(format!(
                        "{api}: `{line}` of {v} is not in {now}: within a major a record only \
                         adds"
                    ));
                }
            }
        }
    }
    for (api, v) in tree.records.keys() {
        if !tree.current.contains_key(api) {
            problems.push(format!(
                "{DIR}/{api}/{v}.txt: {api} is not a served API in api/versions.toml"
            ));
        }
    }
    problems.extend(lock_problems(tree));
    problems
}

/// The lock against the records: each record locked by its sha256, no lock
/// line without its record, and no line twice.
fn lock_problems(tree: &ApiTree) -> Vec<String> {
    let mut problems = Vec::new();
    let mut locked: BTreeMap<String, String> = BTreeMap::new();
    for line in tree.lock.lines().filter(|l| !l.is_empty()) {
        let Some((sha, file)) = line.split_once("  ") else {
            problems.push(format!(
                "{LOCK}: `{line}` is not `<sha256>  <api>/<version>.txt`"
            ));
            continue;
        };
        if locked.insert(file.to_owned(), sha.to_owned()).is_some() {
            problems.push(format!("{LOCK}: {file} is locked twice"));
        }
    }
    for ((api, v), record) in &tree.records {
        let file = format!("{api}/{v}.txt");
        let sha = crate::sha256_hex(record.as_bytes());
        match locked.remove(&file) {
            None => problems.push(format!(
                "{DIR}/{file} is not in {LOCK}: run cargo xtask api-versions"
            )),
            Some(have) if have != sha => problems.push(format!(
                "{DIR}/{file} is not the record {LOCK} locks: a record is never edited; an \
                 addition is a new minor, a removal or a change a new major"
            )),
            Some(_) => {}
        }
    }
    for file in locked.keys() {
        problems.push(format!(
            "{LOCK} locks {file}, which is gone: a record is never removed"
        ));
    }
    problems
}

/// Reads the records and the lock under `root`, with `current` the
/// versions industry serves and `made` the generator's lines.
fn read(
    root: &Path,
    current: BTreeMap<String, ApiVersion>,
    made: BTreeMap<String, BTreeSet<String>>,
) -> Result<ApiTree, String> {
    let dir = root.join(DIR);
    let mut records = BTreeMap::new();
    if dir.is_dir() {
        for api in sorted_entries(&dir)? {
            let name = file_name(&api);
            if !api.is_dir() {
                return Err(format!("{DIR}/{name}: only a folder per API is kept here"));
            }
            for file in sorted_entries(&api)? {
                let base = file_name(&file);
                let version = base
                    .strip_suffix(".txt")
                    .and_then(ApiVersion::parse)
                    .ok_or_else(|| format!("{DIR}/{name}/{base}: not <major>.<minor>.txt"))?;
                let text = std::fs::read_to_string(&file)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                records.insert((name.clone(), version), text);
            }
        }
    }
    let lock = match std::fs::read_to_string(root.join(LOCK)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{LOCK}: {e}")),
    };
    Ok(ApiTree {
        current,
        made,
        records,
        lock,
    })
}

/// The versions of `served`, as `wire::SERVED_APIS` holds them.
fn versions(served: &[(&str, &str)]) -> Result<BTreeMap<String, ApiVersion>, String> {
    served
        .iter()
        .map(|(api, v)| {
            ApiVersion::parse(v)
                .map(|v| ((*api).to_owned(), v))
                .ok_or_else(|| format!("api/versions.toml: {api} = {v:?} is not major.minor"))
        })
        .collect()
}

/// The tree under `root`: `served`'s versions (`wire::SERVED_APIS`), the
/// lines the code, the samples and the schemas make for each API, and the
/// records and the lock on disk.
pub fn api_tree(root: &Path, served: &[(&str, &str)]) -> Result<ApiTree, String> {
    read(root, versions(served)?, generate(root)?)
}

/// `cargo xtask api-versions`: writes each API's current record and its
/// lock line where there is none, or with `rewrite` writes them again (the
/// alpha line's way, the spec's P6). A record that is there and is not what
/// the code makes is refused without `rewrite`: the version moves first.
/// The lines say what was done.
pub fn api_write(
    root: &Path,
    served: &[(&str, &str)],
    rewrite: bool,
) -> Result<Vec<String>, String> {
    let tree = api_tree(root, served)?;
    let mut lock: Vec<String> = tree
        .lock
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    let (mut said, mut refused) = (Vec::new(), Vec::new());
    for (api, now) in &tree.current {
        let want = text(tree.made.get(api).unwrap_or(&BTreeSet::new()));
        let rel = format!("{DIR}/{api}/{now}.txt");
        match tree.records.get(&(api.clone(), *now)) {
            Some(have) if *have == want => {
                said.push(format!("{rel} is current"));
                continue;
            }
            Some(_) if !rewrite => {
                refused.push(format!(
                    "{rel} is not what the code makes, and a record is never written again: \
                     move {api}'s version in api/versions.toml (a minor for an addition, a \
                     major for a removal or a change)"
                ));
                continue;
            }
            _ => {}
        }
        let path = root.join(&rel);
        std::fs::create_dir_all(path.parent().unwrap_or(root))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::write(&path, &want).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = format!("  {api}/{now}.txt");
        lock.retain(|l| !l.ends_with(&file));
        lock.push(lock_line(api, *now, &want));
        said.push(format!("wrote {rel}"));
    }
    lock.sort_by(|a, b| {
        a.split_once("  ")
            .map(|x| x.1)
            .cmp(&b.split_once("  ").map(|x| x.1))
    });
    let lock_text: String = lock.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(root.join(LOCK), lock_text).map_err(|e| format!("{LOCK}: {e}"))?;
    if refused.is_empty() {
        Ok(said)
    } else {
        Err(refused.join("\n"))
    }
}

fn sorted_entries(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    all.sort();
    Ok(all)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Each served API's lines, from the code under `root` (the surface's
/// names), the recorded samples and the schemas.
fn generate(root: &Path) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let surface = crate::surface::generate(root)?.names;
    let wizard = crate::surface::Code::load(root, &[WIZARD])?.str_const(WIZARD, "KEY_HEADER")?;
    let not_obeya = format!("header {wizard}");
    let mut obeya: BTreeSet<String> = surface
        .iter()
        .filter(|n| {
            (n.starts_with("route ") && n.contains(" /annex/obeya/"))
                || (n.starts_with("header ") && **n != not_obeya)
                || n.starts_with("obeya-sentence ")
        })
        .cloned()
        .collect();
    obeya.extend(obeya_samples(&root.join(OBEYA_SAMPLES))?);
    let mut gateway: BTreeSet<String> = surface
        .iter()
        .filter(|n| n.starts_with("gateway-"))
        .cloned()
        .collect();
    gateway.extend(gateway_samples(&root.join(GATEWAY_SAMPLES))?);
    let view_list = schema_lines(&read_json(root, "api/view-list.schema.json")?, "list");
    let a2ui = catalog_lines(&read_json(root, "api/chat-catalog.schema.json")?);
    Ok(BTreeMap::from([
        (settings::view::annex::NAME.to_owned(), obeya),
        ("view-list".to_owned(), view_list),
        ("a2ui".to_owned(), a2ui),
        ("gateway".to_owned(), gateway),
    ]))
}

fn read_json(root: &Path, rel: &str) -> Result<Json, String> {
    let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{rel}: {e}"))
}

/// The shapes of Obeya's samples: each `{status, body}` file as `<name>
/// <status>`, its name the file's up to the first dot, and the events of
/// each stream file by name.
fn obeya_samples(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut answers: BTreeMap<String, Shapes> = BTreeMap::new();
    for file in sorted_entries(dir)? {
        let base = file_name(&file);
        let read =
            || std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()));
        if base.ends_with(".sse") {
            for (event, data) in sse_events(&read()?) {
                let shapes = answers.entry(format!("events {event}")).or_default();
                match serde_json::from_str::<Json>(&data) {
                    Ok(v) => shapes.add(&v),
                    Err(_) => shapes.add(&Json::String(data)),
                }
            }
            continue;
        }
        if !base.ends_with(".json") {
            continue;
        }
        let v: Json = serde_json::from_str(&read()?).map_err(|e| format!("{base}: {e}"))?;
        let Some((status, body)) = status_and_body(&v) else {
            continue;
        };
        let name = base.split('.').next().unwrap_or_default();
        answers
            .entry(format!("{name} {status}"))
            .or_default()
            .add(body);
    }
    Ok(answers
        .iter()
        .flat_map(|(answer, shapes)| shapes.lines(answer))
        .collect())
}

/// The gateway's own answers' shapes, each as `<status> <content type>`.
fn gateway_samples(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut answers: BTreeMap<String, Shapes> = BTreeMap::new();
    for file in sorted_entries(dir)? {
        let base = file_name(&file);
        if !base.ends_with(".json") || GATEWAY_NOT_OWN.iter().any(|n| base.contains(n)) {
            continue;
        }
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: Json = serde_json::from_str(&text).map_err(|e| format!("{base}: {e}"))?;
        let Some((status, body)) = status_and_body(&v) else {
            continue;
        };
        let kind = v
            .pointer("/headers/content-type")
            .and_then(Json::as_str)
            .unwrap_or("none");
        answers
            .entry(format!("{status} {kind}"))
            .or_default()
            .add(body);
    }
    Ok(answers
        .iter()
        .flat_map(|(answer, shapes)| shapes.lines(answer))
        .collect())
}

fn status_and_body(v: &Json) -> Option<(u64, &Json)> {
    Some((v.get("status")?.as_u64()?, v.get("body")?))
}

/// The `(event, data)` of each event of a stream's text.
fn sse_events(text: &str) -> Vec<(String, String)> {
    text.split("\n\n")
        .filter_map(|block| {
            let mut event = None;
            let mut data = Vec::new();
            for line in block.lines() {
                if let Some(e) = line.strip_prefix("event: ") {
                    event = Some(e.to_owned());
                } else if let Some(d) = line.strip_prefix("data: ") {
                    data.push(d);
                }
            }
            Some((event?, data.join("\n")))
        })
        .collect()
}

/// A key as a path names it: a number, as the maps keyed by issue
/// number have them, is `<n>`.
fn key_name(key: &str) -> String {
    if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
        "<n>".to_owned()
    } else {
        key.to_owned()
    }
}

/// The shapes of one answer across its samples: the types at each path,
/// how often each object was seen and how often each field in it.
#[derive(Default)]
struct Shapes {
    types: BTreeMap<String, BTreeSet<&'static str>>,
    objects: BTreeMap<String, usize>,
    fields: BTreeMap<String, (String, usize)>,
}

impl Shapes {
    fn add(&mut self, v: &Json) {
        self.walk(v, ".");
    }

    fn walk(&mut self, v: &Json, path: &str) {
        self.types
            .entry(path.to_owned())
            .or_default()
            .insert(v.type_name());
        match v {
            Json::Object(map) => {
                *self.objects.entry(path.to_owned()).or_default() += 1;
                let mut seen = BTreeSet::new();
                for (k, child) in map {
                    let at = if path == "." {
                        format!(".{}", key_name(k))
                    } else {
                        format!("{path}.{}", key_name(k))
                    };
                    if seen.insert(at.clone()) {
                        self.fields
                            .entry(at.clone())
                            .or_insert_with(|| (path.to_owned(), 0))
                            .1 += 1;
                    }
                    self.walk(child, &at);
                }
            }
            Json::Array(items) => {
                let at = if path == "." {
                    ".[]".to_owned()
                } else {
                    format!("{path}[]")
                };
                for item in items {
                    self.walk(item, &at);
                }
            }
            _ => {}
        }
    }

    fn lines(&self, answer: &str) -> Vec<String> {
        self.types
            .iter()
            .map(|(path, types)| {
                let types: Vec<&str> = types.iter().copied().collect();
                let optional = self.fields.get(path).is_some_and(|(parent, n)| {
                    self.objects.get(parent).is_some_and(|seen| n < seen)
                });
                format!(
                    "shape {answer} {path} {}{}",
                    types.join("|"),
                    if optional { " optional" } else { "" }
                )
            })
            .collect()
    }
}

/// A JSON Schema's lines under `answer`: each path's types (a reference
/// outside the document by its address), whether a field is optional, the
/// words of each `enum` and `const`, and each closed object.
fn schema_lines(doc: &Json, answer: &str) -> BTreeSet<String> {
    let mut acc = Acc::default();
    acc.walk(doc, doc, ".", true, &mut Vec::new());
    acc.lines(answer)
}

/// The chat catalog's lines: its address and protocol, each component
/// with its parents, children and shape, and each function with its
/// rules and shape.
fn catalog_lines(doc: &Json) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for key in ["catalogId", "protocolVersion"] {
        if let Some(v) = doc.get(key).and_then(Json::as_str) {
            out.insert(format!("catalog {key} {v}"));
        }
    }
    for (kind, key) in [("component", "components"), ("function", "functions")] {
        let Some(Json::Object(all)) = doc.get(key) else {
            continue;
        };
        for (name, schema) in all {
            out.insert(format!("{kind} {name}"));
            for rel in ["allowedParents", "allowedChildren"] {
                for other in schema
                    .get(rel)
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                {
                    out.insert(format!("{kind} {name} {rel} {}", other.word()));
                }
            }
            for rule in ["returnType", "allowedCallers", "requiresUserActivation"] {
                if let Some(v) = schema.get(rule) {
                    out.insert(format!("{kind} {name} {rule} {}", v.word()));
                }
            }
            out.extend(schema_lines_of(doc, schema, name));
        }
    }
    out
}

fn schema_lines_of(doc: &Json, schema: &Json, answer: &str) -> BTreeSet<String> {
    let mut acc = Acc::default();
    acc.walk(doc, schema, ".", true, &mut Vec::new());
    acc.lines(answer)
}

/// What a schema says at each path.
#[derive(Default)]
struct Acc {
    types: BTreeMap<String, BTreeSet<String>>,
    required: BTreeMap<String, bool>,
    words: BTreeSet<(String, String)>,
    closed: BTreeSet<String>,
}

impl Acc {
    fn walk(
        &mut self,
        doc: &Json,
        node: &Json,
        path: &str,
        required: bool,
        refs: &mut Vec<String>,
    ) {
        *self.required.entry(path.to_owned()).or_default() |= required;
        if let Some(r) = node.get("$ref").and_then(Json::as_str) {
            let local = r.strip_prefix('#').and_then(|p| doc.pointer(p));
            match local {
                Some(target) if !refs.iter().any(|seen| seen == r) => {
                    refs.push(r.to_owned());
                    self.walk(doc, target, path, required, refs);
                    refs.pop();
                }
                // Outside the document, or a cycle: the address itself.
                _ => {
                    self.types
                        .entry(path.to_owned())
                        .or_default()
                        .insert(r.to_owned());
                }
            }
        }
        let types = self.types.entry(path.to_owned()).or_default();
        match node.get("type") {
            Some(Json::String(t)) => {
                types.insert(t.clone());
            }
            Some(Json::Array(ts)) => types.extend(ts.iter().map(Json::word)),
            _ => {}
        }
        if let Some(c) = node.get("const") {
            types.insert(c.type_name().to_owned());
            self.words.insert((path.to_owned(), c.word()));
        }
        if let Some(Json::Array(values)) = node.get("enum") {
            for v in values {
                types.insert(v.type_name().to_owned());
                self.words.insert((path.to_owned(), v.word()));
            }
        }
        for key in ["oneOf", "anyOf", "allOf"] {
            for alt in node.get(key).and_then(Json::as_array).into_iter().flatten() {
                self.walk(doc, alt, path, required, refs);
            }
        }
        // A conditional branch adds the words it fixes (the catalog's
        // labels per act), never a requirement.
        for key in ["then", "else"] {
            if let Some(branch) = node.get(key) {
                self.walk(doc, branch, path, false, refs);
            }
        }
        let closed = |k: &str| matches!(node.get(k), Some(Json::Bool(false)));
        if closed("additionalProperties") || closed("unevaluatedProperties") {
            self.closed.insert(path.to_owned());
        }
        let needed: BTreeSet<&str> = node
            .get("required")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        if let Some(Json::Object(props)) = node.get("properties") {
            for (k, child) in props {
                let at = if path == "." {
                    format!(".{k}")
                } else {
                    format!("{path}.{k}")
                };
                self.walk(doc, child, &at, needed.contains(k.as_str()), refs);
            }
        }
        if let Some(items @ Json::Object(_)) = node.get("items") {
            let at = if path == "." {
                ".[]".to_owned()
            } else {
                format!("{path}[]")
            };
            self.walk(doc, items, &at, true, refs);
        }
    }

    fn lines(&self, answer: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (path, types) in &self.types {
            let types: Vec<&str> = types.iter().map(String::as_str).collect();
            let types = if types.is_empty() {
                "any".to_owned()
            } else {
                types.join("|")
            };
            let optional = !self.required.get(path).copied().unwrap_or(true);
            out.insert(format!(
                "shape {answer} {path} {types}{}",
                if optional { " optional" } else { "" }
            ));
        }
        for (path, w) in &self.words {
            out.insert(format!("word {answer} {path} {w}"));
        }
        for path in &self.closed {
            out.insert(format!("closed {answer} {path}"));
        }
        out
    }
}

/// A JSON document as the records read it: a sample's body, a schema or
/// the catalog. Objects keep their keys in the order written, a key given
/// twice holding its last value where it first stood, as serde_json reads
/// them here.
enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The type as a record names it.
    fn type_name(&self) -> &'static str {
        match self {
            Json::Null => "null",
            Json::Bool(_) => "boolean",
            Json::Number(n) if n.is_f64() => "number",
            Json::Number(_) => "integer",
            Json::String(_) => "string",
            Json::Array(_) => "array",
            Json::Object(_) => "object",
        }
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(n) => n.as_u64(),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&Vec<Json>> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The value at a JSON Pointer (RFC 6901), `""` the whole document.
    fn pointer(&self, pointer: &str) -> Option<&Json> {
        if pointer.is_empty() {
            return Some(self);
        }
        let mut at = self;
        for token in pointer.strip_prefix('/')?.split('/') {
            let token = token.replace("~1", "/").replace("~0", "~");
            at = match at {
                Json::Object(_) => at.get(&token)?,
                Json::Array(items) if token == "0" || !token.starts_with(['0', '+']) => {
                    items.get(token.parse::<usize>().ok()?)?
                }
                _ => return None,
            };
        }
        Some(at)
    }

    /// A word as a record writes it: a string as it is, anything else as
    /// its compact JSON text.
    fn word(&self) -> String {
        match self {
            Json::String(s) => s.clone(),
            other => other.text(),
        }
    }

    fn text(&self) -> String {
        let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
        match self {
            Json::Null => "null".to_owned(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => n.to_string(),
            Json::String(s) => quoted(s),
            Json::Array(items) => {
                let items: Vec<String> = items.iter().map(Json::text).collect();
                format!("[{}]", items.join(","))
            }
            Json::Object(fields) => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{}:{}", quoted(k), v.text()))
                    .collect();
                format!("{{{}}}", fields.join(","))
            }
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Json, D::Error> {
        d.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON document")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, b: bool) -> Result<Json, E> {
        Ok(Json::Bool(b))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Json, E> {
        Ok(Json::Number(n.into()))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Json, E> {
        Ok(Json::Number(n.into()))
    }

    fn visit_f64<E>(self, n: f64) -> Result<Json, E> {
        Ok(serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number))
    }

    fn visit_str<E>(self, s: &str) -> Result<Json, E> {
        Ok(Json::String(s.to_owned()))
    }

    fn visit_string<E>(self, s: String) -> Result<Json, E> {
        Ok(Json::String(s))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut fields: Vec<(String, Json)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            match fields.iter_mut().find(|(k, _)| *k == key) {
                Some(field) => field.1 = value,
                None => fields.push((key, value)),
            }
        }
        Ok(Json::Object(fields))
    }
}
