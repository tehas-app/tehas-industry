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
