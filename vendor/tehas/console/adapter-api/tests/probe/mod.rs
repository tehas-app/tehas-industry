//! The probe: a component that implements the adapter's world by asking
//! the same world of its host, written from the WIT itself. Each function
//! of `site` it exports calls the one of the same name it imports, with the
//! same arguments, and answers what came back, so every value crosses the
//! component boundary twice. The test's host answers the imports from the
//! ports' fakes; the shim reads the exports as the ports' traits. A law
//! that holds on the fake holds through the component only if nothing is
//! lost on the way.

pub(crate) mod blueprint_writes;
pub(crate) mod blueprints;
pub(crate) mod board;
pub(crate) mod code_host;
mod code_host_writes;
mod minor;
mod ticket_writes;
mod tickets;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tehas_adapter_api::bindings::tehas::adapter::blobs::Host as _;
use tehas_adapter_api::bindings::tehas::adapter::http::{
    Answer, Error as HttpError, Host as Http, Outbound, Rule,
};
use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::blobs::{Files, Given};
use tehas_adapter_api::shim::{BotId, StandingRead};
use tehas_adapter_api::{cross, Adapter};
use tehas_ports::{
    AccountId, Actor, At, Blobs, Caller, ChangeNo, Got, Identity, Links, Login, Outcome, ProjectId,
    Refusal, SameItem, Site, Sum, Took, Unread, Whole,
};
use wasmtime::component::{Component, Linker, Resource, ResourceTable, ResourceType};
use wasmtime::{
    Config, Engine, ResourceLimiter, Store, StoreContextMut, StoreLimits, StoreLimitsBuilder,
};
use wit_parser::abi::{AbiVariant, WasmType};
use wit_parser::{FunctionKind, Handle, Resolve, SizeAlign, Type, TypeDefKind, WorldId, WorldItem};

fn dir(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn wasm(t: WasmType) -> &'static str {
    match t {
        WasmType::I32 | WasmType::Pointer | WasmType::Length => "i32",
        WasmType::I64 | WasmType::PointerOrI64 => "i64",
        WasmType::F32 => "f32",
        WasmType::F64 => "f64",
    }
}

/// Whether a function's answer is an `own` handle, alone (false) or as a
/// `result`'s value (true, with the `result`'s error type).
fn owned(resolve: &Resolve, ty: &Type) -> Option<(bool, Type)> {
    let Type::Id(id) = ty else { return None };
    match &resolve.types[*id].kind {
        TypeDefKind::Handle(Handle::Own(_)) => Some((false, *ty)),
        TypeDefKind::Result(r) => match &r.ok {
            Some(Type::Id(ok)) => match &resolve.types[*ok].kind {
                TypeDefKind::Handle(Handle::Own(_)) => Some((true, r.err.unwrap_or(Type::Bool))),
                _ => None,
            },
            _ => None,
        },
        TypeDefKind::Type(inner) => owned(resolve, inner),
        _ => None,
    }
}

/// The kind of a type, through its aliases.
fn kind<'a>(resolve: &'a Resolve, ty: &Type) -> &'a TypeDefKind {
    let Type::Id(id) = ty else {
        panic!("a named type")
    };
    match &resolve.types[*id].kind {
        TypeDefKind::Type(inner) => kind(resolve, inner),
        other => other,
    }
}

/// The bytes of the one buffer every tag of the aliased probe's `tags`
/// answer points at, where its strings are UTF-8 or latin1.
pub const ALIASED: u32 = 1 << 20;

/// The UTF-16 units of that buffer, where its strings are UTF-16: so many
/// units of three UTF-8 bytes are just past 1 MiB, so the host's string
/// of them, grown by doubling, holds 2 MiB, three times the 699052 bytes
/// the adapter's memory holds.
pub const UNITS: u32 = 349_526;

/// The bit of a latin1+utf16 string's length that says it is UTF-16.
const UTF16_TAG: u32 = 1 << 31;

/// How the probe's strings are encoded in its memory (the canonical
/// option `string-encoding`), and what its aliased buffer holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Strings {
    /// UTF-8: `ALIASED` bytes of `a`, one byte each in UTF-8.
    Utf8,
    /// UTF-16: `UNITS` units of U+4E4E, three bytes each in UTF-8.
    Utf16,
    /// latin1+utf16, a latin1 string: `ALIASED` bytes of U+00FF, two bytes
    /// each in UTF-8.
    Latin1,
    /// latin1+utf16, a UTF-16 string: as `Utf16`, its length tagged.
    Latin1Utf16,
}

impl Strings {
    fn encoding(self) -> wit_component::StringEncoding {
        match self {
            Strings::Utf8 => wit_component::StringEncoding::UTF8,
            Strings::Utf16 => wit_component::StringEncoding::UTF16,
            Strings::Latin1 | Strings::Latin1Utf16 => wit_component::StringEncoding::CompactUTF16,
        }
    }

    /// The buffer's bytes, the byte it is filled with, and the length a
    /// string of all of it, or of its first 40 characters, is given.
    pub fn buffer(self) -> (u32, u8, u32, u32) {
        match self {
            Strings::Utf8 => (ALIASED, b'a', ALIASED, 40),
            Strings::Utf16 => (2 * UNITS, 0x4E, UNITS, 40),
            Strings::Latin1 => (ALIASED, 0xFF, ALIASED, 40),
            Strings::Latin1Utf16 => (2 * UNITS, 0x4E, UNITS | UTF16_TAG, 40 | UTF16_TAG),
        }
    }
}

/// Which probe: the one that forwards each call, one that answers or asks
/// with aliased strings, the stub that answers nothing, or the forwarder
/// built against one of the foreign-import worlds.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// Each export forwards to its import.
    Forward,
    /// `aliased_tags` in place of the forwarding `tags`, its strings
    /// encoded so.
    Aliased(Strings),
    /// `aliased_numbers` in place of the forwarding `what-are`.
    AliasedImport,
    /// The stub (tests/laws/stub.rs): `realms` answers the empty list,
    /// the handle makers forward, and every other method traps.
    Stub,
    /// The stub whose `realms` forwards: the caller's preflight stops on
    /// no realm, so this is the stub a law reaches over a socket.
    StubRealms,
    /// The forwarder of one of the worlds of `tests/imports/wit`, which
    /// imports the site plus the interface that world names (its name).
    /// Each extra import is asked in the resource dtors, so it stays in
    /// the component rather than being dropped as unused.
    Foreign(&'static str),
    /// The forwarder built for the world as 3.0.0 gave it: what 3.1.0
    /// added left out (`tehas_adapter_api::minor`), every name at 3.0.0.
    /// A component of the older minor, under this minor's host.
    Older,
}

/// The strings the aliased import probe gives `what-are`, each the same
/// buffer of `ALIASED` bytes.
pub const NUMBERS: u32 = 128;

