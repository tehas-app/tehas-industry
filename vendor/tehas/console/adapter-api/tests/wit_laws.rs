//! The laws of the adapter's world, `api/adapter/adapter.wit`
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.2): its name and
//! version, what it imports and exports, its handles, no 64-bit unsigned
//! integer, no recursive type, the realms of revision 12, `unknown` last
//! where an enum may grow, and no function that hands a secret across.
//! The credential interface of `api/adapter/credential.wit` is held to
//! its shape here too, and the laws of the ports' credential port run
//! over the ports' own fake.

use std::path::PathBuf;

use tehas_ports::fake::{FakeSite, World, FAKE_APP, FAKE_CLIENT, FAKE_KEY, TOKEN_LIFE};
use tehas_ports::{
    AccountKind, Credentials, Keyring, Login, Outcome, Passing, PersonKey, PortName, ProjectId,
    Reports, Scope, Sent, SetupCode, SignInCode, Standing, WebLink,
};
use wit_parser::{PackageId, Resolve, Type, TypeDefKind, WorldId, WorldItem};

fn world() -> (Resolve, PackageId, WorldId) {
    let mut resolve = Resolve::new();
    let (package, _) = resolve
        .push_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../api/adapter"))
        .unwrap_or_else(|e| panic!("api/adapter does not resolve: {e:?}"));
    let world = resolve
        .select_world(&[package], Some("adapter"))
        .expect("the world adapter");
    (resolve, package, world)
}

/// The interfaces of the world's own package that `items` names.
fn names(
    resolve: &Resolve,
    package: PackageId,
    items: impl Iterator<Item = wit_parser::WorldKey>,
) -> Vec<String> {
    let mut out: Vec<String> = items
        .map(|k| match k {
            wit_parser::WorldKey::Interface(id) => {
                let i = &resolve.interfaces[id];
                assert_eq!(
                    i.package,
                    Some(package),
                    "{:?} is another package's",
                    i.name
                );
                i.name.clone().unwrap_or_default()
            }
            wit_parser::WorldKey::Name(name) => format!("{name} of its own"),
        })
        .collect();
    out.sort();
    out
}

#[test]
fn the_world_is_tehas_adapter_3_1_0() {
    let (resolve, package, _) = world();
    let name = &resolve.packages[package].name;
    assert_eq!(
        (
            name.namespace.as_str(),
            name.name.as_str(),
            name.version.as_ref().map(|v| v.to_string())
        ),
        ("tehas", "adapter", Some("3.1.0".to_string()))
    );
}

#[test]
fn the_world_imports_its_type_owner_the_network_the_log_and_the_files_and_exports_both_interfaces()
{
    let (resolve, package, world) = world();
    let w = &resolve.worlds[world];
    assert_eq!(
        names(&resolve, package, w.imports.keys().cloned()),
        ["blobs", "http", "log", "outcome"]
    );
    assert_eq!(
        names(&resolve, package, w.exports.keys().cloned()),
        ["credential", "site"]
    );
    // Each import's functions: the type owner holds none, `http` its one
    // request, `log` its one line and `blobs` its one read.
    let mut functions: Vec<(String, Vec<String>)> = w
        .imports
        .values()
        .map(|item| {
            let WorldItem::Interface { id, .. } = item else {
                panic!("the world imports a function or a type of its own");
            };
            let i = &resolve.interfaces[*id];
            (
                i.name.clone().unwrap_or_default(),
                i.functions.keys().cloned().collect(),
            )
        })
        .collect();
    functions.sort();
    assert_eq!(
        functions,
        [
            ("blobs".to_string(), vec!["read".to_string()]),
            ("http".to_string(), vec!["request".to_string()]),
            ("log".to_string(), vec!["log".to_string()]),
            ("outcome".to_string(), vec![]),
        ]
    );
}

#[test]
fn the_package_holds_one_world() {
    let (resolve, package, _) = world();
    let worlds: Vec<&str> = resolve.packages[package]
        .worlds
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(worlds, ["adapter"], "a second world beside the adapter's");
}

#[test]
fn no_u64_crosses() {
    let (resolve, _, _) = world();
    for (_, t) in resolve.types.iter() {
        let found = match &t.kind {
            TypeDefKind::Type(Type::U64) | TypeDefKind::List(Type::U64) => true,
            TypeDefKind::Option(Type::U64) => true,
            TypeDefKind::Record(r) => r.fields.iter().any(|f| f.ty == Type::U64),
            TypeDefKind::Variant(v) => v.cases.iter().any(|c| c.ty == Some(Type::U64)),
            TypeDefKind::Tuple(t) => t.types.contains(&Type::U64),
            TypeDefKind::Result(r) => r.ok == Some(Type::U64) || r.err == Some(Type::U64),
            _ => false,
        };
        assert!(!found, "{:?} holds a u64", t.name);
    }
    for (_, f) in resolve
        .interfaces
        .iter()
        .flat_map(|(_, i)| i.functions.iter())
    {
        assert!(
            f.params.iter().all(|p| p.ty != Type::U64) && f.result != Some(Type::U64),
            "{} takes or answers a u64",
            f.name
        );
    }
}

fn owner_type<'a>(resolve: &'a Resolve, name: &str) -> &'a TypeDefKind {
    let owner = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("outcome"))
        .map(|(_, i)| i)
        .expect("the type owner");
    let id = owner
        .types
        .get(name)
        .unwrap_or_else(|| panic!("no type {name}"));
    &resolve.types[*id].kind
}

#[test]
fn the_realms_are_the_three_roles() {
    let (resolve, _, _) = world();
    let TypeDefKind::Enum(e) = owner_type(&resolve, "realm") else {
        panic!("realm is not an enum");
    };
    let cases: Vec<&str> = e.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(cases, ["code-host", "issues", "tickets"]);
}

