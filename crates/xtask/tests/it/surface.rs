//! The API stability test: `api/surface-2.0.txt` lists every public name of
//! industry 2.x, and this fails when one of them is gone from the code. It
//! also fails when the file is not what `cargo xtask surface` writes, when
//! a name on it is also in `retired.names`, and when an entry of the
//! generator's `NOT_PUBLIC` matches nothing.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use xtask::root;
use xtask::surface::{FILE, NOT_PUBLIC, Surface, Why, generate, glob, names, text, usage};

use super::retired;

/// The surface the code has, read once for every test here.
fn found() -> &'static Surface {
    static FOUND: OnceLock<Surface> = OnceLock::new();
    FOUND.get_or_init(|| generate(&root()).unwrap_or_else(|e| panic!("cargo xtask surface: {e}")))
}

fn listed() -> String {
    std::fs::read_to_string(root().join(FILE)).unwrap_or_else(|e| panic!("{FILE}: {e}"))
}

#[test]
fn no_public_name_is_gone() {
    let gone: Vec<String> = names(&listed())
        .difference(&found().names)
        .cloned()
        .collect();
    assert!(
        gone.is_empty(),
        "public names gone from the code, a breaking change in 2.x:\n{}\n\
         A listed name is removed only before v2.0.0-rc.1, as docs/contract.md \
         says, or in the next major release: then run cargo xtask surface and \
         add it to retired.names",
        gone.join("\n")
    );
}

#[test]
fn the_list_is_what_the_generator_writes() {
    assert!(
        listed() == text(&found().names),
        "{FILE} is stale: run cargo xtask surface"
    );
}

#[test]
fn each_name_left_out_is_one_the_code_has() {
    assert!(
        found().unused.is_empty(),
        "NOT_PUBLIC entries that match no name; take them out: {:?}",
        found().unused
    );
}

#[test]
fn no_name_is_both_public_and_retired() {
    let list =
        retired::parse(&std::fs::read_to_string(root().join("retired.names")).unwrap()).unwrap();
    let both: Vec<String> = found()
        .names
        .iter()
        .flat_map(|n| {
            list.iter()
                .filter(|r| r.pattern.matches(n))
                .map(move |r| format!("{n} (retired by {}: {})", r.by, r.pattern.text()))
        })
        .collect();
    assert!(
        both.is_empty(),
        "names on the surface and in retired.names:\n{}",
        both.join("\n")
    );
}

#[test]
fn the_list_holds_every_kind() {
    let kinds: BTreeSet<&str> = found()
        .names
        .iter()
        .filter_map(|n| n.split(' ').next())
        .collect();
    for k in [
        "bridge-menu-item",
        "command",
        "concierge-route",
        "exit",
        "factory-api",
        "feature-word",
        "field",
        "file",
        "flag",
        "gateway-header",
        "gateway-route",
        "gateway-status",
        "header",
        "label",
        "marker",
        "marker-action",
        "milestone-adjective",
        "milestone-animal",
        "milestone-title",
        "release-tracker",
        "route",
        "secret",
        "section",
        "sends",
        "setting",
        "value",
    ] {
        assert!(kinds.contains(k), "no {k} on the surface");
    }
}

#[test]
fn a_usage_text_names_its_commands_and_flags() {
    let text = "usage: tool loop --repo DIR [--once]
       tool factory drain|stop <project> --repo DIR [--reason TEXT]
       tool pool set <name> --repo DIR
                [--tokens-per-day N | --no-budget]
       tool init [--preseed FILE] | --dump
       tool fleet unlock [--force] INDUSTRY | status INDUSTRY

  loop     the description, with --not-a-flag
";
    let found = usage::commands("tool", text);
    let flags = |c: &str| -> Vec<&str> { found[c].iter().map(String::as_str).collect() };
    assert_eq!(
        found.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "tool factory",
            "tool factory drain",
            "tool factory stop",
            "tool fleet",
            "tool fleet status",
            "tool fleet unlock",
            "tool init",
            "tool loop",
            "tool pool",
            "tool pool set",
        ]
    );
    assert_eq!(flags("tool loop"), ["--once", "--repo"]);
    assert_eq!(flags("tool factory stop"), ["--reason", "--repo"]);
    assert_eq!(
        flags("tool pool set"),
        ["--no-budget", "--repo", "--tokens-per-day"]
    );
    assert_eq!(flags("tool init"), ["--dump", "--preseed"]);
    assert_eq!(flags("tool fleet unlock"), ["--force"]);
    assert!(flags("tool fleet status").is_empty());
    assert!(flags("tool factory").is_empty());
}

#[test]
fn a_star_matches_any_text() {
    assert!(glob(
        "*[foreman*",
        "section industry.toml [foreman.senders.<name>]"
    ));
    assert!(glob(
        "setting industry.toml [disk] pause_*",
        "setting industry.toml [disk] pause_undo"
    ));
    assert!(!glob(
        "setting industry.toml [disk] pause_*",
        "setting industry.toml [disk] hold_undo"
    ));
    assert!(glob("secret A", "secret A"));
    assert!(!glob("secret A", "secret AB"));
    assert!(glob("a*b*c", "a-b-c"));
    assert!(!glob("a*b*c", "a-c-b"));
    assert!(!glob("ab*ba", "aba"));
}