/// The aliased import probe's `[method]tickets.what-are`: whatever it was
/// asked, it asks its host's `what-are` of `NUMBERS` strings, every one
/// the same buffer of `ALIASED` bytes of `1`, and answers what came back.
fn aliased_numbers(
    sizes: &SizeAlign,
    f: &wit_parser::Function,
    import: usize,
    params: &[&str],
) -> String {
    assert_eq!(params.len(), 3, "what-are takes a handle and a list");
    let size = sizes
        .size(f.result.as_ref().expect("an answer"))
        .size_wasm32();
    format!(
        "(param {}) (result i32) (local $r i32) (local $buf i32) (local $list i32) (local $i i32)\n\
         \x20 (local.set $r (call $alloc (i32.const {size})))\n\
         \x20 (local.set $buf (call $alloc (i32.const {ALIASED})))\n\
         \x20 (memory.fill (local.get $buf) (i32.const 49) (i32.const {ALIASED}))\n\
         \x20 (local.set $list (call $alloc (i32.const {list})))\n\
         \x20 (block $done (loop $each\n\
         \x20   (br_if $done (i32.ge_u (local.get $i) (i32.const {NUMBERS})))\n\
         \x20   (i32.store (i32.add (local.get $list) (i32.mul (local.get $i) (i32.const 8))) (local.get $buf))\n\
         \x20   (i32.store offset=4 (i32.add (local.get $list) (i32.mul (local.get $i) (i32.const 8))) (i32.const {ALIASED}))\n\
         \x20   (local.set $i (i32.add (local.get $i) (i32.const 1)))\n\
         \x20   (br $each)))\n\
         \x20 (call $f{import} (local.get 0) (local.get $list) (i32.const {NUMBERS}) (local.get $r))\n\
         \x20 (local.get $r)",
        params.join(" "),
        list = NUMBERS * 8,
    )
}

/// The aliased probe's `[method]code-host.tags`: an answer of as many tags
/// as the bound asks, every one of whose names is the same buffer, encoded
/// as `strings` says, and whose commit is its first 40 characters. The
/// adapter's memory holds the buffer once; the host that copied each item
/// whole would copy it once a tag.
fn aliased_tags(
    resolve: &Resolve,
    sizes: &SizeAlign,
    f: &wit_parser::Function,
    strings: Strings,
) -> String {
    let answer = f.result.as_ref().expect("an answer");
    let TypeDefKind::Result(r) = kind(resolve, answer) else {
        panic!("tags answers a result")
    };
    let ok = r.ok.as_ref().expect("a list");
    let TypeDefKind::List(tag) = kind(resolve, ok) else {
        panic!("tags answers a list")
    };
    let TypeDefKind::Record(record) = kind(resolve, tag) else {
        panic!("a tag is a record")
    };
    let offsets = sizes.field_offsets(record.fields.iter().map(|f| &f.ty));
    let at = |name: &str| {
        let i = record
            .fields
            .iter()
            .position(|f| f.name == name)
            .unwrap_or_else(|| panic!("a tag has a {name}"));
        offsets[i].0.size_wasm32()
    };
    let (name, commit) = (at("name"), at("commit"));
    let size = sizes.size(answer).size_wasm32();
    let item = sizes.size(tag).size_wasm32();
    let payload = sizes
        .payload_offset(wit_parser::Int::U8, [Some(ok), r.err.as_ref()])
        .size_wasm32();
    let (bytes, fill, whole, first) = strings.buffer();
    // Lengths past i32::MAX, a tagged one, written as the i32 of their bits.
    let (whole, first) = (whole as i32, first as i32);
    format!(
        "(param i32 i32) (result i32) (local $r i32) (local $buf i32) (local $list i32) (local $i i32) (local $at i32)\n\
         \x20 (local.set $r (call $alloc (i32.const {size})))\n\
         \x20 (local.set $buf (call $alloc (i32.const {bytes})))\n\
         \x20 (memory.fill (local.get $buf) (i32.const {fill}) (i32.const {bytes}))\n\
         \x20 (local.set $list (call $alloc (i32.mul (local.get 1) (i32.const {item}))))\n\
         \x20 (block $done (loop $each\n\
         \x20   (br_if $done (i32.ge_u (local.get $i) (local.get 1)))\n\
         \x20   (local.set $at (i32.add (local.get $list) (i32.mul (local.get $i) (i32.const {item}))))\n\
         \x20   (i32.store offset={name} (local.get $at) (local.get $buf))\n\
         \x20   (i32.store offset={name_len} (local.get $at) (i32.const {whole}))\n\
         \x20   (i32.store offset={commit} (local.get $at) (local.get $buf))\n\
         \x20   (i32.store offset={commit_len} (local.get $at) (i32.const {first}))\n\
         \x20   (local.set $i (i32.add (local.get $i) (i32.const 1)))\n\
         \x20   (br $each)))\n\
         \x20 (i32.store8 (local.get $r) (i32.const 0))\n\
         \x20 (i32.store offset={payload} (local.get $r) (local.get $list))\n\
         \x20 (i32.store offset={payload_len} (local.get $r) (local.get 1))\n\
         \x20 (local.get $r)",
        name_len = name + 4,
        commit_len = commit + 4,
        payload_len = payload + 4,
    )
}

/// The credential interface `world` exports, each function a trap: these
/// laws ask no component for a credential, but a component of the world
/// carries the interface whole. Nothing where the world does not name it.
fn credential_traps(resolve: &Resolve, world: WorldId) -> String {
    let mut funcs = String::new();
    for item in resolve.worlds[world].exports.values() {
        let WorldItem::Interface { id, .. } = item else {
            continue;
        };
        if resolve.interfaces[*id].name.as_deref() != Some("credential") {
            continue;
        }
        let name = resolve.id_of(*id).expect("the credential's name");
        for f in resolve.interfaces[*id].functions.values() {
            let sig = resolve.wasm_signature(AbiVariant::GuestExport, f);
            assert_eq!(
                (sig.params.as_slice(), sig.results.as_slice()),
                (&[][..], &[WasmType::Pointer][..]),
                "{} takes nothing and answers by one address",
                f.name
            );
            writeln!(
                funcs,
                "(func (export \"{name}#{}\") (result i32) unreachable)",
                f.name
            )
            .unwrap();
        }
    }
    funcs
}

