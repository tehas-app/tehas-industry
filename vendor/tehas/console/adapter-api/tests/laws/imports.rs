//! The check the host's loader is to run on a component's imports before
//! it instantiates it (docs/specs/2026-11-25-plugins-2.0.0-operator.md,
//! 10.2: "Imports, what the host provides, and nothing else"; 10.1's
//! check of the built component's imports held at the door). The allowed
//! set is the world's own `outcome`, `http`, `log` and `blobs` at its
//! version, and `http` must be among them. No WASI crosses, clocks and
//! random included.
//!
//! The components of `tests/imports/*.wat` name their imports by hand. The
//! probe of `Kind::Foreign` is built against one world of
//! `tests/imports/wit` each, and every such world imports one interface
//! beyond the site; the check must refuse each, by name, as it refuses the
//! forwarding probe's own import of the site.

use crate::probe::{self, Kind};
use tehas_adapter_api::imports;
use wasmtime::component::Component;

/// The component of `kind` and the engine that built it.
fn built(kind: Kind) -> (&'static wasmtime::Engine, &'static Component) {
    let (engine, component, _) = probe::probe(kind);
    (engine, component)
}

/// The component of the WAT `text`, on the probe's engine.
fn of(text: &str) -> (&'static wasmtime::Engine, Component) {
    let (engine, _) = built(Kind::Forward);
    let bytes = wat::parse_str(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let component = Component::from_binary(engine, &bytes).expect("the fixture is a component");
    (engine, component)
}

/// What the check says of the WAT `text`.
fn checked(text: &str) -> wasmtime::Result<()> {
    let (engine, component) = of(text);
    imports::check(&component, engine)
}

/// The check refuses `text` and names each of `named`.
fn refused_naming(text: &str, named: &[&str]) {
    let e = checked(text).expect_err("the check refuses it");
    let said = e.to_string();
    for name in named {
        assert!(said.contains(name), "{said} does not name {name}");
    }
    assert!(said.contains("(10.2)"), "{said}");
}

#[test]
fn the_world_is_outcome_http_log_and_blobs_and_http_is_needed() {
    assert_eq!(imports::WORLD, ["outcome", "http", "log", "blobs"]);
    assert_eq!(imports::NEEDED, "http");
}

#[test]
fn a_component_of_the_worlds_imports_passes() {
    checked(include_str!("../imports/of-the-world.wat")).expect("the world's imports pass");
    assert!(
        include_str!("../imports/of-the-world.wat").contains(&imports::import_of("blobs")),
        "the fixture imports blobs"
    );
}

#[test]
fn a_component_of_the_older_minor_passes() {
    let world = include_str!("../imports/of-the-world.wat");
    let old = world.replace(
        &format!("@{}\"", imports::VERSION),
        &format!("@{}\"", tehas_adapter_api::minor::BASE),
    );
    assert!(old.contains(&imports::import_at("blobs", "3.0.0")), "{old}");
    checked(&old).expect("the world of 3.0.0 passes");
    let (engine, component) = of(&old);
    assert_eq!(imports::version_of(&component, engine), Some("3.0.0"));
    let (engine, component) = of(world);
    assert_eq!(imports::version_of(&component, engine), Some("3.1.0"));
}

#[test]
fn a_component_of_two_versions_of_the_world_is_refused() {
    let world = include_str!("../imports/of-the-world.wat");
    let log = imports::import_of("log");
    let mixed = world.replace(&log, &imports::import_at("log", "3.0.0"));
    assert_ne!(mixed, world);
    refused_naming(&mixed, &["imports the world at 3.0.0 and 3.1.0"]);
}

#[test]
fn http_alone_passes() {
    checked(include_str!("../imports/http-alone.wat"))
        .expect("the type owner and the log are never owed");
}

#[test]
fn a_component_with_no_http_is_refused() {
    refused_naming(
        include_str!("../imports/missing-http.wat"),
        &["imports no", &imports::import_of("http")],
    );
}

#[test]
fn an_extra_import_of_the_worlds_package_is_refused() {
    refused_naming(
        include_str!("../imports/extra-import.wat"),
        &[&imports::import_of("ledger")],
    );
}

#[test]
fn http_of_another_version_is_refused_and_counts_as_none() {
    refused_naming(
        include_str!("../imports/other-version.wat"),
        &["http@2.1.0", "imports no", &imports::import_of("http")],
    );
}

#[test]
fn the_forwarding_probe_which_imports_the_site_is_refused() {
    let (engine, component) = built(Kind::Forward);
    let e = imports::check(component, engine).expect_err("the site is the world's export");
    let said = e.to_string();
    assert!(said.contains(&imports::import_of("site")), "{said}");
}

/// The probe of `world` asks `outside`: the check refuses it and names it.
fn refused(world: &'static str, outside: &str) {
    let (engine, component) = built(Kind::Foreign(world));
    let e = imports::check(component, engine)
        .expect_err(&format!("{world} asks {outside}, which the check refuses"));
    let text = e.to_string();
    assert!(text.contains(outside), "{text} does not name {outside}");
}

#[test]
fn randomness_the_clocks_and_poll_are_refused() {
    refused("with-wasi", "wasi:random/random");
    refused("with-wasi", "wasi:clocks/wall-clock");
    refused("with-wasi", "wasi:io/poll");
}

#[test]
fn files_sockets_a_terminal_and_byte_streams_are_refused() {
    refused("with-filesystem", "wasi:filesystem/types");
    refused("with-sockets", "wasi:sockets/udp");
    refused("with-cli", "wasi:cli/stdout");
    refused("with-io-streams", "wasi:io/streams");
}

#[test]
fn another_package_under_the_worlds_namespace_is_refused_too() {
    refused("with-snoop", "snoop/peek");
}
