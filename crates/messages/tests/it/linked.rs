//! No program holds the message rules yet.

/// The crates that may stand on the rules, none of them a program's. The
/// managers' two come by another branch.
const UNLINKED: &[&str] = &[
    "messages",
    "messages-pass",
    "messages-store",
    "managers",
    "managers-store",
];

/// The packages of a lock file that depend on `name` themselves.
fn dependents<'a>(lock: &'a str, name: &str) -> Vec<&'a str> {
    let line = format!(" \"{name}\",");
    lock.split("[[package]]")
        .filter(|package| package.lines().any(|l| l == line))
        .filter_map(|package| package.lines().find_map(|l| l.strip_prefix("name = ")))
        .map(|quoted| quoted.trim_matches('"'))
        .collect()
}

/// Until the feature is there to switch off, nothing may ship the rules,
/// their store or their pass, by way of another crate either.
#[test]
fn no_program_holds_the_message_rules() {
    let lock = include_str!("../../../../Cargo.lock");
    // The search finds what is there.
    assert!(dependents(lock, "queue").contains(&"messages"));
    assert!(dependents(lock, "messages").contains(&"messages-store"));
    for name in UNLINKED {
        for on in dependents(lock, name) {
            assert!(UNLINKED.contains(&on), "{on} depends on {name}");
        }
    }
}