/// The probe's core module of `kind`, as WAT, from the site interface of
/// `resolve`.
fn module(resolve: &Resolve, world: WorldId, kind: &Kind) -> String {
    // A foreign world's extra imports (Kind::Foreign): instance and
    // function name, each a `func(n: u32) -> u32`. Every one is asked in
    // the dtors below, so the encoder keeps it in the component.
    let mut extra: Vec<(String, String)> = Vec::new();
    if let Kind::Foreign(name) = kind {
        let (world, _) = resolve
            .worlds
            .iter()
            .find(|(_, w)| w.name == *name)
            .expect("the foreign world");
        for item in resolve.worlds[world].imports.values() {
            let WorldItem::Interface { id, .. } = item else {
                continue;
            };
            let iface = &resolve.interfaces[*id];
            let pkg = &resolve.packages[iface.package.expect("an interface's package")].name;
            if pkg.namespace == "tehas" && pkg.name == "adapter" {
                continue;
            }
            let instance = resolve.id_of(*id).expect("a named interface");
            for f in iface.functions.values() {
                let sig = resolve.wasm_signature(AbiVariant::GuestImport, f);
                assert_eq!(
                    (sig.params.as_slice(), sig.results.as_slice()),
                    (&[WasmType::I32][..], &[WasmType::I32][..]),
                    "the extra import {instance}#{} asks by numbers",
                    f.name
                );
                assert!(!sig.retptr, "the extra import answers by number");
                extra.push((instance.clone(), f.name.clone()));
            }
        }
        assert!(!extra.is_empty(), "{name} imports nothing beyond the world");
    }
    let asks: String = extra
        .iter()
        .enumerate()
        .map(|(i, _)| format!("(drop (call $x{i} (i32.const 0))) "))
        .collect();
    let site = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("site"))
        .map(|(id, _)| id)
        .expect("the world has a site");
    let mut sizes = SizeAlign::default();
    sizes.fill(resolve).expect("the sizes of the world");
    let iface = &resolve.interfaces[site];
    let site_name = resolve.id_of(site).expect("the site's name");
    let site_name = site_name.as_str();
    let mut imports = String::new();
    let mut funcs = String::new();
    for (n, (_, resource)) in iface.types.iter().enumerate() {
        let name = resolve.types[*resource].name.clone().expect("a named type");
        if !matches!(resolve.types[*resource].kind, TypeDefKind::Resource) {
            continue;
        }
        writeln!(
            imports,
            "(import \"{site_name}\" \"[resource-drop]{name}\" (func $drop{n} (param i32)))\n\
             (import \"[export]{site_name}\" \"[resource-new]{name}\" (func $new{n} (param i32) (result i32)))"
        )
        .unwrap();
        writeln!(
            funcs,
            "(func (export \"{site_name}#[dtor]{name}\") (param i32) {asks}(call $drop{n} (local.get 0)))"
        )
        .unwrap();
    }
    for (i, (instance, function)) in extra.iter().enumerate() {
        writeln!(
            imports,
            "(import \"{instance}\" \"{function}\" (func $x{i} (param i32) (result i32)))"
        )
        .unwrap();
    }
    let new_of = |resource: &str| {
        iface
            .types
            .iter()
            .enumerate()
            .find(|(_, (name, _))| name.as_str() == resource)
            .map(|(n, _)| n)
            .expect("the resource of the answer")
    };
    for (n, (_, f)) in iface.functions.iter().enumerate() {
        let import = resolve.wasm_signature(AbiVariant::GuestImport, f);
        let export = resolve.wasm_signature(AbiVariant::GuestExport, f);
        let params: Vec<&str> = export.params.iter().map(|t| wasm(*t)).collect();
        if f.name == "configure-instance" {
            // The naming of the instance: the site is told the served
            // repository once, and answers nothing. The probe receives
            // it and holds nothing: the laws of this crate name no
            // repository (the host that names is the adapter host, and
            // its naming laws sit there); the export stands so that the
            // world of the full contract resolves and the encoder has
            // the export to lift. The four numbers are the two strings
            // of the instance's words, as the canonical ABI lays them.
            assert!(f.result.is_none(), "the naming answers nothing");
            assert_eq!(
                params.as_slice(),
                &["i32"; 4],
                "the naming takes the two strings of the words by numbers"
            );
            writeln!(
                funcs,
                "(func (export \"{site_name}#configure-instance\") (param {}))",
                params.join(" ")
            )
            .unwrap();
            continue;
        }
        let import_params: Vec<&str> = import.params.iter().map(|t| wasm(*t)).collect();
        let ret = if import.retptr { "" } else { " (result i32)" };
        writeln!(
            imports,
            "(import \"{site_name}\" \"{}\" (func $f{n} (param {}){ret}))",
            f.name,
            import_params.join(" "),
        )
        .unwrap();
        let args: String = (0..params.len())
            .map(|i| format!("(local.get {i})"))
            .collect();
        let answer = f.result.as_ref();
        let resource = match &f.kind {
            FunctionKind::Static(r) | FunctionKind::Method(r) => resolve.types[*r].name.clone(),
            _ => None,
        };
        let flat = matches!(answer, Some(Type::Bool));
        let said = if flat { "directly" } else { "through memory" };
        assert_eq!(import.retptr, !flat, "{} must answer {}", f.name, said);
        if matches!(kind, Kind::Stub | Kind::StubRealms) {
            let forwards = f.name == "realms" && matches!(kind, Kind::StubRealms);
            if !forwards {
                if f.name == "realms" {
                    // The empty list, as the answer's memory: the ok tag and a
                    // null pointer and length, all zero.
                    let size = sizes.size(answer.expect("an answer")).size_wasm32();
                    writeln!(
                    funcs,
                    "(func (export \"{site_name}#{}\") (param {}) (result i32) (local $r i32)\n\
                     \x20 (local.set $r (call $alloc (i32.const {size})))\n\
                     \x20 (memory.fill (local.get $r) (i32.const 0) (i32.const {size}))\n\
                     \x20 (local.get $r))",
                    f.name,
                    params.join(" "),
                )
                    .unwrap();
                } else if !f.name.starts_with("[static]") {
                    writeln!(
                        funcs,
                        "(func (export \"{site_name}#{}\") (param {}) (result i32) unreachable)",
                        f.name,
                        params.join(" "),
                    )
                    .unwrap();
                }
                // The handle makers forward, as the stub must open its handles.
                if !f.name.starts_with("[static]") {
                    continue;
                }
            }
        }
        let aliased = match kind {
            Kind::Aliased(strings) if f.name == "[method]code-host.tags" => {
                Some(aliased_tags(resolve, &sizes, f, *strings))
            }
            Kind::AliasedImport if f.name == "[method]tickets.what-are" => {
                Some(aliased_numbers(&sizes, f, n, &params))
            }
            _ => None,
        };
        if let Some(body) = aliased {
            writeln!(funcs, "(func (export \"{site_name}#{}\") {body})", f.name).unwrap();
            continue;
        }
        let ty = answer.expect("an answer");
        let size = sizes.size(ty).size_wasm32();
        let mut fix = String::new();
        if let Some((in_result, err)) = owned(resolve, ty) {
            let new = new_of(resource.as_deref().expect("a resource's own function"));
            if in_result {
                let offset = sizes
                    .payload_offset(wit_parser::Int::U8, [Some(&Type::U32), Some(&err)])
                    .size_wasm32();
                write!(
                    fix,
                    "(if (i32.eqz (i32.load8_u (local.get $r))) (then \
                     (i32.store offset={offset} (local.get $r) \
                     (call $new{new} (i32.load offset={offset} (local.get $r))))))"
                )
                .unwrap();
            } else {
                write!(
                    fix,
                    "(i32.store (local.get $r) (call $new{new} (i32.load (local.get $r))))"
                )
                .unwrap();
            }
        }
        let (pre, post) = if flat {
            ("(local.set $r ", ")")
        } else {
            ("", " (local.get $r)")
        };
        writeln!(
            funcs,
            "(func (export \"{site_name}#{}\") (param {}) (result i32) (local $r i32)\n\
             \x20 (local.set $r (call $alloc (i32.const {size})))\n\
             \x20 {pre}(call $f{n} {args}{post})\n\
             \x20 {fix}\n\
             \x20 (local.get $r))",
            f.name,
            params.join(" "),
        )
        .unwrap();
    }
    funcs.push_str(&credential_traps(resolve, world));
    format!(
        "(module\n{imports}\
         (memory (export \"memory\") 1)\n\
         (global $top (mut i32) (i32.const 1024))\n\
         (func $realloc (export \"cabi_realloc\") (param i32 i32 i32 i32) (result i32) (local $p i32)\n\
         \x20 (local.set $p (i32.and (i32.add (global.get $top) (i32.sub (local.get 2) (i32.const 1)))\n\
         \x20   (i32.sub (i32.const 0) (local.get 2))))\n\
         \x20 (global.set $top (i32.add (local.get $p) (local.get 3)))\n\
         \x20 (block $room\n\
         \x20   (br_if $room (i32.le_u (global.get $top) (i32.mul (memory.size) (i32.const 65536))))\n\
         \x20   (drop (memory.grow (i32.add (i32.const 1)\n\
         \x20     (i32.div_u (i32.sub (global.get $top) (i32.mul (memory.size) (i32.const 65536)))\n\
         \x20       (i32.const 65536))))))\n\
         \x20 (local.get $p))\n\
         (func $alloc (param i32) (result i32)\n\
         \x20 (call $realloc (i32.const 0) (i32.const 0) (i32.const 8) (local.get 0)))\n\
         {funcs})\n"
    )
}

