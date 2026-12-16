//! The laws of the adapter's world, `api/adapter/adapter.wit`
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.2): its name and
//! version, what it imports and exports, its handles, no 64-bit unsigned
//! integer, no recursive type, the realms of revision 12, `unknown` last
//! where an enum may grow, and no function that hands a secret across.

use std::path::PathBuf;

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
fn the_world_is_tehas_adapter_2_0_0() {
    let (resolve, package, _) = world();
    let name = &resolve.packages[package].name;
    assert_eq!(
        (
            name.namespace.as_str(),
            name.name.as_str(),
            name.version.as_ref().map(|v| v.to_string())
        ),
        ("tehas", "adapter", Some("2.0.0".to_string()))
    );
}

#[test]
fn the_world_imports_its_type_owner_the_network_the_log_and_the_files_and_exports_the_site() {
    let (resolve, package, world) = world();
    let w = &resolve.worlds[world];
    assert_eq!(
        names(&resolve, package, w.imports.keys().cloned()),
        ["blobs", "http", "log", "outcome"]
    );
    assert_eq!(
        names(&resolve, package, w.exports.keys().cloned()),
        ["site"]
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

#[test]
fn no_function_hands_a_secret_across() {
    let (resolve, _, _) = world();
    for (_, i) in resolve.interfaces.iter() {
        for (name, _) in i.functions.iter() {
            for secret in ["token", "token-over", "signed-in", "secret"] {
                assert!(
                    !name.ends_with(&format!(".{secret}")) && name != secret,
                    "{name} crosses"
                );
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
            m(did.to_string() + "reopen", &[key], o),
            m(
                did.to_string() + "set-kind",
                &[key, ("kind", "option<kind>")],
                o
            ),
            m(
                did.to_string() + "set-priority",
                &[key, ("p", "priority")],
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
                did.to_string() + "remove-part",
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
/// a mark's name, a marker's text, and the naming of the instance, which
/// the host speaks once before the first handle opens. `Site::until` is
/// not one of them: the host answers it (10.2).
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
            "configure-instance",
            "mark-name",
            "marker-text",
            "meter",
            "realms"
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

/// The blueprints' read resource holds the fifteen methods of its trait,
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
            m(
                r.to_string() + "comment-edits",
                &[("id", "comment-id"), bound],
                "result<whole-edit, outcome>"
            ),
            m(r.to_string() + "body-edits-of", &[nos, bound], edits_each),
            m(
                r.to_string() + "body-edits-together",
                &[nos, bound],
                &format!("result<{edits_each}, outcome>")
            ),
            m(
                r.to_string() + "comment-edits-of",
                &[("ids", "list<comment-id>"), bound],
                "list<tuple<comment-id, result<whole-edit, outcome>>>"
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
                r.to_string() + "changed",
                &[("since", "option<change-token>")],
                "result<tuple<bool, change-token>, outcome>"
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

/// The blueprints' write resource holds its own trait's five methods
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
            m(
                w.to_string() + "close",
                &[no, ("done", "bool")],
                "result<_, outcome>"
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
    ] {
        assert!(held.contains(&want), "{want:?} is not in {held:#?}");
    }
    let site = site(&resolve);
    for sink in ["download", "archive"] {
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

/// The code host's write resource holds its own trait's thirteen methods
/// alone, in design 2.2's order, names, argument order and answers, and
/// none of the reads (Q-12). `propose` keeps the ports' answer of how far
/// it got; `propose` and `upload` take no files: those are read through
/// `blobs`.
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
            m(
                w.to_string() + "set-status",
                &[("at", "commit-id"), ("status", "status")],
                o
            ),
            m(
                w.to_string() + "new-release",
                &[("new", "new-release")],
                "result<posted-release-id, outcome>"
            ),
            m(
                w.to_string() + "upload",
                &[
                    ("release", "release-id"),
                    ("name", "file-name"),
                    ("file", "sum"),
                ],
                o
            ),
            m(
                w.to_string() + "publish-release",
                &[("release", "release-id")],
                o
            ),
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
