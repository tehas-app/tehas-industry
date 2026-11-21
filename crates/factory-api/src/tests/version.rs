//! factory-api takes industry's version (the v1.0.0 plan, Decisions), so a
//! release tag names both. The bump pull request changes the two together.

/// The version line the release workflow reads, the first of the file.
fn version(manifest: &str) -> Option<&str> {
    manifest
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
}

#[test]
fn factory_api_has_industry_s_version() {
    let industry = include_str!("../../../industry/Cargo.toml");
    assert_eq!(
        version(industry),
        Some(env!("CARGO_PKG_VERSION")),
        "a version bump changes crates/industry/Cargo.toml, crates/factory-api/Cargo.toml and Cargo.lock together"
    );
}