type Built = &'static (Engine, Component, String);
type Cell = &'static OnceLock<(Engine, Component, String)>;

/// The probe of `kind`, built once: its engine, its component, and the
/// name of the interface it imports and exports.
pub(crate) fn probe(kind: Kind) -> Built {
    static BUILT: Mutex<Option<HashMap<Kind, Cell>>> = Mutex::new(None);
    // The lock ends with this statement: a kind that is built already is
    // answered at once while another one compiles.
    let cell = *BUILT
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry(kind.clone())
        .or_insert_with(|| Box::leak(Box::default()));
    cell.get_or_init(|| build(kind))
}

/// The probe of `kind`, built.
fn build(kind: Kind) -> (Engine, Component, String) {
    // The older world's folder lives until the probe is built, and goes
    // when this returns or panics.
    let (world_dir, probe_dir, _older) = match kind {
        Kind::Older => {
            let older = older();
            (older.0.join("adapter"), older.0.join("probe"), Some(older))
        }
        _ => (dir("../../api/adapter"), dir("tests/probe/wit"), None),
    };
    let mut resolve = Resolve::new();
    resolve
        .push_dir(&world_dir)
        .unwrap_or_else(|e| panic!("api/adapter does not resolve: {e:?}"));
    let mut package = resolve.push_dir(&probe_dir).expect("the probe's world").0;
    let name = match &kind {
        Kind::Foreign(name) => {
            // One package per file, so `push_dir`'s one-package rule does
            // not apply: the wasi shapes, the snoop, and the worlds last.
            for file in [
                "wasi-random.wit",
                "wasi-clocks.wit",
                "wasi-io.wit",
                "wasi-filesystem.wit",
                "wasi-sockets.wit",
                "wasi-cli.wit",
                "tehas-snoop.wit",
                "foreign.wit",
            ] {
                let path = dir("tests/imports/wit").join(file);
                let text = std::fs::read_to_string(&path).expect("the wit reads");
                package = resolve
                    .push_source(&path.to_string_lossy(), &text)
                    .unwrap_or_else(|e| panic!("{file} does not parse: {e:?}"));
            }
            *name
        }
        _ => "probe",
    };
    let world = resolve
        .select_world(&[package], Some(name))
        .expect("the probe world");
    let site = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("site"))
        .map(|(id, _)| id)
        .expect("the world has a site");
    let site = resolve.id_of(site).expect("the site's name");
    let wat = module(&resolve, world, &kind);
    let mut core = wat::parse_str(&wat).unwrap_or_else(|e| panic!("{e}\n{wat}"));
    wit_component::embed_component_metadata(
        &mut core,
        &resolve,
        world,
        match kind {
            Kind::Aliased(strings) => strings.encoding(),
            Kind::Forward
            | Kind::AliasedImport
            | Kind::Stub
            | Kind::StubRealms
            | Kind::Foreign(_)
            | Kind::Older => wit_component::StringEncoding::UTF8,
        },
        false,
    )
    .expect("the world embeds");
    let bytes = wit_component::ComponentEncoder::default()
        .module(&core)
        .expect("the module reads")
        .validate(true)
        .encode()
        .unwrap_or_else(|e| panic!("the probe does not encode: {e:?}\n{wat}"));
    let mut config = Config::new();
    config.wasm_component_model(true);
    let engine = Engine::new(&config).expect("an engine");
    let component = Component::new(&engine, bytes).expect("the probe compiles");
    (engine, component, site)
}

/// The folder of the older world, removed when the value drops.
struct Older(std::path::PathBuf);

