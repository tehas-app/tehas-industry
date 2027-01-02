//! The paths an issue names: industry's one reading, both grammars.

use queue::{has_spec, meets, path, paths, shared};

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

/// The block a cycle of tehas 2.4 works from, with `scope` in it.
fn block(scope: &str) -> String {
    format!(
        "Fix it.\n\n```pi-spec v1\n{{\n  \"problem\": \"p\",\n  \"criteria\": [],\n  \
         \"scope\": {scope},\n  \"size\": \"S\"\n}}\n```\n"
    )
}

#[test]
fn the_scope_of_a_spec_block_is_read() {
    let scope = r#"{ "paths": ["console/cycle/src/main.rs", "./docs/", "Makefile"], "out": ["src/no.rs"] }"#;
    let named = v(&["Makefile", "console/cycle/src/main.rs", "docs/"]);
    assert_eq!(paths(&block(scope)), named);
    // As the code host may give it, and with the rule of dashes that pi-rukas writes.
    assert_eq!(paths(&block(scope).replace('\n', "\r\n")), named);
    assert_eq!(paths(&block(scope).replace("v1\n", "v1\n---\n")), named);
    // A span beside it may only mention a file, as beside a list.
    assert_eq!(paths(&format!("See `src/b.rs`.\n{}", block(scope))), named);
}

#[test]
fn a_scope_and_a_list_are_read_together() {
    let body = format!(
        "One [paths: `lib/a.sh`].\n{}",
        block(r#"{"paths": ["src/a.rs"]}"#)
    );
    assert_eq!(paths(&body), v(&["lib/a.sh", "src/a.rs"]));
}

/// The scope is free text to the driver, so a pattern in it is held as the folder it is in.
#[test]
fn a_pattern_in_a_scope_is_its_folder() {
    let body = block(r#"{"paths": ["src/**", "docs/*.md", "crates/queue/src/{a,b}.rs", "*.md"]}"#);
    assert_eq!(paths(&body), v(&["crates/queue/src/", "docs/", "src/"]));
}

/// What a writer adds in a `[paths: ...]` list is taken off here too.
#[test]
fn a_scope_is_cleaned_as_a_list_is() {
    let body = block(r#"{"paths": ["src/a.rs (new)", "`src/b.rs`", "`docs/**` (new)"]}"#);
    assert_eq!(paths(&body), v(&["docs/", "src/a.rs", "src/b.rs"]));
}

#[test]
fn a_block_that_names_no_path_leaves_the_text_to_be_read() {
    for scope in [
        "{}",
        r#"{"paths": []}"#,
        r#"{"paths": "src/a.rs"}"#,
        r#"{"paths": [1]}"#,
        "null",
    ] {
        let body = format!("Change `src/b.rs`.\n{}", block(scope));
        assert_eq!(paths(&body), v(&["src/b.rs"]), "{scope}");
    }
    let cut = "Change `src/b.rs`.\n```pi-spec v1\n{\"scope\": {\"paths\": [\"src/a.rs\"]}\n```\n";
    assert_eq!(paths(cut), v(&["src/b.rs"]));
}

/// A block shown as an example, or of another name, is no brief of the issue.
#[test]
fn a_quoted_or_a_renamed_block_is_not_read() {
    let own = block(r#"{"paths": ["src/a.rs"]}"#);
    for body in [
        format!("````markdown\n{own}````\n"),
        own.replace("pi-spec v1", "pi-spec-example v1"),
        own.replace("pi-spec v1", "json"),
        own.replace("```pi", "    ```pi"),
    ] {
        assert!(paths(&body).is_empty(), "{body}");
    }
    // Fences of tildes hold a brief as well: the factory looks at the name alone.
    assert_eq!(paths(&own.replace("```", "~~~")), v(&["src/a.rs"]));
    // The brief behind an example is still read.
    let both = format!(
        "````markdown\n{}````\n{own}",
        block(r#"{"paths": ["src/x.rs"]}"#)
    );
    assert_eq!(paths(&both), v(&["src/a.rs"]));
}

/// The rule of the factory's `spec_block`, by its own cases.
#[test]
fn a_body_has_a_spec_when_it_has_one_block_of_json() {
    let one = "```pi-spec v1\n{\"a\": 1}\n```\n";
    for has in [
        one.to_owned(),
        format!("Text.\n\n   {one}More."),
        one.replace("v1\n", "v1\n---\n"),
        one.replace("```", "`````"),
        one.replace("```", "~~~"),
        // A line of a no-break space alone is an empty one.
        one.replace("v1\n", "v1\n---\n\u{a0}\n")
            .replace("}\n", "}\n\u{a0}\n"),
        one.replace("{\"a\": 1}", "[1]"),
        one.replace('\n', "\r\n"),
        // A shorter run closes no block, and is no part of its text.
        "`````pi-spec v1\n{\n```\n\"a\": 1}\n`````\n".to_owned(),
        // A fence with no name opens nothing, so the block behind it is read.
        format!("````\n{one}"),
    ] {
        assert!(has_spec(&has), "{has}");
    }
    for none in [
        String::new(),
        "pi-spec v1 {}".to_owned(),
        format!("{one}{one}"),
        one.replace("{\"a\": 1}", "not json"),
        one.replace("v1\n", "v1\n---\n***\n"),
        one.replace("v1", "v2"),
        format!("{one}{}", one.replace("```", "~~~")),
        // JSON that the factory's reader refuses, though its form is right.
        one.replace("1}", "1e999}"),
        one.replace("1}", "\"\\ud800\"}"),
        format!("    {one}"),
        format!("````markdown\n{one}````\n"),
        "```pi-spec v1\n{}\n".to_owned(),
    ] {
        assert!(!has_spec(&none), "{none}");
    }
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

/// Each change adds a fragment of its own to `changelog.d/`, so the folder
/// meets nothing and two fragments meet only when they are one file. The
/// running notes file stays a real meeting (#1289).
#[test]
fn a_fragment_folder_meets_only_the_same_fragment() {
    // A sibling names the folder; the collector removes another fragment.
    assert!(!meets("changelog.d/", "changelog.d/823.md"));
    assert!(!meets("changelog.d", "changelog.d/823.md"));
    assert!(!meets("changelog.d/1703.md", "changelog.d/823.md"));
    assert!(!meets("changelog.d/", "changelog.d/"));
    assert!(meets("changelog.d/823.md", "changelog.d/823.md"));
    assert!(!meets("docs/changelog.d/1.md", "docs/changelog.d/2.md"));
    // A wider folder still meets what is under it.
    assert!(meets("docs/", "docs/changelog.d/2.md"));
    assert!(meets("CHANGELOG.md", "CHANGELOG.md"));

    let sibling = v(&[
        "changelog.d/",
        "console/dispatch/src/decide/retry.rs",
        "console/dispatch/tests/fixtures/",
    ]);
    let collector = v(&["CHANGELOG.md", "changelog.d/823.md"]);
    assert!(shared(&sibling, &collector).is_empty());
    let manual = v(&["CHANGELOG.md", "changelog.d/1697.md", "man/tehas.1"]);
    assert_eq!(shared(&manual, &collector), v(&["CHANGELOG.md"]));
}