#[test]
fn an_enum_that_may_grow_ends_in_unknown_and_an_outcome_is_closed() {
    let (resolve, _, _) = world();
    for name in [
        "scope",
        "refusal",
        "pool",
        "unread",
        "port-name",
        "account-kind",
        "mark",
        "act",
        "state",
        "choice",
        "kind",
        "marker",
        "marker-inner",
        "marker-kind",
        "happened",
        "happened-kind",
        "change-happened",
        "closer",
        "verdict",
        "conclusion",
        "overall",
        "merge-how",
        "takeover",
    ] {
        let cases: Vec<String> = match owner_type(&resolve, name) {
            TypeDefKind::Enum(e) => e.cases.iter().map(|c| c.name.clone()).collect(),
            TypeDefKind::Variant(v) => v.cases.iter().map(|c| c.name.clone()).collect(),
            other => panic!("{name} is {other:?}"),
        };
        assert_eq!(cases.last().map(String::as_str), Some("unknown"), "{name}");
    }
    let TypeDefKind::Variant(v) = owner_type(&resolve, "outcome") else {
        panic!("outcome is not a variant");
    };
    assert!(v.cases.iter().all(|c| c.name != "unknown"));
}

/// Whether `f` answers `result<_, outcome>`: it carries nothing across
/// but the outcome itself.
fn answers_only_the_outcome(resolve: &Resolve, f: &wit_parser::Function) -> bool {
    let Some(Type::Id(answer)) = f.result else {
        return false;
    };
    let TypeDefKind::Result(r) = &resolve.types[answer].kind else {
        return false;
    };
    r.ok.is_none()
        && r.err.is_some_and(
            |e| matches!(e, Type::Id(id) if resolve.types[id].name.as_deref() == Some("outcome")),
        )
}

#[test]
fn no_function_hands_a_secret_across() {
    let (resolve, _, _) = world();
    for (_, i) in resolve.interfaces.iter() {
        for (name, f) in i.functions.iter() {
            for secret in ["token", "token-over", "signed-in", "secret"] {
                if name.ends_with(&format!(".{secret}")) || name == secret {
                    // A credential call may be named for a secret it
                    // exchanges: asked so, it crosses nothing, taking
                    // no argument and answering nothing but the
                    // outcome. The host fills the row and reads the
                    // answer.
                    assert!(
                        f.params.is_empty() && answers_only_the_outcome(&resolve, f),
                        "{name} crosses"
                    );
                }
            }
        }
        for name in i.types.keys() {
            assert!(
                !["token", "secret", "remote", "git-credential"].contains(&name.as_str()),
                "{name} crosses"
            );
        }
    }
}

fn site(resolve: &Resolve) -> &wit_parser::Interface {
    resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("site"))
        .map(|(_, i)| i)
        .expect("the site")
}

#[test]
fn the_site_holds_a_resource_for_each_handle_it_makes() {
    let (resolve, _, _) = world();
    let site = site(&resolve);
    let mut resources: Vec<&str> = site
        .types
        .iter()
        .filter(|(_, id)| matches!(resolve.types[**id].kind, TypeDefKind::Resource))
        .map(|(name, _)| name.as_str())
        .collect();
    resources.sort();
    assert_eq!(
        resources,
        [
            "blueprint-writes",
            "blueprints",
            "board",
            "code-host",
            "code-host-writes",
            "identity",
            "runs",
            "ticket-writes",
            "tickets"
        ]
    );
    for resource in resources {
        for method in ["open", "take-reports"] {
            let name = if method == "open" {
                format!("[static]{resource}.open")
            } else {
                format!("[method]{resource}.{method}")
            };
            assert!(site.functions.contains_key(&name), "{name}");
        }
    }
    for read in ["tickets", "blueprints", "code-host"] {
        for cites in ["cite", "link"] {
            let name = format!("[method]{read}.{cites}");
            assert!(site.functions.contains_key(&name), "{name}");
        }
    }
}