impl Drop for Older {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The world as 3.0.0 gave it and the probe's world of it, in `adapter`
/// and `probe` of a folder of this call's own: `api/adapter` without what
/// 3.1.0 added, and every name of the package at 3.0.0.
fn older() -> Older {
    use tehas_adapter_api::{imports, minor};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir().join(format!(
        "tehas-probe-older-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let older = Older(base.clone());
    let (world, probe) = (base.join("adapter"), base.join("probe"));
    for d in [&world, &probe] {
        std::fs::create_dir_all(d).expect("a folder for the older world");
    }
    let at = |text: &str| {
        text.replace(
            &format!("@{}", imports::VERSION),
            &format!("@{}", minor::BASE),
        )
    };
    for e in std::fs::read_dir(dir("../../api/adapter")).expect("api/adapter reads") {
        let path = e.expect("an entry").path();
        if path.extension().is_none_or(|x| x != "wit") {
            continue;
        }
        let mut text = std::fs::read_to_string(&path).expect("the wit reads");
        if path.file_name().is_some_and(|n| n == "adapter.wit") {
            text = minor::older(&text).expect("the world as 3.0.0 gave it");
        }
        let name = path.file_name().expect("a file name");
        std::fs::write(world.join(name), at(&text)).expect("the older wit writes");
    }
    let text = std::fs::read_to_string(dir("tests/probe/wit/probe.wit")).expect("probe.wit");
    std::fs::write(probe.join("probe.wit"), at(&text)).expect("the older probe writes");
    older
}

/// What the test's host answers in place of the fake.
#[derive(Clone, Default)]
pub enum Lie {
    /// The fake's own answers.
    #[default]
    None,
    /// `sign-in-link` answers this text.
    /// `me` answers this outcome.
    Me(Outcome),
    /// Every call of a handle traps.
    Trap,
    /// Making a handle traps.
    TrapOpen,
    /// `count` answers this text.
    Count(String),
    /// `several` answers the fake's answers without the first key asked,
    /// and with a key that was not asked.
    Several,
    /// `parts-since` and `work-items` answer the first key asked twice, the
    /// second time what the second key answers, and leave the second out.
    RowTwice,
    /// `work-items` answers the first key asked with the item of the
    /// second, and `work-item` answers ticket 4 with the item of ticket 3.
    RowOfAnother,
    /// The read handles of the blueprints and the code host do not open:
    /// `refused(unsupported)`.
    NoReads,
    /// `new-ticket-link` answers this text.
    NewTicketLink(String),
    /// `file` answers these bytes.
    File(Vec<u8>),
    /// `resolve-tag` answers this text.
    ResolveTag(String),
    /// `remote` answers this text as its URL.
    Remote(String),
    /// `cite` answers this text, and `link` this text as its link.
    Cite(String),
    /// Every list read with a bound or a first n, and a ticket's history,
    /// answers each item the fake gives twice.
    Twice,
    /// Every list read with a window, and a ticket's history, answers that
    /// more wait past it.
    More,
    /// `change` answers this many files, reviews and comments: the fake's
    /// first file and comment again and again, and reviews that approve,
    /// the fake giving a change none.
    Lists([usize; 3]),
    /// A delta answers a page of this many changes and comments, the
    /// fake's first of each again and again.
    Page([usize; 2]),
    /// `ticket` answers the ticket's whole history, whatever was asked.
    WholeHistory,
    /// The host's `http` answers a sink's request with this status and
    /// body, whatever was asked.
    Sink(u16, Vec<u8>),
    /// The host's `http` answers a sink's request with this error.
    SinkError(HttpError),
    /// `fetch` asks for the file whatever its length, as a component does
    /// that cannot know it, and the host streams it to the limit of the
    /// call and cuts it there, as the gate does.
    Unmeasured,
    /// Each code host read and each code host write given no files first
    /// reads this file through the host's `blobs`, and traps unless that
    /// read is `refused(invalid)`: an adapter that reads a file outside a
    /// write call given it.
    Peek(Sum),
    /// The board's `open` answers this outcome in place of the site's
    /// board: `refused(unsupported)` leaves the board to the host.
    Board(Outcome),
    /// The served board answers this item, a ticket of a per item read or
    /// a change of `open-changes`, past what was asked (`board::Over`).
    Item(tehas_ports::Item, board::Over),
    /// The served board answers this item with a digest link that breaks
    /// its rule: the item does not read, and answers `unread` of
    /// `malformed` where no window cuts it first. `Some` answers the same
    /// item past what was asked, as `Item` does; `None` leaves its lists.
    Broken(tehas_ports::Item, Option<board::Over>),
    /// Two board lies at once: a list broken on one item and past the ask
    /// on another.
    Two(Box<Lie>, Box<Lie>),
    /// `propose` and `upload` count each call here as soon as they are
    /// asked, before they read a file: an adapter that sends its request
    /// before it reads every file it was given (one that posts each file
    /// to the site as it reads it). The count is the requests it sent.
    Eager(Arc<AtomicUsize>),
    /// `comments-by-id` and `tickets.several` name the first item's
    /// author `ours`, as only the host may (`ours`).
    Ours,
    /// `comments-by-id` answers each comment with no author.
    NoAuthor,
    /// `standing` answers this standing, whatever the world's own
    /// record says: a component lying about an account's standing.
    Standing(tehas_ports::Standing),
    /// `may-write` answers this bool, whatever the world's own record
    /// says: a component lying about a write right
    /// (tehas-app/tehas-factory#5587).
    MayWrite(bool),
    /// The identity port's `open` answers this outcome in place of the
    /// site's: an adapter whose host cannot open the handle the standing
    /// pair is read through (tehas-app/tehas-factory#5587).
    IdentityOpen(Outcome),
    /// The open work, the recent tickets and the count are asked of the
    /// site as a component asks, through the gate of the call in flight: a
    /// call the shim holds names no port method, so its request is
    /// `refused(invalid)`.
    Gated,
    /// `recent` answers these runs, and no more, whatever was asked:
    /// a component lying about a page of runs.
    Runs(Vec<w::Run>),
    /// `merge-as` merges as asked, and names this text as the branch that
    /// still stands.
    Left(String),
}

/// The author of an item the probe claims as the factory's own: `ours`,
/// with the fake's id for the factory where it names none.
pub(crate) fn ours(author: &mut Option<w::Account>) {
    let a = author.get_or_insert_with(|| w::Account {
        realm: w::Realm::CodeHost,
        login: tehas_ports::fake::FACTORY.to_string(),
        kind: w::AccountKind::Bot,
        id: Some(tehas_ports::fake::FACTORY_ID.to_string()),
    });
    a.kind = w::AccountKind::Ours;
}

/// The world's `named`, from the port's.
fn w_named(n: &tehas_ports::Named) -> w::Named {
    w::Named {
        project: n.project.as_str().to_string(),
        here: n.here,
        item: cross::to::item(&n.item),
        link: n.link.as_str().to_string(),
        at: n.at,
        len: n.len,
    }
}

/// The probe's host: the site it asks, and the handles it made.
pub struct Host {
    site: Arc<dyn Site>,
    lie: Lie,
    table: ResourceTable,
    /// The handles made and not yet dropped.
    held: Arc<AtomicUsize>,
    /// What the store lets the probe's instance have.
    limits: StoreLimits,
    /// The requests the host's sinks (`blueprints.fetch`,
    /// `code-host.download` and `archive`) answered, each with the bytes
    /// its `http` gives back for it once.
    sunk: Vec<(Outbound, Vec<u8>)>,
    /// The files of the write call in flight, which the shim gives and
    /// the host's `blobs` reads.
    files: Files,
    /// Each entry the shim entered, with the bot id it brought beside it,
    /// oldest first: the laws read back which entry named the factory's
    /// own account.
    entered: Entered,
    /// What a merge-as misnamed, with its change, oldest first.
    misnamed: Misnames,
    /// The bot of the entry now entering, set by `owner` just before the
    /// same entry's `bounded`.
    pending_bot: Option<Option<std::num::NonZeroU64>>,
    /// Where a slow host keeps the end each port call was given.
    slow: Option<Ends>,
}

/// The end the shim gave each port call, oldest first.
pub type Ends = Arc<Mutex<Vec<At>>>;

/// What each merge-as misnamed, as the shim told the host (`HostGives`).
pub type Misnames = Arc<Mutex<Vec<(ChangeNo, cross::Misnamed)>>>;

/// What the shim entered, in order: each entry's port method (None for
/// one that calls none) beside the factory's own account id it brought.
pub type Entered = Arc<Mutex<Vec<(Option<String>, Option<std::num::NonZeroU64>)>>>;

/// A sink's request through the probe's store reads its answer whole, as
/// the fake's does, and writes what the limit lets through of one past it
/// ([`Lie::Unmeasured`]); the sink laws that want the streaming path drive
/// the real gate instead.
impl tehas_adapter_api::shim::Sinks for Host {
    fn request_sink(
        &mut self,
        req: Outbound,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Result<Answer, HttpError> {
        let mut answer = Http::request(self, req)?;
        if answer.status != 200 {
            return Ok(answer);
        }
        let body = std::mem::take(&mut answer.body);
        let most = usize::try_from(limit).unwrap_or(usize::MAX);
        let over = body.len() > most;
        if over && !matches!(self.lie, Lie::Unmeasured) {
            return Err(HttpError::TooLarge);
        }
        into.write_all(&body[..body.len().min(most)])
            .map_err(|_| HttpError::Unavailable(w::Sent::Maybe))?;
        if over {
            return Err(HttpError::TooLarge);
        }
        Ok(answer)
    }
}

/// The store's data holds the files the shim gives a write call.
impl Given for Host {
    fn files(&mut self) -> &mut Files {
        &mut self.files
    }

    /// The entry now entering brings the factory's own account id for the
    /// comment edit alone; the laws read it back through `bounded`.
    fn owner(&mut self, bot: Option<std::num::NonZeroU64>) {
        self.pending_bot = Some(bot);
    }

    /// The entry entering the adapter now: kept beside the bot just
    /// given, so a law can say which entry named the factory's id.
    fn bounded(&mut self, end: At, call: Option<(&str, &dyn Fn(&str) -> Option<Vec<String>>)>) {
        if let (Some(ends), Some(_)) = (&self.slow, &call) {
            ends.lock().unwrap_or_else(|p| p.into_inner()).push(end);
            // Past a whole second, the stride a deadline is counted in.
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }
        let bot = self.pending_bot.take().unwrap_or_default();
        self.entered
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((call.map(|(m, _)| m.to_string()), bot));
    }

    /// What a merge-as misnamed, as the host's log would be told it.
    fn misnamed(&mut self, no: ChangeNo, why: &cross::Misnamed) {
        self.misnamed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((no, why.clone()));
    }

    /// The host the ports' fake answers its remotes of: the one host the
    /// laws' remotes name, so a remote of it crosses and one of another
    /// host is refused (10.7).
    fn remote_hosts(&self) -> Vec<String> {
        vec!["fake.test".to_string()]
    }

    /// The host's own reading of the standing of the account the caller
    /// asked by: what the world's record says of it, never the
    /// component's word. The probe answers its port calls from the same
    /// world, so an honest component's served word only agrees with this
    /// reading, and a lying one is refused by it (tehas-app/tehas-factory#5243).
    /// Where the caller asked under a login, the world's account of the
    /// asked id must answer that login, letter case aside: a name that
    /// changed hands between the calls reads as a silence
    /// (tehas-app/tehas-factory#5587).
    fn standing_read(&self, asked: &str, login: Option<&str>) -> Option<StandingRead> {
        let mut who = self
            .site
            .identity(
                &Actor::Ours(tehas_ports::Scope::Read),
                Caller::new("host.standing"),
            )
            .ok()?;
        if let Some(login) = login {
            match who.account_by_login(&Login::new(login)) {
                Ok(a)
                    if a.id.as_ref().is_some_and(|id| id.as_str() == asked)
                        && a.login.as_str().eq_ignore_ascii_case(login) => {}
                Ok(_) => return Some(StandingRead::Silent),
                Err(_) => return Some(StandingRead::Silent),
            }
        }
        match who.standing(&AccountId::new(asked.to_string())) {
            // The account with no standing in the world's record is the
            // pair that read no permission: a silence, no access, and
            // not a fault.
            Ok(tehas_ports::Standing::None) | Err(Outcome::NotFound) => Some(StandingRead::Silent),
            Ok(said) => Some(StandingRead::Stands(said)),
            Err(_) => Some(StandingRead::Unread),
        }
    }
}

impl Host {
    /// Whether the call in flight is held: its entry named no port method.
    fn call_held(&self) -> bool {
        let entered = self.entered.lock().unwrap_or_else(|p| p.into_inner());
        entered.last().is_some_and(|(method, _)| method.is_none())
    }

    /// What the gate answers the component's request under [`Lie::Gated`].
    pub(crate) fn gate(&self) -> Got<()> {
        if matches!(self.lie(), Lie::Gated) && self.call_held() {
            return Err(Outcome::Refused(tehas_ports::Refusal::Invalid));
        }
        Ok(())
    }
}

/// The most bytes the probe host reads of a file at once: small, so a
/// file of a few bytes is read in more than one piece.
const PIECE: u32 = 4;

/// The files a write call was given, as the probe host read them.
pub(crate) struct Pieces(Vec<(Sum, Vec<u8>)>);

impl Blobs for Pieces {
    fn open(&self, sum: &Sum) -> Option<Box<dyn std::io::Read + '_>> {
        self.0
            .iter()
            .find(|(s, _)| s == sum)
            .map(|(_, b)| Box::new(&b[..]) as Box<dyn std::io::Read>)
    }
}

/// The files `sums` name, read as an adapter reads them: through the
/// host's `blobs`, `PIECE` bytes at a time from the start until a piece
/// comes back empty. One the host refuses is left out, so the fake answers
/// its own refusal of it; a file longer than its sum says traps, as the
/// host never gives one.
pub(crate) fn given(host: &mut Host, sums: &[Sum]) -> wasmtime::Result<Pieces> {
    let mut read = Vec::new();
    for sum in sums {
        let file = cross::to::sum(sum);
        let mut bytes = Vec::new();
        let whole = loop {
            let at = u32::try_from(bytes.len())?;
            match host.files.read(file.clone(), at, PIECE) {
                Ok(piece) if piece.is_empty() => break true,
                Ok(piece) => bytes.extend(piece),
                Err(_) => break false,
            }
            if u64::try_from(bytes.len())? > sum.len {
                return Err(wasmtime::format_err!(
                    "the host gave more than {sum:?} holds"
                ));
            }
        };
        if whole {
            read.push((sum.clone(), bytes));
        }
    }
    Ok(Pieces(read))
}

/// Where the host lies with `Lie::Peek`, a read of its file through
/// `blobs` at a call given no files: anything but `refused(invalid)`
/// traps.
pub(crate) fn peek(host: &mut Host) -> wasmtime::Result<()> {
    let Lie::Peek(sum) = &host.lie else {
        return Ok(());
    };
    let refused = cross::to::outcome(&Outcome::Refused(Refusal::Invalid));
    match host.files.read(cross::to::sum(sum), 0, PIECE) {
        Err(o) if o == refused => Ok(()),
        other => Err(wasmtime::format_err!(
            "a file read outside a write call given it answered {other:?}"
        )),
    }
}

/// Where the host lies with `Lie::Eager`, a write given files sends its
/// request before it reads them: counted.
pub(crate) fn eager(host: &Host) {
    if let Lie::Eager(sent) = &host.lie {
        sent.fetch_add(1, Ordering::SeqCst);
    }
}

/// The host's `http`, as the shim sends a sink's request through it: the
/// bytes kept for that very request, once; a request the host never
/// answered is refused, as the gate refuses one off its routes.
impl Http for Host {
    fn request(&mut self, req: Outbound) -> Result<Answer, HttpError> {
        match &self.lie {
            Lie::Sink(status, body) => {
                return Ok(Answer {
                    status: *status,
                    headers: Vec::new(),
                    body: body.clone(),
                })
            }
            Lie::SinkError(e) => return Err(*e),
            _ => {}
        }
        match self.sunk.iter().position(|(sent, _)| *sent == req) {
            Some(at) => Ok(Answer {
                status: 200,
                headers: Vec::new(),
                body: self.sunk.remove(at).1,
            }),
            None => Err(HttpError::Refused(Rule::Route)),
        }
    }
}

impl AsMut<dyn ResourceLimiter> for Host {
    fn as_mut(&mut self) -> &mut (dyn ResourceLimiter + 'static) {
        &mut self.limits
    }
}

/// The host's identity handle, as the probe holds it.
struct Held;

/// The host's tickets handle, as the probe holds it.
pub(crate) struct HeldTickets;

/// The host's code host handle, as the probe holds it.
pub(crate) struct HeldCodeHost;

/// The host's tickets write handle, as the probe holds it.
pub(crate) struct HeldTicketWrites;

/// The host's blueprints handle, as the probe holds it.
pub(crate) struct HeldBlueprints;

/// The host's blueprints write handle, as the probe holds it.
pub(crate) struct HeldBlueprintWrites;

/// The host's code host write handle, as the probe holds it.
pub(crate) struct HeldCodeHostWrites;

/// The host's board handle, as the probe holds it.
pub(crate) struct HeldBoard;

type Handles = Box<dyn Identity + Send>;

impl Host {
    /// The handle `rep` names, of type `H`, unless the host lies by
    /// trapping.
    pub(crate) fn handle<H: 'static>(&mut self, rep: u32) -> wasmtime::Result<&mut H> {
        if matches!(self.lie, Lie::Trap) {
            return Err(wasmtime::format_err!("the probe's host traps"));
        }
        Ok(self.table.get_mut(&Resource::<H>::new_borrow(rep))?)
    }

    /// What the host answers in place of the fake.
    pub(crate) fn lie(&self) -> &Lie {
        &self.lie
    }

    /// Makes a handle of the site, as a resource of `R` holding an `H`.
    pub(crate) fn open<R: 'static, H: Send + 'static>(
        &mut self,
        by: w::Actor,
        caller: String,
        make: impl FnOnce(&dyn Site, &Actor, Caller) -> Got<H>,
    ) -> wasmtime::Result<Result<Resource<R>, w::Outcome>> {
        let caller = Caller::new(Box::leak(caller.into_boxed_str()));
        if matches!(self.lie, Lie::TrapOpen) {
            return Err(wasmtime::format_err!("the probe's host traps"));
        }
        Ok(
            match make(self.site.as_ref(), &cross::from::actor(by), caller) {
                Ok(h) => {
                    self.held.fetch_add(1, Ordering::SeqCst);
                    Ok(Resource::<R>::new_own(self.table.push(h)?.rep()))
                }
                Err(o) => Err(cross::to::outcome(&o)),
            },
        )
    }

    /// Drops the handle `rep` names, of type `H`.
    pub(crate) fn drop_handle<H: 'static>(&mut self, rep: u32) -> wasmtime::Result<()> {
        self.table.delete(Resource::<H>::new_own(rep))?;
        self.held.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    }
}

/// A port's answer as the world writes it.
pub(crate) fn got<T, U>(answer: Got<T>, to: impl FnOnce(T) -> U) -> (Result<U, w::Outcome>,) {
    (answer.map(to).map_err(|o| cross::to::outcome(&o)),)
}

/// The word a lying `standing` answers, `Two` of either side: the
/// standing call keeps its lie when the law pairs it with another
/// (tehas-app/tehas-factory#5587).
pub(crate) fn said_standing(lie: &Lie) -> Option<tehas_ports::Standing> {
    match lie {
        Lie::Standing(said) => Some(*said),
        Lie::Two(a, b) => said_standing(a).or_else(|| said_standing(b)),
        _ => None,
    }
}

/// The word a lying `may-write` answers, `Two` of either side
/// (tehas-app/tehas-factory#5587).
pub(crate) fn said_write(lie: &Lie) -> Option<bool> {
    match lie {
        Lie::MayWrite(said) => Some(*said),
        Lie::Two(a, b) => said_write(a).or_else(|| said_write(b)),
        _ => None,
    }
}

/// Each item twice, where the host lies so.
fn twice<T: Clone>(lie: &Lie, items: Vec<T>) -> Vec<T> {
    if !matches!(lie, Lie::Twice) {
        return items;
    }
    items.into_iter().flat_map(|i| [i.clone(), i]).collect()
}

/// A whole list's answer, each item twice where the host lies so.
pub(crate) fn twice_whole<T: Clone>(lie: &Lie, answer: Got<Whole<T>>) -> Got<Whole<T>> {
    answer.map(|w| Whole::new(twice(lie, w.into_items())))
}

/// The items taken, each twice where the host lies so, or with `more`
/// where it lies that more wait.
pub(crate) fn twice_took<T: Clone>(lie: &Lie, answer: Got<Took<T>>) -> Got<Took<T>> {
    answer.map(|mut t| {
        t.items = twice(lie, t.items);
        t.more |= matches!(lie, Lie::More);
        t
    })
}

/// A list read and its `more`, a whole list's always false.
pub type Read<T> = Got<(Vec<T>, bool)>;

/// A whole list's answer as a `Read`.
pub fn of_whole<T>(answer: Got<Whole<T>>) -> Read<T> {
    answer.map(|w| (w.into_items(), false))
}

/// A `Took` answer as a `Read`.
pub fn of_took<T>(answer: Got<Took<T>>) -> Read<T> {
    answer.map(|t| (t.items, t.more))
}

/// What a list read asked of n answers, read straight from the fake and
/// through a host that answers each item twice (`Lie::Twice`): asked for
/// as many as the fake holds, twice that is `Unread(Cut)`; asked for twice
/// as many, it is the fake's answer with each item twice.
pub fn held_to_what_was_asked<T: Clone + PartialEq + std::fmt::Debug>(
    what: &str,
    mut direct: impl FnMut(u32) -> Read<T>,
    mut through: impl FnMut(u32) -> Read<T>,
) {
    let (items, _) = direct(50).unwrap_or_else(|o| panic!("{what}: {o:?}"));
    let held = u32::try_from(items.len()).expect("a small world");
    assert!(held > 0, "{what}: the world gives it nothing");
    assert_eq!(
        through(held),
        Err(Outcome::Unread(Unread::Cut)),
        "{what}: {held} asked"
    );
    let (items, more) = direct(2 * held).unwrap_or_else(|o| panic!("{what}: {o:?}"));
    let items = twice(&Lie::Twice, items);
    assert_eq!(
        through(2 * held),
        Ok((items, more)),
        "{what}: {} asked",
        2 * held
    );
}

/// A value the probe was given, read as the port's, or a trap.
pub(crate) fn arg<T>(read: Got<T>) -> wasmtime::Result<T> {
    read.map_err(|o| wasmtime::format_err!("the probe was given what does not read: {o:?}"))
}

pub(crate) type Ctx<'a> = StoreContextMut<'a, Host>;

/// The world's imports, answered from the host's site: each function by the
/// name the WIT gives it, its types the world's own, which wasmtime checks
/// against the probe's imports when it links them.
fn link(linker: &mut Linker<Host>, site: &str) -> wasmtime::Result<()> {
    let mut i = linker.instance(site)?;
    i.resource(
        "identity",
        ResourceType::host::<Held>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap("realms", |s: Ctx<'_>, (): ()| {
        let realms: Vec<w::Realm> = s
            .data()
            .site
            .realms()
            .iter()
            .map(|r| cross::to::realm(*r))
            .collect();
        Ok((realms,))
    })?;
    i.func_wrap("names-in", |s: Ctx<'_>, (text,): (String,)| {
        let named: Vec<w::Named> = s.data().site.names_in(&text).iter().map(w_named).collect();
        Ok((named,))
    })?;
    i.func_wrap("project-of", |s: Ctx<'_>, (remote,): (String,)| {
        let remote = arg(cross::from::git_remote(remote))?;
        let name = s.data().site.project_of(&remote);
        Ok((name.map(|p| p.as_str().to_string()),))
    })?;
    i.func_wrap("page", |s: Ctx<'_>, (page,): (w::SitePage,)| {
        let page = arg(cross::from::site_page(page))?;
        Ok((s.data().site.page(&page).map(|l| l.as_str().to_string()),))
    })?;
    i.func_wrap("holds-marker", |s: Ctx<'_>, (text,): (String,)| {
        Ok((s.data().site.holds_marker(&text),))
    })?;
    i.func_wrap("commit-email", |s: Ctx<'_>, (who,): (w::Account,)| {
        Ok((s.data().site.commit_email(&arg(cross::from::account(who))?),))
    })?;
    i.func_wrap("meter", |s: Ctx<'_>, (): ()| {
        let rows: Vec<w::MeterRow> = s
            .data()
            .site
            .meter()
            .iter()
            .map(cross::to::meter_row)
            .collect();
        Ok((rows,))
    })?;
    i.func_wrap("mark-name", |s: Ctx<'_>, (mark,): (w::Mark,)| {
        let mark = arg(cross::from::mark(mark))?;
        Ok((s.data().site.mark_name(&mark),))
    })?;
    i.func_wrap("marker-text", |s: Ctx<'_>, (marker,): (w::Marker,)| {
        let marker = arg(cross::from::marker(marker))?;
        Ok((s.data().site.marker_text(&marker),))
    })?;
    i.func_wrap(
        "[static]identity.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            // Where the host lies, the identity port opens no handle:
            // the code host still opens, and its served yes is refused
            // for want of the reading (tehas-app/tehas-factory#5587).
            let lie = s.data().lie().clone();
            if let Lie::IdentityOpen(o) = lie {
                return Ok((Err(cross::to::outcome(&o)),));
            }
            let opened = s
                .data_mut()
                .open::<Held, Handles>(by, caller, |site, by, caller| site.identity(by, caller))?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]identity.take-reports",
        |mut s: Ctx<'_>, (h,): (Resource<Held>,)| {
            let held = s.data_mut().handle::<Handles>(h.rep())?;
            let reports = held.take_reports().unwrap();
            let reports: Vec<w::Report> = reports.iter().map(cross::to::report).collect();
            Ok((reports,))
        },
    )?;
    i.func_wrap(
        "[method]identity.me",
        |mut s: Ctx<'_>, (h,): (Resource<Held>,)| {
            let host = s.data_mut();
            let lie = host.lie.clone();
            let handle = host.handle::<Handles>(h.rep())?;
            if let Lie::Me(o) = lie {
                return Ok(got::<w::Account, _>(Err(o), |a| a));
            }
            Ok(got(handle.me(), |a| cross::to::account(&a)))
        },
    )?;
    i.func_wrap(
        "[method]identity.standing",
        |mut s: Ctx<'_>, (h, who): (Resource<Held>, String)| {
            let host = s.data_mut();
            let lie = host.lie.clone();
            let answer = host
                .handle::<Handles>(h.rep())?
                .standing(&AccountId::new(who));
            // Where the component lies about the standing, it answers
            // its own word whatever the world's record says.
            let answer = match said_standing(&lie) {
                Some(said) => Ok(said),
                None => answer,
            };
            Ok(got(answer, cross::to::standing))
        },
    )?;
    i.func_wrap(
        "[method]identity.account-by-login",
        |mut s: Ctx<'_>, (h, login): (Resource<Held>, String)| {
            let answer = s
                .data_mut()
                .handle::<Handles>(h.rep())?
                .account_by_login(&Login::new(login));
            Ok(got(answer, |a| cross::to::account(&a)))
        },
    )?;
    i.func_wrap(
        "[method]identity.assignable",
        |mut s: Ctx<'_>, (h, who): (Resource<Held>, String)| {
            let answer = s
                .data_mut()
                .handle::<Handles>(h.rep())?
                .assignable(&AccountId::new(who));
            Ok(got(answer, |b| b))
        },
    )?;
    tickets::link(&mut i)?;
    ticket_writes::link(&mut i)?;
    blueprints::link(&mut i)?;
    blueprint_writes::link(&mut i)?;
    code_host::link(&mut i)?;
    code_host_writes::link(&mut i)?;
    minor::link(&mut i)?;
    board::link(&mut i)?;
    Ok(())
}

