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

use wasmtime::component::Component;
use wasmtime::Engine;

/// The world's package, named in two parts as the manifest reader names
/// it (tehas-core's `plugin::manifest`).
const NAMESPACE: &str = "tehas";
const PACKAGE: &str = "adapter";

/// The world's version, which every import of its package carries.
const VERSION: &str = "2.0.0";

/// The interfaces of the world a component may import.
pub const WORLD: &[&str] = &["outcome", "http", "log", "blobs"];

/// The one import a component cannot do without: an adapter that cannot
/// reach its site answers nothing of its own.
pub const NEEDED: &str = "http";

/// The component import of the world's interface `iface`, as wasmtime
/// names it.
pub fn import_of(iface: &str) -> String {
    format!("{NAMESPACE}:{PACKAGE}/{iface}@{VERSION}")
}

/// The imports of `component`, held to the world. A component that asks
/// beyond it, or does not ask `http`, is refused before it is
/// instantiated, and the error names every ask it refused, sorted, so the
/// vetting says all of what it found.
pub fn check(component: &Component, engine: &Engine) -> wasmtime::Result<()> {
    let allowed: Vec<String> = WORLD.iter().map(|i| import_of(i)).collect();
    let needed = import_of(NEEDED);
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
    if !asked.contains(&needed.as_str()) {
        why.push(format!("imports no {needed}, its one way to its site"));
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(wasmtime::format_err!(
        "the adapter {} (10.2)",
        why.join(", and ")
    ))
}
