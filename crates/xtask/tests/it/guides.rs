//! A sentence the programs say may send a person to a section of
//! deploy/README.md, as `(deploy/README.md, "<heading>")`. Each such
//! heading is one the guide has (#2335): a section renamed or moved
//! fails here, not on the host of the person who reads the sentence.

use xtask::root;

use super::texts::texts;

/// The headings `(deploy/README.md, \"<heading>\")` names in `text`, as
/// the sentence is written in Rust source.
fn named(text: &str) -> Vec<String> {
    const AT: &str = "(deploy/README.md, \\\"";
    text.match_indices(AT)
        .filter_map(|(at, _)| {
            let rest = &text[at + AT.len()..];
            rest.find("\\\")").map(|end| rest[..end].to_owned())
        })
        .collect()
}

#[test]
fn a_named_heading_is_read_in_its_escaped_form() {
    let src = r#"format!("x (deploy/README.md, \"Obeya\")"), "(deploy/README.md, \"A b\")""#;
    assert_eq!(named(src), ["Obeya", "A b"]);
    assert!(named("deploy/README.md says").is_empty());
}

#[test]
fn each_guide_a_sentence_names_is_a_heading_of_deploy_readme() {
    let readme = std::fs::read_to_string(root().join("deploy/README.md")).unwrap();
    let headings: Vec<&str> = readme
        .lines()
        .filter(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim())
        .collect();
    let mut seen = 0;
    let mut missing = Vec::new();
    for (path, text) in texts(&["ls-files", "-z", "crates"], |p| {
        p.ends_with(".rs") && p.contains("/src/")
    }) {
        for heading in named(&text) {
            seen += 1;
            if !headings.contains(&heading.as_str()) {
                missing.push(format!("{path}: {heading:?}"));
            }
        }
    }
    assert!(
        seen > 0,
        "no sentence names a guide: the scan reads nothing"
    );
    assert!(
        missing.is_empty(),
        "no such heading in deploy/README.md: {missing:#?}"
    );
}