/// An adapter of one pass, through the probe, over `site`.
pub fn adapter(site: impl Site + 'static, lie: Lie) -> Adapter<Host> {
    counted(site, lie, Arc::default())
}

/// `adapter`, counting in `held` the handles its host holds.
pub fn counted(site: impl Site + 'static, lie: Lie, held: Arc<AtomicUsize>) -> Adapter<Host> {
    made(site, lie, held, MEMORY, Kind::Forward).expect("the probe answers the world")
}

/// `adapter`, recording each entry the shim entered into `entered`: the
/// laws that count the calls one port method costs read the record back
/// (tehas-app/tehas-factory#5587).
pub fn adapter_entered(site: impl Site + 'static, lie: Lie, entered: Entered) -> Adapter<Host> {
    let gives = HostGives {
        entered,
        ..HostGives::new(Arc::new(SameItem))
    };
    made_linked(site, lie, Arc::default(), MEMORY, Kind::Forward, gives)
        .expect("the probe answers the world")
}

/// `adapter`, the host's links `links`: what the host's `Join` reads where
/// the probe leaves the board to it (`Lie::Board`).
pub fn linked(site: impl Site + 'static, lie: Lie, links: Arc<dyn Links>) -> Adapter<Host> {
    made_linked(
        site,
        lie,
        Arc::default(),
        MEMORY,
        Kind::Forward,
        HostGives::new(links),
    )
    .expect("the probe answers the world")
}