/// A type as the WIT writes it: named types by name, options, lists,
/// tuples and results spelled out.
fn shape(resolve: &Resolve, ty: &Type) -> String {
    match ty {
        Type::U8 => "u8".to_string(),
        Type::U32 => "u32".to_string(),
        Type::U64 => "u64".to_string(),
        Type::S64 => "s64".to_string(),
        Type::Bool => "bool".to_string(),
        Type::String => "string".to_string(),
        Type::Id(id) => match &resolve.types[*id].kind {
            TypeDefKind::Option(t) => format!("option<{}>", shape(resolve, t)),
            TypeDefKind::List(t) => format!("list<{}>", shape(resolve, t)),
            TypeDefKind::Tuple(t) => format!(
                "tuple<{}>",
                t.types
                    .iter()
                    .map(|t| shape(resolve, t))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            TypeDefKind::Result(r) => format!(
                "result<{}, {}>",
                r.ok.as_ref()
                    .map(|t| shape(resolve, t))
                    .unwrap_or_else(|| "_".to_string()),
                r.err
                    .as_ref()
                    .map(|t| shape(resolve, t))
                    .unwrap_or_default()
            ),
            TypeDefKind::Handle(wit_parser::Handle::Own(id)) => {
                resolve.types[*id].name.clone().expect("a named resource")
            }
            TypeDefKind::Handle(wit_parser::Handle::Borrow(id)) => {
                format!(
                    "borrow {}",
                    resolve.types[*id].name.clone().expect("a named resource")
                )
            }
            other => resolve.types[*id]
                .name
                .clone()
                .unwrap_or_else(|| panic!("an unnamed {other:?}")),
        },
        other => panic!("an unexpected {other:?}"),
    }
}

/// One expected method: its name, its arguments, its answer.
type Method = (String, Vec<(String, String)>, String);

fn m(name: impl Into<String>, params: &[(&str, &str)], result: &str) -> Method {
    (
        name.into(),
        params
            .iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect(),
        result.to_string(),
    )
}

/// The functions of the resource `owner`, in the WIT's order.
fn held(resolve: &Resolve, owner: &str) -> Vec<Method> {
    let site = site(resolve);
    let mut held: Vec<Method> = Vec::new();
    for f in site.functions.values() {
        let of = match &f.kind {
            wit_parser::FunctionKind::Method(r) | wit_parser::FunctionKind::Static(r) => {
                resolve.types[*r].name.clone().unwrap_or_default()
            }
            _ => continue,
        };
        if of != owner {
            continue;
        }
        held.push((
            f.name.clone(),
            f.params
                .iter()
                // The method's own handle is not an argument of the WIT's.
                .filter(|p| p.name != "self")
                .map(|p| (p.name.clone(), shape(resolve, &p.ty)))
                .collect(),
            f.result
                .as_ref()
                .map(|t| shape(resolve, t))
                .unwrap_or_default(),
        ));
    }
    held
}

/// The write resource holds its own trait's methods alone, in the design's
/// order, names and argument order, and none of the reads: the host pairs
/// it with the read handle it opens for the same actor and caller (Q-12).
#[test]
fn the_ticket_writes_resource_holds_its_own_methods_in_the_writers_order() {
    let (resolve, _, _) = world();
    let held = held(&resolve, "ticket-writes");
    let did = "[method]ticket-writes.";
    let o = "result<_, outcome>";
    let key = ("key", "ticket-key");
    assert_eq!(
        held,
        [
            m(
                "[static]ticket-writes.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<ticket-writes, outcome>"
            ),
            m(did.to_string() + "take-reports", &[], "list<report>"),
            m(
                did.to_string() + "apply",
                &[key, ("step", "step")],
                "tuple<applied-step-part, option<posted-comment-id>>"
            ),
            m(did.to_string() + "prepare", &[], "result<_, unprepared>"),
            m(did.to_string() + "prepare-one", &[("mark", "mark")], o),
            m(did.to_string() + "ensure-mark", &[("spec", "mark-spec")], o),
            m(did.to_string() + "mark", &[key, ("mark", "mark")], o),
            m(did.to_string() + "unmark", &[key, ("mark", "mark")], o),
            m(
                did.to_string() + "close",
                &[key, ("reason", "close-reason")],
                o
            ),
            m(
                did.to_string() + "close-at",
                &[key, ("reason", "close-reason")],
                "result<option<at>, outcome>"
            ),
            m(
                did.to_string() + "note",
                &[key, ("body", "string"), ("markers", "list<marker>")],
                "result<posted-comment-id, outcome>"
            ),
            m(
                did.to_string() + "file",
                &[("new", "new-ticket")],
                "result<posted-ticket-key, outcome>"
            ),
            m(
                did.to_string() + "edit",
                &[
                    key,
                    ("title", "option<string>"),
                    ("text", "option<string>"),
                    ("markers", "marker-edit"),
                    ("since", "revision"),
                ],
                "result<web-link, outcome>"
            ),
            m(
                did.to_string() + "set-kind",
                &[key, ("kind", "option<kind>")],
                o
            ),
            m(did.to_string() + "wait-on", &[key, ("on", "item")], o),
            m(did.to_string() + "stop-waiting", &[key, ("on", "item")], o),
            m(did.to_string() + "assign", &[key, ("who", "account-id")], o),
            m(
                did.to_string() + "add-part",
                &[("parent", "ticket-key"), ("child", "ticket-key")],
                o
            ),
            m(
                did.to_string() + "new-target",
                &[("title", "string"), ("due", "option<at>")],
                "result<target-id, outcome>"
            ),
            m(
                did.to_string() + "edit-target",
                &[("id", "target-id"), ("edit", "target-edit")],
                o
            ),
            m(
                did.to_string() + "set-target",
                &[key, ("target", "option<target-id>")],
                o
            ),
        ]
    );
}

/// The site's own functions, beside its handles: the realms, the meter,
/// a mark's name, a marker's text, the naming of the instance, which the
/// host speaks once before the first handle opens, and the five pure
/// answers: what a text names, what a remote reads back to, a page's
/// address, whether a text holds a marker, and a commit email.
/// `Site::until` is not one of them: the host answers it (10.2).
#[test]
fn the_site_answers_its_realms_meter_marks_and_markers_and_no_deadline() {
    let (resolve, _, _) = world();
    let site = site(&resolve);
    let mut own: Vec<&str> = site
        .functions
        .values()
        .filter(|f| matches!(f.kind, wit_parser::FunctionKind::Freestanding))
        .map(|f| f.name.as_str())
        .collect();
    own.sort();
    assert_eq!(
        own,
        [
            "commit-email",
            "configure-instance",
            "holds-marker",
            "mark-name",
            "marker-text",
            "meter",
            "names-in",
            "page",
            "project-of",
            "realms",
        ]
    );
    assert!(!site.functions.keys().any(|n| n.contains("until")));
    let TypeDefKind::Record(row) = owner_type(&resolve, "meter-row") else {
        panic!("meter-row is not a record");
    };
    let fields: Vec<(&str, String)> = row
        .fields
        .iter()
        .map(|f| {
            let ty = match f.ty {
                Type::U32 => "u32".to_string(),
                Type::Id(id) => resolve.types[id].name.clone().unwrap_or_default(),
                other => format!("{other:?}"),
            };
            (f.name.as_str(), ty)
        })
        .collect();
    assert_eq!(
        fields,
        [
            ("caller", "caller".to_string()),
            ("port", "port-name".to_string()),
            ("pool", "pool".to_string()),
            ("calls", "u32".to_string()),
            ("points", "u32".to_string()),
        ]
    );
}

/// The five pure answers, whole: `names-in` answers the named record over
/// the text, `project-of` reads a remote back to a project, `page` asks a
/// page and answers a link, `holds-marker` answers a bool, and
/// `commit-email` answers a string. Each option answers none where the
/// site has none. Beside them the fields this pass adds: a mark-held's
/// making time, a part's title and link, and a ticket change's parts.
#[test]
fn the_pure_answers_stand_in_the_world_with_the_new_fields() {
    let (resolve, _, _) = world();
    let site = site(&resolve);
    let call_shape = |name: &str| -> (String, String) {
        let f = site
            .functions
            .get(name)
            .unwrap_or_else(|| panic!("{name} is none"));
        let params: Vec<String> = f.params.iter().map(|p| shape(&resolve, &p.ty)).collect();
        let answer = f
            .result
            .as_ref()
            .map(|t| shape(&resolve, t))
            .unwrap_or_else(|| "_".to_string());
        (params.join("+"), answer)
    };
    assert_eq!(
        call_shape("names-in"),
        ("string".to_string(), "list<named>".to_string())
    );
    assert_eq!(
        call_shape("project-of"),
        ("git-remote".to_string(), "option<project-name>".to_string())
    );
    assert_eq!(
        call_shape("page"),
        ("site-page".to_string(), "option<web-link>".to_string())
    );
    assert_eq!(
        call_shape("holds-marker"),
        ("string".to_string(), "bool".to_string())
    );
    assert_eq!(
        call_shape("commit-email"),
        ("account".to_string(), "option<string>".to_string())
    );
    let TypeDefKind::Record(row) = owner_type(&resolve, "named") else {
        panic!("named is not a record");
    };
    let names: Vec<&str> = row.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["project", "here", "item", "link", "at", "len"]);
    let TypeDefKind::Variant(v) = owner_type(&resolve, "site-page") else {
        panic!("site-page is not a variant");
    };
    let cases: Vec<(&str, Option<String>)> = v
        .cases
        .iter()
        .map(|c| (c.name.as_str(), c.ty.as_ref().map(|t| shape(&resolve, t))))
        .collect();
    assert_eq!(
        cases,
        [
            ("project", None),
            ("tickets", Some("filter".to_string())),
            ("unknown", None),
        ]
    );
    for (what, field) in [
        ("mark-held", "created"),
        ("part", "title"),
        ("part", "link"),
        ("ticket-change", "parts"),
    ] {
        let TypeDefKind::Record(row) = owner_type(&resolve, what) else {
            panic!("{what} is not a record");
        };
        assert!(
            row.fields.iter().any(|f| f.name == field),
            "{what} holds no {field}"
        );
    }
}

