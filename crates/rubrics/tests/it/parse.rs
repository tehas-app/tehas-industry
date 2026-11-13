use rubrics::{RubricSet, parse, parse_traits, trait_ok};

const GOOD: &str = r#"---
# a comment line
name: Redundant tests
description: "Whether the cycle wrote the tests the project asks for, and no more."
traits: ["lang=rust"]          # optional: only factories with every word
pass: 0.8                      # a score at or above it passes
labels:
  - value: "as_asked"
    description: "As \"asked\"."
    score: 1
  - value: some_redundant
    description: One extra case.
    score: 0.8
  - value: "dominated"
    description: "Mostly redundant."
    score: 0.2
---
**Rubric**

What to assess.

**Reason**

What the reason names.
"#;

fn refused(text: &str, why: &str) {
    match parse(text) {
        Ok(r) => panic!("parsed, wanted a refusal with {why:?}: {r:?}"),
        Err(e) => assert!(e.reason.contains(why), "{e} does not say {why:?}"),
    }
}

fn with(from: &str, to: &str) -> String {
    assert!(GOOD.contains(from), "{from:?}");
    GOOD.replacen(from, to, 1)
}

#[test]
fn reads_every_field() {
    let r = parse(GOOD).unwrap();
    assert_eq!(r.name, "Redundant tests");
    assert_eq!(
        r.description,
        "Whether the cycle wrote the tests the project asks for, and no more."
    );
    assert_eq!(r.traits, ["lang=rust"]);
    assert_eq!(r.pass, 0.8);
    let labels: Vec<_> = r
        .labels
        .iter()
        .map(|l| (l.value.as_str(), l.description.as_str(), l.score))
        .collect();
    assert_eq!(
        labels,
        [
            ("as_asked", "As \"asked\".", 1.0),
            ("some_redundant", "One extra case.", 0.8),
            ("dominated", "Mostly redundant.", 0.2),
        ]
    );
    assert!(r.body.starts_with("**Rubric**") && r.body.ends_with("names."));
    assert_eq!(r.score("some_redundant"), Some(0.8));
    assert_eq!(r.score("missing"), None);
    assert!(r.passes(0.8) && r.passes(1.0) && !r.passes(0.2));
}

#[test]
fn traits_are_optional() {
    let r = parse(&with(
        "traits: [\"lang=rust\"]          # optional: only factories with every word\n",
        "",
    ))
    .unwrap();
    assert!(r.traits.is_empty());
    assert!(r.applies_to(&[]));
}

#[test]
fn a_score_outside_0_to_1_is_refused() {
    refused(&with("score: 1\n", "score: 1.5\n"), "not from 0 to 1");
    refused(&with("score: 0.2\n", "score: -0.1\n"), "not from 0 to 1");
    refused(&with("score: 0.2\n", "score: NaN\n"), "not from 0 to 1");
    refused(&with("score: 0.2\n", "score: low\n"), "not a number");
    refused(&with("pass: 0.8 ", "pass: 2 "), "not from 0 to 1");
}

#[test]
fn labels_are_unique() {
    refused(
        &with("value: \"dominated\"", "value: \"as_asked\""),
        "given twice",
    );
}

#[test]
fn pass_is_one_of_the_label_scores() {
    refused(
        &with("pass: 0.8 ", "pass: 0.5 "),
        "not the score of any label",
    );
}

#[test]
fn traits_come_from_the_vocabulary() {
    refused(&with("lang=rust", "colour=blue"), "not in the vocabulary");
    refused(
        &with("lang=rust", "shape=spaceship"),
        "not in the vocabulary",
    );
    refused(
        &with("[\"lang=rust\"]", "[\"lang=rust\", \"lang=rust\"]"),
        "given twice",
    );
    refused(&with("[\"lang=rust\"]", "[]"), "empty list");
    refused(&with("[\"lang=rust\"]", "lang=rust"), "[...] list");
}

#[test]
fn the_vocabulary_matches_mw_trait_ok() {
    for w in [
        "lang=rust",
        "lang=c++",
        "lang=c#",
        "shape=platform",
        "tests=vitest",
        "tests=2e2",
        "gate=long",
        "ui=no",
    ] {
        assert!(trait_ok(w), "{w}");
    }
    for w in [
        "lang",
        "lang=",
        "lang=Rust",
        "lang=1c",
        "shape=app",
        "tests=-x",
        "gate=medium",
        "ui=maybe",
        "os=linux",
        "=rust",
    ] {
        assert!(!trait_ok(w), "{w}");
    }
    assert_eq!(
        parse_traits(" lang=rust  ui=no ").unwrap(),
        ["lang=rust", "ui=no"]
    );
    assert!(parse_traits("lang=rust ui=perhaps").is_err());
}

#[test]
fn a_missing_or_unknown_key_is_refused() {
    refused(&with("name: Redundant tests\n", ""), "\"name\" is missing");
    refused(&with("pass: 0.8 ", "level: 0.8 "), "unknown key");
    refused(&with("    score: 0.8\n", ""), "has no score");
    refused(
        &with("    description: One extra case.\n", ""),
        "has no description",
    );
    refused(
        &with("    score: 1\n", "    score: 1\n    weight: 2\n"),
        "unknown label key",
    );
    refused(
        &with("name: Redundant tests\n", "name: A\nname: B\n"),
        "given twice",
    );
    refused(&with("name: Redundant tests", "name: \"\""), "empty");
}

