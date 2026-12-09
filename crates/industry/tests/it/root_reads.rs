//! The reads of root's copy of the settings that no test can drive:
//! `industry github check` and `industry github setup` refuse to run but as
//! root, on the host's own runner, so a test cannot change the checkout
//! under them. Each of their reads is read here from the source instead,
//! one test per read: it passes the folder the settings were loaded from,
//! root's copy (`dir`, bound to `loaded.dir()`), never the checkout the
//! industry user can change (#2357).

use std::path::Path;

/// Where the reads are.
const CLI: &str = "crates/industry/src/host/cli.rs";

/// The binding every read takes its folder from.
const DIR: &str = "let (s, dir) = (&loaded.settings, loaded.dir());";

fn cli() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(CLI)).unwrap()
}

/// The arguments of the one call that opens with `call` (its name and its
/// open parenthesis), each as written, trimmed: split at the commas that
/// are not inside a parenthesis, a bracket or a brace of their own.
fn arguments(text: &str, call: &str) -> Vec<String> {
    let found: Vec<usize> = text.match_indices(call).map(|(at, _)| at).collect();
    assert_eq!(found.len(), 1, "{call} in {CLI}: {found:?}");
    let mut out = vec![String::new()];
    let mut depth = 0usize;
    for c in text[found[0] + call.len()..].chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(c);
    }
    out.iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect()
}

/// Whether the call that opens with `call` reads the settings' files from
/// root's copy: its argument at `at` (from 0), the folder, is `dir`, bound
/// once to the tree the settings were loaded from.
fn reads_the_copy(call: &str, at: usize) {
    let text = cli();
    assert_eq!(
        text.lines().filter(|l| l.trim() == DIR).count(),
        1,
        "{CLI}: the folder is not bound to loaded.dir()"
    );
    let args = arguments(&text, call);
    assert_eq!(
        args.get(at).map(String::as_str),
        Some("dir"),
        "{call} {args:?}"
    );
}

#[test]
fn github_check_reads_the_repositories_from_roots_copy() {
    reads_the_copy("github_setup::check(", 2);
}

#[test]
fn github_check_of_a_factory_reads_its_repositories_from_roots_copy() {
    reads_the_copy("github_setup::check_factory(", 2);
}

#[test]
fn github_setup_reads_the_repositories_from_roots_copy() {
    reads_the_copy("github_setup::setup(", 3);
}

#[test]
fn the_arguments_of_a_call_are_split_at_its_own_commas() {
    let text = "x; f(&r, g(a, b), dir, [1, 2], &mut |m| h(m, n));";
    assert_eq!(
        arguments(text, "f("),
        ["&r", "g(a, b)", "dir", "[1, 2]", "&mut |m| h(m, n)"]
    );
}
