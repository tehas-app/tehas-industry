//! No program holds the managers' rules yet.

/// The packages of a lock file that depend on `name` themselves.
fn dependents<'a>(lock: &'a str, name: &str) -> Vec<&'a str> {
    let line = format!(" \"{name}\",");
    lock.split("[[package]]")
        .filter(|package| package.lines().any(|l| l == line))
        .filter_map(|package| package.lines().find_map(|l| l.strip_prefix("name = ")))
        .collect()
}

/// Until the feature is there to switch off, nothing may ship these rules or
/// their store. The store is all that depends on the rules and nothing on the
/// store, so no program holds either by way of another crate.
#[test]
fn nothing_depends_on_the_managers_rules() {
    let lock = include_str!("../../../../Cargo.lock");
    assert!(dependents(lock, "queue").contains(&"\"managers\""));
    assert_eq!(dependents(lock, "managers"), ["\"managers-store\""]);
    assert_eq!(dependents(lock, "managers-store"), [""; 0]);
}
