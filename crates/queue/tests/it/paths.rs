//! The paths an issue names: industry's one reading, both grammars.

use queue::paths::{meets, path, paths, shared};

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn backticked_spans_are_read_when_no_list_is_given() {
    let body = "Touch `lib/config.sh`, `bootstrap.sh` and `libexec/`. Not `v0.18.0`.";
    assert_eq!(
        paths(body),
        v(&["bootstrap.sh", "lib/config.sh", "libexec/"])
    );
}

#[test]
fn a_paths_list_is_read_in_the_factorys_form() {
    let body = "Deliverable one [paths: `lib/a.sh`, `console/core/src/b.rs` (new)].\n\
        Two [paths: Makefile, docs/ , `odd,name.md`, ./src/main.rs:12]\n\
        See also [paths: ]";
    assert_eq!(
        paths(body),
        v(&[
            "Makefile",
            "console/core/src/b.rs",
            "docs/",
            "lib/a.sh",
            "src/main.rs"
        ])
    );
}

#[test]
fn a_list_wins_over_spans_that_only_mention_files() {
    let body = "Change [paths: `src/a.rs`]. Out of scope: `AGENTS.md`, `src/b.rs`.";
    assert_eq!(paths(body), v(&["src/a.rs"]));
}

#[test]
fn list_items_that_leave_the_repository_are_dropped() {
    let body = "[paths: /etc/passwd, ~/notes.md, https://example.org/x, `a b.rs`, ok.rs";
    assert_eq!(paths(body), v(&["ok.rs"]));
}

#[test]
fn a_span_needs_a_slash_or_an_extension() {
    assert_eq!(path("Makefile"), None);
    assert_eq!(path("src/Makefile"), Some("src/Makefile".into()));
    assert_eq!(path("x.sh:3"), Some("x.sh".into()));
}

#[test]
fn meets_and_shared_read_directories() {
    assert!(meets("docs/", "docs/a.md"));
    assert!(!meets("doc", "docs/a.md"));
    assert_eq!(
        shared(&v(&["docs/"]), &v(&["docs/a.md", "x"])),
        v(&["docs/a.md"])
    );
}
