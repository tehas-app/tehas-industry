//! Work orders are being built and are switched off
//! (tehas-app/tehas-industry#2398): no member of the workspace links
//! `crates/work-orders`, so no program that ships holds any of it. The
//! change that gives it its first caller deletes that test.
//!
//! The crate itself links no member either, and keeps that when it has a
//! caller: the tests' helpers are for its tests alone, which the architecture
//! test's `work-orders-inward` cannot see, since it reads single lines.

use xtask::root;

const CRATE: &str = "work-orders";

fn table(path: &str) -> toml::Table {
    let text = std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.parse().unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The packages a manifest's programs are built with, for any target: a
/// dependency under another name counts by its `package`.
fn linked(manifest: &toml::Table) -> Vec<String> {
    let targets = manifest.get("target").and_then(toml::Value::as_table);
    let targets = targets.into_iter().flat_map(|t| t.values());
    std::iter::once(manifest)
        .chain(targets.filter_map(toml::Value::as_table))
        .flat_map(|t| [t.get("dependencies"), t.get("build-dependencies")])
        .flatten()
        .filter_map(toml::Value::as_table)
        .flatten()
        .map(|(name, dep)| {
            let package = dep.get("package").and_then(toml::Value::as_str);
            package.unwrap_or(name).to_owned()
        })
        .collect()
}

#[test]
fn no_member_links_the_work_orders() {
    let workspace = table("Cargo.toml");
    let members: Vec<&str> = workspace["workspace"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(members.contains(&"crates/work-orders"), "{members:?}");
    let of = |name: &str| -> Vec<&str> {
        let links = |m: &&str| linked(&table(&format!("{m}/Cargo.toml"))).contains(&name.into());
        members.iter().copied().filter(links).collect()
    };
    // The search finds a crate that is linked.
    assert!(of("settings").contains(&"crates/industry"));
    assert_eq!(of(CRATE), Vec::<&str>::new());
    // A member can take a crate from the workspace's list under a name of
    // its own, so the list does not have it either.
    let shared = workspace["workspace"].as_table().unwrap();
    assert!(!linked(shared).contains(&CRATE.into()));
}

#[test]
fn the_work_orders_link_no_member() {
    let members: Vec<String> = table("Cargo.toml")["workspace"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().replace("crates/", ""))
        .collect();
    let of = |name: &str| -> Vec<String> {
        let links = linked(&table(&format!("crates/{name}/Cargo.toml")));
        links.into_iter().filter(|l| members.contains(l)).collect()
    };
    // The search finds what another crate links.
    assert!(of("industry").contains(&"settings".to_owned()));
    assert_eq!(of(CRATE), Vec::<String>::new());
}