#[test]
fn a_malformed_header_is_refused() {
    refused(&GOOD.replacen("---\n", "", 1), "does not start with");
    refused(&GOOD.replace("\n---\n", "\n"), "no closing");
    refused(&GOOD.replace('\n', "\r\n"), "carriage returns");
    refused(
        &with("description: \"Whether", "description: \"Whether \\n"),
        "escape",
    );
    refused(
        &with("traits: [\"lang=rust\"]", "traits: [\"lang=rust\"] extra"),
        "[...] list",
    );
    refused(
        &with(
            "description: \"Whether the cycle wrote the tests the project asks for, and no more.\"",
            "description: 'single quoted'",
        ),
        "does not take",
    );
    refused(
        &with("value: some_redundant", "value: some: redundant"),
        "\": \"",
    );
    refused(
        &with("  - value: \"dominated\"", "   - value: \"dominated\""),
        "out of line",
    );
    refused(
        &with("    score: 0.8\n", "      score: 0.8\n"),
        "out of line",
    );
    refused(
        &with("labels:\n", "labels: none\n"),
        "unexpected indented line",
    );
    refused(
        &with("value: \"as_asked\"", "value: \"As asked\""),
        "lower case",
    );
}

#[test]
fn one_label_is_not_a_rubric() {
    let one = r#"---
name: X
description: "Y."
pass: 1
labels:
  - value: "ok"
    description: "Fine."
    score: 1
---
**Rubric**

A.

**Reason**

B.
"#;
    refused(one, "at least two labels");
}

#[test]
fn the_body_has_both_sections() {
    refused(
        &GOOD.replace("**Reason**", "Reason"),
        "no **Reason** section",
    );
    refused(
        &GOOD.replace("**Rubric**", "Rubric"),
        "no **Rubric** section",
    );
    let header_only = &GOOD[..GOOD.find("**Rubric**").unwrap()];
    refused(header_only, "body is empty");
}

fn rubric(name: &str, traits: &[&str]) -> rubrics::Rubric {
    let line = if traits.is_empty() {
        String::new()
    } else {
        let words: Vec<String> = traits.iter().map(|t| format!("\"{t}\"")).collect();
        format!("traits: [{}]\n", words.join(", "))
    };
    let text = with(
        "traits: [\"lang=rust\"]          # optional: only factories with every word\n",
        &line,
    )
    .replacen("name: Redundant tests", &format!("name: {name}"), 1);
    parse(&text).unwrap()
}

fn set(rubrics: Vec<(&str, rubrics::Rubric)>) -> Result<RubricSet, rubrics::Error> {
    RubricSet::new(
        rubrics
            .into_iter()
            .map(|(f, r)| (f.to_string(), r))
            .collect(),
    )
}

fn traits(s: &str) -> Vec<String> {
    parse_traits(s).unwrap()
}

#[test]
fn the_rubric_with_more_matching_words_is_used() {
    let s = set(vec![
        ("a.md", rubric("Tests", &[])),
        ("b.md", rubric("Tests", &["lang=rust"])),
        ("c.md", rubric("Tests", &["lang=rust", "shape=cli"])),
        ("d.md", rubric("Other", &["lang=bash"])),
    ])
    .unwrap();
    let pick = |t: &str| -> Vec<(String, Vec<String>)> {
        s.select(&traits(t))
            .unwrap()
            .into_iter()
            .map(|r| (r.name.clone(), r.traits.clone()))
            .collect()
    };
    assert_eq!(pick("lang=go"), [("Tests".into(), vec![])]);
    assert_eq!(pick("lang=rust"), [("Tests".into(), traits("lang=rust"))]);
    assert_eq!(
        pick("shape=cli lang=rust lang=bash"),
        [
            ("Tests".into(), traits("lang=rust shape=cli")),
            ("Other".into(), traits("lang=bash")),
        ]
    );
}

#[test]
fn a_tie_refuses_the_set() {
    // The same name and traits tie for every factory, so the set is refused
    // before any factory is known.
    let e = set(vec![
        ("a.md", rubric("Tests", &["lang=rust", "ui=no"])),
        ("b.md", rubric("Tests", &["ui=no", "lang=rust"])),
    ])
    .unwrap_err();
    assert_eq!(e.file.as_deref(), Some("b.md"), "{e}");
    assert!(e.reason.contains("tie"), "{e}");

    // Two of one name and as many words tie only for a factory with both.
    let s = set(vec![
        ("a.md", rubric("Tests", &["lang=rust"])),
        ("b.md", rubric("Tests", &["lang=bash"])),
    ])
    .unwrap();
    assert_eq!(s.select(&traits("lang=rust")).unwrap().len(), 1);
    let e = s.select(&traits("lang=rust lang=bash")).unwrap_err();
    assert!(e.reason.contains("ties with a.md"), "{e}");

    // A longer match settles what would otherwise tie.
    let s = set(vec![
        ("a.md", rubric("Tests", &["lang=rust"])),
        ("b.md", rubric("Tests", &["lang=bash"])),
        ("c.md", rubric("Tests", &["lang=bash", "lang=rust"])),
    ])
    .unwrap();
    let r = s.select(&traits("lang=rust lang=bash")).unwrap();
    assert_eq!(r[0].traits, traits("lang=bash lang=rust"));
}

#[test]
fn an_empty_set_is_refused() {
    assert!(set(vec![]).is_err());
}