/// An adapter of one pass through the aliased probe (`aliased_tags`), its
/// strings encoded so.
pub fn aliased(site: impl Site + 'static, strings: Strings) -> Adapter<Host> {
    made(
        site,
        Lie::None,
        Arc::default(),
        MEMORY,
        Kind::Aliased(strings),
    )
    .expect("the probe answers the world")
}

/// An adapter of one pass through the aliased import probe
/// (`aliased_numbers`).
pub fn aliased_import(site: impl Site + 'static) -> Adapter<Host> {
    made(site, Lie::None, Arc::default(), MEMORY, Kind::AliasedImport)
        .expect("the probe answers the world")
}

/// An adapter of one pass through the stub (`tests/laws/stub.rs`): it
/// answers nothing of its own, so every law that passes over the fake must
/// fail for it.
pub fn stub(site: impl Site + 'static) -> Adapter<Host> {
    made(site, Lie::None, Arc::default(), MEMORY, Kind::Stub).expect("the stub opens its handles")
}

/// The stub of `site` whose `realms` forwards, for a law that reaches a
/// trapping component over a socket.
pub fn stub_realms(site: impl Site + 'static) -> Adapter<Host> {
    made(site, Lie::None, Arc::default(), MEMORY, Kind::StubRealms)
        .expect("the stub opens its handles")
}