/// The blueprints' read resource holds the twelve methods of its trait,
/// with `cite` and `link` before them, in design 2.2's order, names,
/// argument order and answers; `fetch` is a sink, answering the request
/// the host sends (10.2).
#[test]
fn the_blueprints_resource_holds_its_reads_in_the_designs_order() {
    let (resolve, _, _) = world();
    let r = "[method]blueprints.";
    let no = ("no", "blueprint-no");
    let nos = ("nos", "list<blueprint-no>");
    let bound = ("bound", "bound");
    let edits_each = "list<tuple<blueprint-no, result<whole-edit, outcome>>>";
    assert_eq!(
        held(&resolve, "blueprints"),
        [
            m(
                "[static]blueprints.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<blueprints, outcome>"
            ),
            m(r.to_string() + "take-reports", &[], "list<report>"),
            m(r.to_string() + "cite", &[("what", "cite")], "string"),
            m(
                r.to_string() + "link",
                &[("what", "cite")],
                "option<web-link>"
            ),
            m(r.to_string() + "untold", &[], "list<untold>"),
            m(
                r.to_string() + "blueprint",
                &[no, ("depth", "depth")],
                "result<blueprint, outcome>"
            ),
            m(
                r.to_string() + "several",
                &[nos, ("depth", "depth")],
                "list<tuple<blueprint-no, result<blueprint, outcome>>>"
            ),
            m(
                r.to_string() + "comments",
                &[no, bound],
                "result<whole-comment, outcome>"
            ),
            m(
                r.to_string() + "comments-by-id",
                &[("ids", "list<comment-id>")],
                "list<tuple<comment-id, result<comment, outcome>>>"
            ),
            m(
                r.to_string() + "body-edits",
                &[no, bound],
                "result<whole-edit, outcome>"
            ),
            m(r.to_string() + "body-edits-of", &[nos, bound], edits_each),
            m(
                r.to_string() + "body-edits-together",
                &[nos, bound],
                &format!("result<{edits_each}, outcome>")
            ),
            m(
                r.to_string() + "search",
                &[
                    ("words", "string"),
                    ("within", "within"),
                    ("open", "option<bool>"),
                    ("first", "u32"),
                ],
                "result<took-blueprint-hit, outcome>"
            ),
            m(
                r.to_string() + "attachments",
                &[no],
                "result<whole-attachment, outcome>"
            ),
            m(
                r.to_string() + "attachments-in",
                &[("text", "string")],
                "list<attachment>"
            ),
            m(
                r.to_string() + "fetch",
                &[("a", "attachment-id"), ("limit", "string")],
                "result<outbound, outcome>"
            ),
            m(
                r.to_string() + "delta",
                &[("from", "option<cursor>"), bound],
                "result<blueprint-delta, outcome>"
            ),
        ]
    );
}

/// The sink's answer is the `http` interface's own `outbound`, the request
/// `http.request` takes, used by the site, never a second shape.
#[test]
fn a_sink_answers_the_networks_own_outbound() {
    let (resolve, _, _) = world();
    let site = site(&resolve);
    let fetch = &site.functions["[method]blueprints.fetch"];
    let Some(Type::Id(answer)) = fetch.result else {
        panic!("fetch answers a result")
    };
    let TypeDefKind::Result(r) = &resolve.types[answer].kind else {
        panic!("fetch answers a result")
    };
    let Some(Type::Id(ok)) = r.ok else {
        panic!("a sink answers a request")
    };
    let used = match &resolve.types[ok].kind {
        TypeDefKind::Type(Type::Id(used)) => *used,
        other => panic!("outbound is used from http, not {other:?}"),
    };
    let owner = match resolve.types[used].owner {
        wit_parser::TypeOwner::Interface(i) => resolve.interfaces[i].name.clone(),
        _ => None,
    };
    assert_eq!(owner.as_deref(), Some("http"));
    assert_eq!(resolve.types[used].name.as_deref(), Some("outbound"));
}

/// The blueprints' write resource holds its own trait's four methods
/// alone, `open` written `open-blueprint` since `open` is the
/// constructor's, in design 2.2's order, names, argument order and
/// answers, and none of the reads (Q-12).
#[test]
fn the_blueprint_writes_resource_holds_its_own_methods_in_the_designs_order() {
    let (resolve, _, _) = world();
    let w = "[method]blueprint-writes.";
    let no = ("no", "blueprint-no");
    let link = "result<web-link, outcome>";
    assert_eq!(
        held(&resolve, "blueprint-writes"),
        [
            m(
                "[static]blueprint-writes.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<blueprint-writes, outcome>"
            ),
            m(w.to_string() + "take-reports", &[], "list<report>"),
            m(
                w.to_string() + "open-blueprint",
                &[("new", "new-blueprint")],
                "result<posted-blueprint-no, outcome>"
            ),
            m(
                w.to_string() + "edit",
                &[
                    no,
                    ("title", "option<string>"),
                    ("body", "option<string>"),
                    ("markers", "marker-edit"),
                    ("since", "revision"),
                ],
                link
            ),
            m(
                w.to_string() + "comment",
                &[no, ("body", "string"), ("markers", "list<marker>")],
                "result<posted-comment-id, outcome>"
            ),
            m(
                w.to_string() + "edit-comment",
                &[
                    ("id", "comment-id"),
                    ("body", "string"),
                    ("markers", "marker-edit"),
                    ("since", "revision"),
                ],
                link
            ),
        ]
    );
}