#[test]
fn a_template_is_filled_from_consts_and_names() {
    use xtask::surface::code::fill;
    let consts = [("MARK".to_owned(), "<!-- x".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        fill(
            "{MARK} by={by} on={} -->",
            &consts,
            &[("by", "<login>"), ("", "<n>")]
        )
        .unwrap(),
        "<!-- x by=<login> on=<n> -->"
    );
    assert_eq!(fill("{{}} {}", &consts, &[("", "v")]).unwrap(), "{} v");
    assert!(fill("{nobody}", &consts, &[]).is_err());
}

#[test]
fn routes_are_read_from_each_shape_a_handler_writes() {
    let dir = testing::TestDir::new("xtask-surface");
    std::fs::write(
        dir.join("web.rs"),
        r#"
fn serve(method: &Method, path: &str, parts: &[&str], get: bool) {
    if method == Method::POST && path == "/x/take" {}
    match (method, path) {
        (&Method::GET, "/x/who") => {}
        (&Method::POST, "/x/a" | "/x/b") => {}
        _ => {}
    }
    match (method, parts) {
        (&Method::GET, ["ticket", n, "entry", id]) => {}
        (_, ["api", f, rest]) => {}
        _ => {}
    }
    match parts {
        ["f", project] if get => {}
        _ => {}
    }
    let cluster = path == "cluster";
}
"#,
    )
    .unwrap();
    let code = xtask::surface::code::Code::load(&dir, &["web.rs"]).unwrap();
    let found = xtask::surface::routes::routes(&code, "web.rs", "serve", "/p/").unwrap();
    assert_eq!(
        found.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "ANY /p/api/<factory>/<rest>",
            "ANY /p/cluster",
            "GET /p/f/<project>",
            "GET /p/ticket/<n>/entry/<id>",
            "GET /x/who",
            "POST /x/a",
            "POST /x/b",
            "POST /x/take",
        ]
    );
}

#[test]
fn a_factory_api_module_it_does_not_read_stops_it() {
    use xtask::surface::factory_api::{MODULES, lines};
    let dir = testing::TestDir::new("xtask-surface-api");
    std::fs::create_dir_all(dir.join("crates/factory-api/src")).unwrap();
    let files: Vec<&str> = MODULES.iter().map(|(f, _)| *f).collect();
    let write = |lib: &str| {
        for f in &files {
            std::fs::write(dir.join(f), "pub const A: u8 = 1;\n").unwrap();
        }
        std::fs::write(dir.join(files[0]), lib).unwrap();
        xtask::surface::code::Code::load(&dir, &files).unwrap()
    };
    let read = "pub mod disk;\npub mod mcp;\npub mod settings_rules;\npub const A: u8 = 1;\n";
    assert!(lines(&write(read)).is_ok());
    for unread in ["pub mod extra;\n", "pub use disk::A as B;\n"] {
        let err = lines(&write(&format!("{read}{unread}"))).unwrap_err();
        assert!(err.contains("not read"), "{unread}: {err}");
    }
}

/// A key 2.0 ignores is a field of settings' type `Gone`, which the
/// generator leaves out as it leaves out a field serde skips: such a key is
/// no setting of 2.x, as 1.0 kept its ignored keys off the surface.
#[test]
fn a_key_2_0_ignores_is_not_on_the_surface() {
    let lib = std::fs::read_to_string(root().join("crates/settings/src/lib.rs")).unwrap();
    for (field, line) in [
        (
            "gone_pause_above: Gone",
            "setting industry.toml [disk] pause_above",
        ),
        (
            "gone_host_label: Gone",
            "setting industry.toml [workshop] host_label",
        ),
        ("gone_mcp: Gone", "section industry.toml [mcp]"),
        ("gone_app: Gone", "setting industry.toml app"),
        (
            "gone_retract_links: Gone",
            "setting factory.toml [workshop] retract_links",
        ),
    ] {
        assert!(lib.contains(field), "{field} is gone from the settings");
        assert!(!found().names.contains(line), "{line} is on the surface");
    }
    assert!(
        found()
            .names
            .contains("setting industry.toml [disk] prune_above")
    );
}

/// The factory-api argument builders, the shell quoter and the three free
/// mcp readers are internal, not public (IND-G9 PR C): only industry's own
/// crates use them, and they ship together. The names stay `pub` in the
/// code, so no retired.names entry; `each_name_left_out_is_one_the_code_has`
/// is what fails when an entry matches no generated name. `refresh_pr_args`
/// stays on the surface: e2e's refresh seam runs its words against a real
/// tehas.
#[test]
fn host_step_builders_are_internal_not_public() {
    for line in [
        "factory-api fn factory::api_args",
        "factory-api fn disk::disk_args",
        "factory-api fn history_after",
        "factory-api fn history_all",
        "factory-api fn start_args",
        "factory-api method OrderSet::args",
        "factory-api fn factory::update_args",
        "factory-api fn factory::state_pack_args",
        "factory-api fn factory::state_unpack_args",
        "factory-api fn disk_cycles_args",
        "factory-api fn settings_rules::rules_args",
        "factory-api fn settings_rules::valid_args",
        "factory-api fn factory::quote",
        "factory-api fn mcp::history_line",
        "factory-api fn mcp::session_ended",
        "factory-api fn mcp::status_of_health",
    ] {
        assert!(!found().names.contains(line), "{line} is on the surface");
    }
    assert!(
        found().names.contains("factory-api fn refresh_pr_args"),
        "refresh_pr_args must stay on the surface",
    );
    let internal: Vec<&(&str, Why)> = NOT_PUBLIC
        .iter()
        .filter(|(_, why)| *why == Why::Internal)
        .collect();
    assert_eq!(internal.len(), 16, "internal NOT_PUBLIC entries");
    for (p, _) in &internal {
        assert!(
            p.starts_with("factory-api "),
            "{p} is not a factory-api entry"
        );
    }
}
