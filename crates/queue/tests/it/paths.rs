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

/// The body that held every other issue of its factory (#1413): its out of
/// scope line named all of `src/`.
#[test]
fn spans_after_out_of_scope_on_a_line_are_not_read() {
    let body = "Files: `frontend/a.tsx`; `frontend/a.test.tsx` (new).\n\n\
        Scope: one pull request. Out of scope: `frontend/b.tsx`, any file under `src/`, the person page.\n\n\
        Done when: `frontend/a.test.tsx` passes.";
    assert_eq!(paths(body), v(&["frontend/a.test.tsx", "frontend/a.tsx"]));
    let shouted = "Change `src/a.rs`. OUT-OF-SCOPE: `src/b.rs`.";
    assert_eq!(paths(shouted), v(&["src/a.rs"]));
}

#[test]
fn an_out_of_scope_heading_fences_its_section() {
    let body = "## Deliverables\n\n1. Change `src/a.rs`.\n\n\
        ## Out of scope\n\n- `src/b.rs`\n\n- `docs/`\n\n\
        ## Done when\n\nRun `tests/a_test.rs`.";
    assert_eq!(paths(body), v(&["src/a.rs", "tests/a_test.rs"]));
}

#[test]
fn an_out_of_scope_label_fences_the_list_under_it() {
    let body = "Change `src/a.rs`.\n\n**Out of scope:**\n- `src/b.rs`\n- `src/c.rs`\n\n\
        Then `src/d.rs`. Out of scope, these:\n- `src/e.rs`\n\nLast `src/f.rs`.";
    assert_eq!(paths(body), v(&["src/a.rs", "src/d.rs", "src/f.rs"]));
}

#[test]
fn a_git_ref_is_not_a_path() {
    let body = "Checked against `origin/main` and `upstream/dev`, see `refs/heads/x`. \
        Change `src/origin/a.rs`.";
    assert_eq!(paths(body), v(&["src/origin/a.rs"]));
    assert_eq!(path("origin/main"), None);
    // A list item says it is a path, whatever it looks like.
    assert_eq!(paths("[paths: `refs/a.md`]"), v(&["refs/a.md"]));
}

#[test]
fn a_fenced_block_is_still_not_read() {
    let body = "```\nlet x = `src/x.rs`;\n```\nChange `src/a.rs`, then ``src/b.rs``.";
    assert_eq!(paths(body), v(&["src/a.rs", "src/b.rs"]));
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