/// The interface of the outcome type a function answers with: the type it
/// uses, through its alias, and the interface that owns that.
fn owner_of(resolve: &Resolve, ty: Type) -> (Option<String>, Option<String>) {
    let Type::Id(mut id) = ty else {
        panic!("a named type")
    };
    while let TypeDefKind::Type(Type::Id(used)) = resolve.types[id].kind {
        id = used;
    }
    let owner = match resolve.types[id].owner {
        wit_parser::TypeOwner::Interface(i) => resolve.interfaces[i].name.clone(),
        _ => None,
    };
    (owner, resolve.types[id].name.clone())
}

/// `blobs` reads a piece of a file the write call in flight was given, by
/// its sum, and answers bytes or the outcome; its `sum` and `outcome` are
/// the type owner's, and it defines no type of its own.
#[test]
fn the_blobs_interface_reads_a_piece_of_a_given_file_by_its_sum() {
    let (resolve, _, _) = world();
    let (_, blobs) = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("blobs"))
        .expect("the blobs interface");
    let read: Vec<Method> = blobs
        .functions
        .values()
        .map(|f| {
            (
                f.name.clone(),
                f.params
                    .iter()
                    .map(|p| (p.name.clone(), shape(&resolve, &p.ty)))
                    .collect(),
                f.result
                    .as_ref()
                    .map(|t| shape(&resolve, t))
                    .unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        read,
        [m(
            "read",
            &[("file", "sum"), ("at", "u32"), ("len", "u32")],
            "result<list<u8>, outcome>"
        )]
    );
    let mut types: Vec<(Option<String>, Option<String>)> = blobs
        .types
        .values()
        .map(|id| owner_of(&resolve, Type::Id(*id)))
        .collect();
    types.sort();
    assert_eq!(
        types,
        [
            (Some("outcome".into()), Some("outcome".into())),
            (Some("outcome".into()), Some("sum".into())),
        ]
    );
}

/// The code host's sinks, `download` and `archive`, answer the request
/// the host sends, `http`'s own `outbound`, in the argument names and
/// orders of design 2.2, and `remote` answers the URL alone: `git-remote`
/// is text, and no credential type crosses (10.2).
#[test]
fn the_code_host_streams_as_sinks_and_answers_its_remote_as_a_url() {
    let (resolve, _, _) = world();
    let r = "[method]code-host.";
    let held = held(&resolve, "code-host");
    for want in [
        m(
            r.to_string() + "download",
            &[
                ("tag", "tag-name"),
                ("file", "file-name"),
                ("limit", "string"),
            ],
            "result<outbound, outcome>",
        ),
        m(
            r.to_string() + "archive",
            &[("at", "commit-id"), ("limit", "string")],
            "result<outbound, outcome>",
        ),
        m(
            r.to_string() + "remote",
            &[("access", "access")],
            "result<git-remote, outcome>",
        ),
        m(
            r.to_string() + "diff",
            &[("no", "change-no"), ("limit", "string")],
            "result<outbound, outcome>",
        ),
        m(
            r.to_string() + "merge-ways",
            &[],
            "result<merge-ways, outcome>",
        ),
    ] {
        assert!(held.contains(&want), "{want:?} is not in {held:#?}");
    }
    let site = site(&resolve);
    for sink in ["download", "archive", "diff"] {
        let f = &site.functions[&format!("{r}{sink}")];
        let Some(Type::Id(answer)) = f.result else {
            panic!("{sink} answers a result")
        };
        let TypeDefKind::Result(res) = &resolve.types[answer].kind else {
            panic!("{sink} answers a result")
        };
        assert_eq!(
            owner_of(&resolve, res.ok.expect("a request")),
            (Some("http".into()), Some("outbound".into())),
            "{sink}"
        );
    }
    assert!(matches!(
        owner_type(&resolve, "git-remote"),
        TypeDefKind::Type(Type::String)
    ));
    let TypeDefKind::Enum(access) = owner_type(&resolve, "access") else {
        panic!("access is not an enum")
    };
    let cases: Vec<&str> = access.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(cases, ["fetch", "push"]);
}

/// The code host's write resource holds its own trait's methods alone:
/// the nine of design 2.2, in its order, names, argument order and
/// answers, then the two 3.1.0 added, and none of the reads (Q-12). `propose` keeps the ports' answer of how far
/// it got and takes no files: those are read through `blobs`.
#[test]
fn the_code_host_writes_resource_holds_its_own_methods_in_the_designs_order() {
    let (resolve, _, _) = world();
    let w = "[method]code-host-writes.";
    let no = ("no", "change-no");
    let o = "result<_, outcome>";
    assert_eq!(
        held(&resolve, "code-host-writes"),
        [
            m(
                "[static]code-host-writes.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<code-host-writes, outcome>"
            ),
            m(w.to_string() + "take-reports", &[], "list<report>"),
            m(
                w.to_string() + "open-change",
                &[("new", "new-change")],
                "result<posted-change-no, outcome>"
            ),
            m(
                w.to_string() + "edit-change",
                &[
                    no,
                    ("title", "option<string>"),
                    ("body", "option<string>"),
                    ("markers", "marker-edit"),
                ],
                "result<web-link, outcome>"
            ),
            m(w.to_string() + "mark-change", &[no, ("mark", "mark")], o),
            m(w.to_string() + "unmark-change", &[no, ("mark", "mark")], o),
            m(
                w.to_string() + "comment-change",
                &[no, ("body", "string"), ("markers", "list<marker>")],
                "result<posted-comment-id, outcome>"
            ),
            m(w.to_string() + "close-change", &[no], o),
            m(
                w.to_string() + "merge",
                &[no, ("head", "commit-id"), ("how", "merge-how")],
                o
            ),
            m(
                w.to_string() + "propose",
                &[("p", "proposal")],
                "result<proposed, applied-proposal-part>"
            ),
            m(
                w.to_string() + "tag",
                &[("name", "tag-name"), ("at", "commit-id")],
                o
            ),
            m(w.to_string() + "set-draft", &[no, ("draft", "bool")], o),
            m(
                w.to_string() + "merge-as",
                &[
                    no,
                    ("head", "commit-id"),
                    ("base", "branch"),
                    ("how", "merge-how"),
                    ("subject", "option<string>"),
                    ("drop-head", "bool")
                ],
                "result<option<branch>, outcome>"
            ),
        ]
    );
}

/// The runs resource holds the read-only runs handle: a first-n page of
/// the newest runs and one run, nothing that starts, cancels or reruns a
/// run. The port's own name waits for the next major: the host reads a
/// component's reports with `port-name`'s cases exact, so a case added in
/// a minor would stop a component of 3.0.0 from loading.
#[test]
fn the_runs_resource_holds_a_page_of_runs_and_one_run() {
    let (resolve, _, _) = world();
    let r = "[method]runs.";
    assert_eq!(
        held(&resolve, "runs"),
        [
            m(
                "[static]runs.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<runs, outcome>"
            ),
            m(r.to_string() + "take-reports", &[], "list<report>"),
            m(
                r.to_string() + "recent",
                &[("filter", "run-filter"), ("first", "u32")],
                "result<took-run, outcome>"
            ),
            m(
                r.to_string() + "run",
                &[("id", "run-id")],
                "result<run, outcome>"
            ),
        ]
    );
    let TypeDefKind::Enum(port) = owner_type(&resolve, "port-name") else {
        panic!("port-name is not an enum")
    };
    let cases: Vec<&str> = port.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        cases,
        [
            "tickets",
            "blueprints",
            "code-host",
            "identity",
            "board",
            "unknown"
        ]
    );
}

