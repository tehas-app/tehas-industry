//! The imports a component may declare (docs/specs/2026-11-25-plugins-2.0.0-operator.md,
//! 10.2: "Imports, what the host provides, and nothing else"): the world's
//! own, `outcome`, `http`, `log` and `blobs`, each at the world's version, and
//! `http` among them. No WASI crosses, clocks and random included, and no
//! other interface of the world's package: 10.1 lists the imports of the
//! built component with `wasm-tools component wit`, and the host is to hold the
//! same rule at its own door, before any of the component's code runs.
//!
//! This module adds `check`, which the host's loader runs on a component
//! before it makes the pass's instance (`Adapter::new`, whose linker
//! answers the world's imports alone); the loader joins with the adapter
//! host (#3339). More imports join as minors when their host side lands:
//! an older component imports less than the host links.
//!
//! A component of the older minor, 3.0.0, imports the world at its own
//! version, and wasmtime links each of its imports to the host's of the
//! same major: the check allows the world at either version, one version
//! for the whole component.

use wasmtime::component::Component;
use wasmtime::Engine;

/// The world's package, named in two parts as the manifest reader names
/// it (tehas-core's `plugin::manifest`).
const NAMESPACE: &str = "tehas";
const PACKAGE: &str = "adapter";

pub use crate::VERSION;

/// The versions a component may import the world at: this one, and the
/// older minor whose exports the host's typed view leaves out
/// (`crate::minor`).
pub const VERSIONS: [&str; 2] = [crate::minor::BASE, VERSION];

/// The interfaces of the world a component may import.
pub const WORLD: &[&str] = &["outcome", "http", "log", "blobs"];

/// The one import a component cannot do without: an adapter that cannot
/// reach its site answers nothing of its own.
pub const NEEDED: &str = "http";

/// The component import of the world's interface `iface`, as wasmtime
/// names it.
pub fn import_of(iface: &str) -> String {
    import_at(iface, VERSION)
}

/// The component import of the world's interface `iface` at `version`.
pub fn import_at(iface: &str, version: &str) -> String {
    format!("{NAMESPACE}:{PACKAGE}/{iface}@{version}")
}

/// The version of the world `component` imports, by its one way to its
/// site; None where it imports no `http` of an allowed version.
pub fn version_of(component: &Component, engine: &Engine) -> Option<&'static str> {
    let ty = component.component_type();
    let asked: Vec<&str> = ty.imports(engine).map(|(name, _)| name).collect();
    VERSIONS
        .into_iter()
        .find(|v| asked.contains(&import_at(NEEDED, v).as_str()))
}

/// The imports of `component`, held to the world. A component that asks
/// beyond it, or does not ask `http`, is refused before it is
/// instantiated, and the error names every ask it refused, sorted, so the
/// vetting says all of what it found.
pub fn check(component: &Component, engine: &Engine) -> wasmtime::Result<()> {
    let allowed: Vec<String> = VERSIONS
        .iter()
        .flat_map(|v| WORLD.iter().map(move |i| import_at(i, v)))
        .collect();
    let needed: Vec<String> = VERSIONS.iter().map(|v| import_at(NEEDED, v)).collect();
    let ty = component.component_type();
    let asked: Vec<&str> = ty.imports(engine).map(|(name, _)| name).collect();
    let mut out: Vec<&str> = asked
        .iter()
        .copied()
        .filter(|name| !allowed.iter().any(|a| a == name))
        .collect();
    out.sort_unstable();
    out.dedup();
    let mut why = Vec::new();
    if !out.is_empty() {
        why.push(format!(
            "imports {}, which is not the adapter world's {}",
            out.join(", "),
            allowed.join(", ")
        ));
    }
    if !needed.iter().any(|n| asked.contains(&n.as_str())) {
        why.push(format!(
            "imports no {}, its one way to its site",
            import_of(NEEDED)
        ));
    }
    let mut versions: Vec<&str> = VERSIONS
        .into_iter()
        .filter(|v| {
            WORLD
                .iter()
                .any(|i| asked.contains(&import_at(i, v).as_str()))
        })
        .collect();
    versions.dedup();
    if versions.len() > 1 {
        why.push(format!(
            "imports the world at {}, more than one version",
            versions.join(" and ")
        ));
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(wasmtime::format_err!(
        "the adapter {} (10.2)",
        why.join(", and ")
    ))
}