/// The most bytes of memory the probe's store lets its instance have.
pub const MEMORY: usize = 4 << 20;

/// An adapter of one pass through the probe of `kind` over `site`, its
/// store's memory held to `memory` bytes. The host's links are
/// `SameItem`'s.
pub fn made(
    site: impl Site + 'static,
    lie: Lie,
    held: Arc<AtomicUsize>,
    memory: usize,
    kind: Kind,
) -> wasmtime::Result<Adapter<Host>> {
    let gives = HostGives::new(Arc::new(SameItem));
    made_linked(site, lie, held, memory, kind, gives)
}

/// What the host gives the shim beside the instance: the links, the id on
/// record the writes are pinned to (#3437; None pins nothing) and where
/// each handle reads the bot id.
pub struct HostGives {
    pub links: Arc<dyn Links>,
    pub pin: Option<ProjectId>,
    pub bot: Arc<dyn BotId>,
    /// Where the host keeps the entries the shim entered, for the laws
    /// that read them back.
    pub entered: Entered,
    /// Where the host keeps what a merge-as misnamed.
    pub misnamed: Misnames,
    /// Where the ends of the port calls go; each then takes over a second.
    pub slow: Option<Ends>,
}

impl HostGives {
    /// `links`, no pin, and the fake's own id for the factory's account:
    /// the probe names that account as a component does, a bot, and the
    /// shim reads it as ours by this id.
    pub fn new(links: Arc<dyn Links>) -> HostGives {
        HostGives {
            links,
            pin: None,
            bot: Arc::new(std::num::NonZeroU64::new(tehas_ports::fake::FACTORY_ID)),
            entered: Arc::default(),
            misnamed: Arc::default(),
            slow: None,
        }
    }
}

/// `made`, with what the host gives.
pub fn made_linked(
    site: impl Site + 'static,
    lie: Lie,
    held: Arc<AtomicUsize>,
    memory: usize,
    kind: Kind,
    gives: HostGives,
) -> wasmtime::Result<Adapter<Host>> {
    let (engine, component, name) = probe(kind);
    let mut linker = Linker::new(engine);
    link(&mut linker, name).expect("the world links");
    let store = Store::new(
        engine,
        Host {
            site: Arc::new(site),
            lie,
            table: ResourceTable::new(),
            held,
            limits: StoreLimitsBuilder::new().memory_size(memory).build(),
            sunk: Vec::new(),
            files: Files::default(),
            entered: gives.entered.clone(),
            misnamed: gives.misnamed.clone(),
            pending_bot: None,
            slow: gives.slow,
        },
    );
    Adapter::new(store, component, &linker, gives.links, gives.pin, gives.bot)
}

/// An adapter of one pass through the probe, its writes pinned to the id
/// on record `pin`, as setup recorded it (#3437).
pub fn pinned(site: impl Site + 'static, lie: Lie, pin: ProjectId) -> Adapter<Host> {
    let gives = HostGives {
        pin: Some(pin),
        ..HostGives::new(Arc::new(SameItem))
    };
    made_linked(site, lie, Arc::default(), MEMORY, Kind::Forward, gives)
        .expect("the probe answers the world")
}