/// The board holds the joined reads of `Board`, in the design's order,
/// names and argument order (design 2.2): `as-blockers`, provided in the
/// ports, crosses too, and answers each number alone. The reads only: the
/// host answers a board the adapter leaves out with the ports' `Join`.
#[test]
fn the_board_resource_holds_the_joined_reads_in_the_designs_order() {
    let (resolve, _, _) = world();
    let b = "[method]board.";
    let per_item = "result<whole-tuple-ticket-key-result-work-item-outcome, outcome>";
    assert_eq!(
        held(&resolve, "board"),
        [
            m(
                "[static]board.open",
                &[("by", "actor"), ("caller", "caller")],
                "result<board, outcome>"
            ),
            m(b.to_string() + "take-reports", &[], "list<report>"),
            m(
                b.to_string() + "open-work",
                &[("ask", "board-ask"), ("bound", "bound")],
                "result<open-work, outcome>"
            ),
            m(
                b.to_string() + "work-item",
                &[("key", "ticket-key"), ("ask", "board-ask")],
                "result<work-item, outcome>"
            ),
            m(
                b.to_string() + "work-items",
                &[("keys", "list<ticket-key>"), ("ask", "board-ask")],
                "list<tuple<ticket-key, result<work-item, outcome>>>"
            ),
            m(
                b.to_string() + "closed-work",
                &[("ask", "board-ask"), ("since", "at"), ("bound", "bound")],
                per_item
            ),
            m(
                b.to_string() + "target-work",
                &[
                    ("ask", "board-ask"),
                    ("target", "target-id"),
                    ("bound", "bound")
                ],
                per_item
            ),
            m(
                b.to_string() + "open-changes",
                &[("ask", "change-ask"), ("bound", "bound")],
                "result<whole-change-item, outcome>"
            ),
            m(
                b.to_string() + "as-blockers",
                &[("numbers", "list<string>")],
                "list<tuple<string, result<blocker, outcome>>>"
            ),
        ]
    );
    // The per item lists hold each item's own answer, and the open work its
    // control ticket's.
    let alias = |name: &str| match owner_type(&resolve, name) {
        TypeDefKind::List(t) => format!("list<{}>", shape(&resolve, t)),
        other => panic!("{name} is {other:?}"),
    };
    assert_eq!(
        alias("whole-tuple-ticket-key-result-work-item-outcome"),
        "list<tuple<ticket-key, result<work-item, outcome>>>"
    );
    assert_eq!(alias("whole-change-item"), "list<change-item>");
    let TypeDefKind::Record(open) = owner_type(&resolve, "open-work") else {
        panic!("open-work is no record");
    };
    let fields: Vec<(String, String)> = open
        .fields
        .iter()
        .map(|f| (f.name.clone(), shape(&resolve, &f.ty)))
        .collect();
    assert_eq!(
        fields,
        [
            (
                "items".to_string(),
                "list<tuple<ticket-key, result<work-item, outcome>>>".to_string()
            ),
            (
                "control".to_string(),
                "option<result<ticket, outcome>>".to_string()
            ),
        ]
    );
}

/// The types a type holds, one level down.
fn holds(kind: &TypeDefKind) -> Vec<wit_parser::TypeId> {
    let mut out = Vec::new();
    let mut ty = |t: &Type| {
        if let Type::Id(id) = t {
            out.push(*id);
        }
    };
    match kind {
        TypeDefKind::Record(r) => r.fields.iter().for_each(|f| ty(&f.ty)),
        TypeDefKind::Variant(v) => v
            .cases
            .iter()
            .filter_map(|c| c.ty.as_ref())
            .for_each(&mut ty),
        TypeDefKind::Tuple(t) => t.types.iter().for_each(&mut ty),
        TypeDefKind::Option(t) | TypeDefKind::List(t) | TypeDefKind::Type(t) => ty(t),
        TypeDefKind::Result(r) => {
            r.ok.iter().for_each(&mut ty);
            r.err.iter().for_each(&mut ty);
        }
        _ => {}
    }
    out
}

#[test]
fn no_type_holds_itself_and_a_marker_read_again_is_never_bare() {
    let (resolve, _, _) = world();
    for (start, _) in resolve.types.iter() {
        let mut seen = vec![start];
        let mut next = holds(&resolve.types[start].kind);
        while let Some(id) = next.pop() {
            assert_ne!(id, start, "{:?} holds itself", resolve.types[start].name);
            if !seen.contains(&id) {
                seen.push(id);
                next.extend(holds(&resolve.types[id].kind));
            }
        }
    }
    let TypeDefKind::Variant(inner) = owner_type(&resolve, "marker-inner") else {
        panic!("marker-inner is not a variant");
    };
    let TypeDefKind::Variant(marker) = owner_type(&resolve, "marker") else {
        panic!("marker is not a variant");
    };
    let names = |v: &wit_parser::Variant| -> Vec<String> {
        v.cases.iter().map(|c| c.name.clone()).collect()
    };
    let mut want = names(marker);
    want.retain(|c| c != "bare");
    assert_eq!(names(inner), want);
}

