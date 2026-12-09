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

/// The calls whose folder is root's copy, and where the folder is among
/// their arguments (from 0).
const CALLS: [(&str, usize); 3] = [
    ("github_setup::check(", 2),
    ("github_setup::check_factory(", 2),
    ("github_setup::setup(", 3),
];

/// The arguments of the one call that opens with `call` (its name and its
/// open parenthesis), each as written, trimmed, with where it starts in
/// `text`: split at the commas that are not inside a parenthesis, a bracket
/// or a brace of their own.
fn placed_arguments(text: &str, call: &str) -> Vec<(usize, String)> {
    let found: Vec<usize> = text.match_indices(call).map(|(at, _)| at).collect();
    assert_eq!(found.len(), 1, "{call} in {CLI}: {found:?}");
    let open = found[0] + call.len();
    let mut out = vec![(open, String::new())];
    let mut depth = 0usize;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((open + i + 1, String::new()));
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().1.push(c);
    }
    out.iter()
        .map(|(at, a)| (at + a.len() - a.trim_start().len(), a.trim().to_owned()))
        .filter(|(_, a)| !a.is_empty())
        .collect()
}

/// The same, each argument as written alone.
fn arguments(text: &str, call: &str) -> Vec<String> {
    placed_arguments(text, call)
        .into_iter()
        .map(|(_, a)| a)
        .collect()
}

/// Where the word `dir` is written in `text`, a name of its own.
fn dirs(text: &str) -> Vec<usize> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices("dir")
        .map(|(at, _)| at)
        .filter(|&at| {
            !text[..at].chars().next_back().is_some_and(word)
                && !text[at + 3..].chars().next().is_some_and(word)
        })
        .collect()
}

/// Whether the call that opens with `call` reads the settings' files from
/// root's copy: its argument at `at` (from 0), the folder, is `dir`, bound
/// once to the tree the settings were loaded from, and named nowhere
/// between that binding and the call but as the folder of one of
/// [`CALLS`]: so it is not bound again, nor shadowed, on the way.
fn reads_the_copy(call: &str, at: usize) {
    let text = cli();
    let bound: Vec<usize> = text.match_indices(DIR).map(|(at, _)| at).collect();
    assert_eq!(
        (
            bound.len(),
            text.lines().filter(|l| l.trim() == DIR).count()
        ),
        (1, 1),
        "{CLI}: the folder is not bound to loaded.dir()"
    );
    let args = placed_arguments(&text, call);
    assert_eq!(
        args.get(at).map(|(_, a)| a.as_str()),
        Some("dir"),
        "{call} {args:?}"
    );
    let (from, to) = (bound[0] + DIR.len(), args[at].0);
    assert!(from <= to, "{call} is before the binding of the folder");
    let folders: Vec<usize> = CALLS
        .iter()
        .filter_map(|(c, i)| placed_arguments(&text, c).get(*i).map(|(at, _)| *at))
        .collect();
    let other: Vec<usize> = dirs(&text[..to])
        .into_iter()
        .filter(|d| *d >= from && !folders.contains(d))
        .collect();
    assert!(
        other.is_empty(),
        "{CLI}: `dir` is named again between its binding and {call}, at {:?}",
        other
            .iter()
            .map(|d| text[..*d].lines().count())
            .collect::<Vec<_>>()
    );
}

#[test]
fn github_check_reads_the_repositories_from_roots_copy() {
    let (call, at) = CALLS[0];
    reads_the_copy(call, at);
}

#[test]
fn github_check_of_a_factory_reads_its_repositories_from_roots_copy() {
    let (call, at) = CALLS[1];
    reads_the_copy(call, at);
}

#[test]
fn github_setup_reads_the_repositories_from_roots_copy() {
    let (call, at) = CALLS[2];
    reads_the_copy(call, at);
}

#[test]
fn the_arguments_of_a_call_are_split_at_its_own_commas() {
    let text = "x; f(&r, g(a, b), dir, [1, 2], &mut |m| h(m, n));";
    assert_eq!(
        arguments(text, "f("),
        ["&r", "g(a, b)", "dir", "[1, 2]", "&mut |m| h(m, n)"]
    );
    assert_eq!(placed_arguments(text, "f(")[2], (18, "dir".to_owned()));
}

#[test]
fn the_word_dir_is_found_alone_and_never_inside_another_name() {
    let text = "let dir = x; dirs(dir_of, a.dir, (dir)); redir";
    assert_eq!(dirs(text), [4, 28, 34]);
}