/// The credential interface of `api/adapter/credential.wit`.
fn credential(resolve: &Resolve) -> &wit_parser::Interface {
    resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("credential"))
        .map(|(_, i)| i)
        .expect("the credential interface")
}

/// The credential interface holds the ports' `Credentials`, one function
/// per method, in the port's order, each taking nothing: the host fills
/// every row. Only `app` answers a payload, the App's facts, and
/// `is-group` a bool; the rest answer the outcome alone, since the host
/// takes the token, the code answer and the made App out of the rows.
#[test]
fn the_credential_interface_holds_the_ports_calls_taking_nothing() {
    let (resolve, _, _) = world();
    let c = credential(&resolve);
    let functions: Vec<Method> = c
        .functions
        .values()
        .map(|f| {
            (
                f.name.clone(),
                f.params
                    .iter()
                    .map(|p| (p.name.clone(), shape(&resolve, &p.ty)))
                    .collect(),
                f.result
                    .as_ref()
                    .map(|t| shape(&resolve, t))
                    .unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        functions,
        [
            m("app", &[], "result<app-facts, outcome>"),
            m("is-group", &[], "result<bool, outcome>"),
            m("mint", &[], "result<_, outcome>"),
            m("signed-in", &[], "result<_, outcome>"),
            m("app-made", &[], "result<_, outcome>"),
        ]
    );
}

/// The credential interface holds one record of its own, the App's
/// facts, and takes its login and outcome from the type owner. The
/// facts hold no account: the host reads that itself.
#[test]
fn the_credential_interface_adds_one_record_and_uses_the_type_owner() {
    let (resolve, _, _) = world();
    let c = credential(&resolve);
    let mut types: Vec<(Option<String>, Option<String>)> = c
        .types
        .values()
        .map(|id| owner_of(&resolve, Type::Id(*id)))
        .collect();
    types.sort();
    assert_eq!(
        types,
        [
            (Some("credential".into()), Some("app-facts".into())),
            (Some("outcome".into()), Some("login".into())),
            (Some("outcome".into()), Some("outcome".into())),
        ]
    );
    let id = c.types.get("app-facts").expect("the app-facts record");
    let TypeDefKind::Record(facts) = &resolve.types[*id].kind else {
        panic!("app-facts is no record");
    };
    let fields: Vec<(String, String)> = facts
        .fields
        .iter()
        .map(|f| (f.name.clone(), shape(&resolve, &f.ty)))
        .collect();
    assert_eq!(
        fields,
        [
            (
                "grants".to_string(),
                "list<tuple<string, string>>".to_string()
            ),
            ("on".to_string(), "list<login>".to_string()),
            ("here".to_string(), "bool".to_string()),
        ]
    );
}

/// The credential interface is the package's own, and the world exports
/// it beside the site: every adapter carries its five functions, whether
/// it answers them yet or refuses each.
#[test]
fn the_credential_interface_is_the_packages_own_and_the_world_exports_it() {
    let (resolve, package, world) = world();
    let exports = names(
        &resolve,
        package,
        resolve.worlds[world].exports.keys().cloned(),
    );
    assert_eq!(exports, ["credential", "site"]);
    assert_eq!(
        credential(&resolve).package,
        Some(package),
        "the credential interface is the package's own"
    );
}

// The port's laws, run over the ports' own fake.

/// A mint answers a fresh token of the fixed shape, good for an hour of
/// the world's clock, under the asked scope and this project alone, with
/// the id the installation recorded. Each mint is a fresh row of the
/// world and a request.
#[test]
fn a_mint_answers_a_fresh_token_narrowed_to_one_scope_and_project() {
    let world = World::new()
        .install("fake/project", "proj-1")
        .with_app("factory-app", &[("repo", "write")]);
    let project = world.project();
    let mut site = FakeSite::new(&world);
    let sent = world.sent();
    let minted = site.mint(Scope::Read).expect("a token");
    assert_eq!(
        minted.token.secret.expose(),
        format!("fake-read-{}-1", project.as_str())
    );
    assert_eq!(minted.token.until.secs(), world.now().secs() + TOKEN_LIFE);
    assert_eq!(minted.scope, Scope::Read);
    assert_eq!(minted.project, project);
    assert_eq!(minted.id, ProjectId::new("proj-1"));
    assert_eq!(world.minted(), [(Scope::Read, project.clone())]);
    assert_eq!(world.sent(), sent + 1, "a mint is a request");
    let again = site.mint(Scope::Read).expect("a second token");
    assert_eq!(
        again.token.secret.expose(),
        format!("fake-read-{}-2", project.as_str())
    );
    assert_eq!(
        world.minted(),
        [(Scope::Read, project.clone()), (Scope::Read, project)]
    );
}

/// A project the App is not installed on is `not-found` and a scope
/// whose grant is lost is `forbidden`, each before any request: the
/// site never sees a call it means to refuse.
#[test]
fn an_uninstalled_project_and_a_lost_grant_refuse_before_any_request() {
    let world = World::new().with_app("app", &[]);
    let mut site = FakeSite::new(&world);
    assert!(matches!(site.mint(Scope::Read), Err(Outcome::NotFound)));
    assert_eq!(world.sent(), 0, "a refusal sends nothing");
    let world = world.install("fake/project", "1");
    world.lose_grant(Scope::Cycle);
    let mut site = FakeSite::new(&world);
    assert!(matches!(site.mint(Scope::Cycle), Err(Outcome::Forbidden)));
    assert_eq!(world.sent(), 0, "a refused grant sends nothing");
    assert!(site.mint(Scope::Read).is_ok(), "every other scope stands");
    assert_eq!(world.sent(), 1);
}

/// The facts name the App's account and kind, its permissions with
/// their levels, the accounts it is installed on, and this project among
/// them. A site that knows no App answers `not-found`.
#[test]
fn the_app_facts_answer_the_installed_app_and_none_for_a_site_that_knows_it() {
    let world = World::new()
        .with_app("my-app", &[("repo", "write"), ("metadata", "read")])
        .install("fake/project", "1")
        .install("other/project", "2");
    let mut site = FakeSite::new(&world);
    let facts = site.app().expect("the facts");
    assert_eq!(facts.account.login, Login::new("my-app"));
    assert_eq!(facts.account.kind, AccountKind::Bot);
    assert_eq!(
        facts.grants,
        [
            ("repo".to_string(), "write".to_string()),
            ("metadata".to_string(), "read".to_string()),
        ]
    );
    assert_eq!(
        facts.on,
        [Login::new("fake/project"), Login::new("other/project")]
    );
    assert!(facts.here, "this instance's project is installed");
    let plain = World::new();
    let mut plain = FakeSite::new(&plain);
    assert!(matches!(plain.app(), Err(Outcome::NotFound)));
}

/// A permission taken away is gone from the facts, and a `full` mint
/// still stands: a full token may lack what the caller's need does not
/// name.
#[test]
fn a_lost_permission_leaves_the_facts_and_a_full_mint_still_stands() {
    let world = World::new()
        .install("fake/project", "1")
        .with_app("app", &[("repo", "write")]);
    world.lose_permission("repo");
    let mut site = FakeSite::new(&world);
    assert!(site.app().expect("the facts").grants.is_empty());
    assert!(
        site.mint(Scope::Full).is_ok(),
        "full is fitted to what the App holds"
    );
}

/// A code works once: the exchange hands back the person and a token of
/// its shape, good for an hour; the same code may then have been spent,
/// and a code never handed out is `forbidden`.
#[test]
fn an_exchange_code_works_once_and_a_spent_answer_may_have_been_sent() {
    let back = WebLink::new("https://fake.test/back").expect("a link");
    let world = World::new().with_code("code-1", "alice");
    let mut site = FakeSite::new(&world);
    let signed = site
        .signed_in(&SignInCode::new("code-1"), &back)
        .expect("a person");
    assert_eq!(signed.account.login, Login::new("alice"));
    assert_eq!(signed.token.secret.expose(), "fake-person-alice-1");
    assert_eq!(signed.token.until.secs(), world.now().secs() + TOKEN_LIFE);
    assert!(matches!(
        site.signed_in(&SignInCode::new("code-1"), &back),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe
        })
    ));
    assert!(matches!(
        site.signed_in(&SignInCode::new("never"), &back),
        Err(Outcome::Forbidden)
    ));
    let spent = World::new().with_code("code-2", "bo");
    spent.spend_code("code-2");
    let mut spent = FakeSite::new(&spent);
    assert!(matches!(
        spent.signed_in(&SignInCode::new("code-2"), &back),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe
        })
    ));
}

/// A setup code makes the App once, with the fixed key that begins as a
/// key begins and is none, and a client beside it; asked again, or for
/// a code never handed out, the exchange is `forbidden`.
#[test]
fn a_setup_code_makes_the_app_once_with_a_key_that_is_none() {
    let world = World::new().with_setup_code("setup-1");
    let mut site = FakeSite::new(&world);
    let made = site.app_made(&SetupCode::new("setup-1")).expect("an App");
    assert_eq!(made.app, FAKE_APP);
    assert_eq!(made.login, Login::new(FAKE_APP));
    assert_eq!(made.key.expose(), FAKE_KEY);
    assert!(made.key.expose().starts_with("-----BEGIN"));
    let client = made.client.expect("a client");
    assert_eq!(client.id, FAKE_CLIENT);
    assert!(matches!(
        site.app_made(&SetupCode::new("setup-1")),
        Err(Outcome::Forbidden)
    ));
    assert!(matches!(
        site.app_made(&SetupCode::new("never")),
        Err(Outcome::Forbidden)
    ));
}

/// A name the world holds as an organisation is a group, a person is
/// not, and a name nobody holds is `not-found`.
#[test]
fn a_group_is_a_group_a_person_is_not_and_a_name_nobody_is_not_found() {
    let world = World::new().organisation("tehas-org").with_account(
        "alice",
        AccountKind::Person,
        Standing::Read,
    );
    let mut site = FakeSite::new(&world);
    assert_eq!(site.is_group(&Login::new("tehas-org")), Ok(true));
    assert_eq!(site.is_group(&Login::new("alice")), Ok(false));
    assert!(matches!(
        site.is_group(&Login::new("nobody")),
        Err(Outcome::NotFound)
    ));
}

/// Every world carries its own credential rows: a fresh world knows no
/// App, no installation and no minted token, whatever its neighbour
/// holds.
#[test]
fn the_credential_rows_are_fresh_with_each_world() {
    let seeded = World::new()
        .install("fake/project", "1")
        .with_app("app", &[("repo", "write")])
        .with_setup_code("setup-1");
    let mut seeded = FakeSite::new(&seeded);
    assert!(seeded.mint(Scope::Read).is_ok());
    let fresh = World::new();
    let mut fresh_site = FakeSite::new(&fresh);
    assert!(matches!(
        fresh_site.mint(Scope::Read),
        Err(Outcome::NotFound)
    ));
    assert!(matches!(fresh_site.app(), Err(Outcome::NotFound)));
    assert!(fresh.minted().is_empty(), "a fresh world minted nothing");
    assert!(matches!(
        fresh_site.app_made(&SetupCode::new("setup-1")),
        Err(Outcome::Forbidden)
    ));
}

/// The keyring lends a person their credential as a token, with its end
/// an hour ahead of the asking.
#[test]
fn the_keyring_lends_a_person_credential_that_ends() {
    let world = World::new().person("k", "alice");
    let lent = Keyring::secret(&world, &PersonKey::new("k")).expect("a token");
    assert_eq!(lent.secret.expose(), "secret-alice");
    assert_eq!(lent.until.secs(), world.now().secs() + TOKEN_LIFE);
    assert!(Keyring::secret(&world, &PersonKey::new("none")).is_none());
}

/// The site folds what the credential port answered into its reports:
/// each outcome once with its count, and nothing after a take.
#[test]
fn the_site_folds_its_credential_reports() {
    let world = World::new();
    let mut site = FakeSite::new(&world);
    assert!(matches!(site.mint(Scope::Read), Err(Outcome::NotFound)));
    assert!(matches!(site.mint(Scope::Read), Err(Outcome::NotFound)));
    let reports = site.take_reports().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].port, PortName::Identity);
    assert_eq!(reports[0].outcome, Outcome::NotFound);
    assert_eq!(reports[0].calls, 2);
    assert!(site.take_reports().unwrap().is_empty(), "taken once");
}
