use serde_json::{Value, json};

use super::*;
use crate::layout::signed_tehas_release;

const KNOWN: &str = "v2.4.0";
const PATCH: &str = "v2.4.2";
const OWN: &str = "2.4.1";
const CARRIED: &str = port_site::entry::SHIPPED_LIST;

/// The package of `tag` with `files`.
fn package(tag: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let (files, _key) = signed_tehas_release(tag, files);
    files.into_iter().next().unwrap().1
}

fn asks(industry: &str) -> Vec<u8> {
    json!({"api": 1, "industry": industry})
        .to_string()
        .into_bytes()
}

/// The carried list with `edits` in its first entry: a member by its path, and
/// its new JSON, or nothing to take it out.
fn changed(edits: &[(&str, &str)]) -> Vec<u8> {
    let mut list: Value = serde_json::from_str(CARRIED).unwrap();
    for (path, new) in edits {
        let (at, name) = path.rsplit_once('/').unwrap();
        let of = list.pointer_mut(&format!("/entries/0/entry{at}")).unwrap();
        let of = of.as_object_mut().unwrap();
        match *new {
            "" => assert!(of.remove(name).is_some(), "{path}"),
            new => drop(of.insert(name.to_owned(), serde_json::from_str(new).unwrap())),
        }
    }
    list.to_string().into_bytes()
}

/// The JSON of one member of the carried entry.
fn carried(name: &str) -> String {
    let list: Value = serde_json::from_str(CARRIED).unwrap();
    list["entries"][0]["entry"][name].to_string()
}

/// The first question of the carried list, as a path of [`changed`].
fn a_question() -> String {
    let all: BTreeMap<String, String> = serde_json::from_str(&carried("operations")).unwrap();
    format!("/operations/{}", all.keys().next().unwrap())
}

fn judged(tag: &str, files: &[(&str, &[u8])]) -> Result<(), String> {
    fits(&package(tag, files), tag, KNOWN, OWN, CARRIED).map_err(|why| industry_first(&why, tag))
}

/// A patch that names [`KNOWN`] as its industry, with the lists `list`.
fn patch(list: &[u8]) -> Result<(), String> {
    judged(PATCH, &[(REQUIRES, &asks(KNOWN)), (LISTS, list)])
}

#[test]
fn only_a_later_final_of_the_carried_finals_minor_is_a_patch() {
    for (tag, known, at) in [
        ("v2.4.0", "v2.4.0", Beside::Same),
        ("main", "v2.4.0", Beside::Same),
        ("v9.9.9", "commit 0123", Beside::Same),
        ("v2.3.9", "v2.4.0", Beside::Before),
        ("v2.4.0-rc.1", "v2.4.0", Beside::Before),
        ("v2.4.1", "v2.4.0", Beside::Patch),
        ("v2.4.10", "v2.4.9", Beside::Patch),
        ("v2.4.1-rc.1", "v2.4.0", Beside::Past),
        ("v2.4.1", "v2.4.0-rc.1", Beside::Past),
        ("v2.4.0", "v2.4.0-rc.1", Beside::Past),
        ("v2.5.0", "v2.4.0", Beside::Past),
        ("v3.4.1", "v2.4.0", Beside::Past),
    ] {
        assert_eq!(beside(tag, known), at, "{tag} beside {known}");
    }
}

#[test]
fn a_patch_with_the_carried_lists_fits() {
    assert_eq!(patch(CARRIED.as_bytes()), Ok(()));
    // What the gateway does not go by.
    let list = changed(&[
        ("/version", r#""9.9.9""#),
        ("/commit", r#""0""#),
        ("/dist_sha256", r#""0""#),
        ("/routes_sha256", r#""0""#),
    ]);
    assert_eq!(patch(&list), Ok(()));
    // The order of the questions says nothing.
    let was = carried("operations");
    let mut turned: Vec<&str> = was[1..was.len() - 1].split(',').collect();
    turned.reverse();
    let turned = format!("{{{}}}", turned.join(","));
    let list = String::from_utf8(changed(&[])).unwrap();
    assert!(list.contains(&was) && was != turned);
    assert_eq!(patch(list.replace(&was, &turned).as_bytes()), Ok(()));
}

/// One list that differs is refused, and named.
#[test]
fn a_patch_with_another_list_is_refused() {
    let question = a_question();
    let mut origins: Vec<Value> = serde_json::from_str(&carried("origins")).unwrap();
    origins.reverse();
    let origins = json!(origins).to_string();
    let mut shapes: Vec<Value> = serde_json::from_str(&carried("token_shapes")).unwrap();
    shapes.push(json!({"prefix": "new_", "rest": "word", "least": 16}));
    let shapes = json!(shapes).to_string();
    let cases: [(&str, &[(&str, &str)]); 10] = [
        ("operations", &[("/operations/New", r#""0""#)]),
        ("operations", &[(&question, r#""0""#)]),
        ("operations", &[("/operations", "")]),
        ("reach", &[("/reach/exact", "[]")]),
        ("reach", &[("/reach", "null")]),
        ("origins", &[("/origins", &origins)]),
        ("token_shapes", &[("/token_shapes", &shapes)]),
        (
            "git_root",
            &[("/git_root", r#""https://git.example.com/""#)],
        ),
        ("git_root", &[("/git_root", "")]),
        ("reach, git_root", &[("/reach", "null"), ("/git_root", "")]),
    ];
    for (names, edits) in cases {
        let why = patch(&changed(edits)).unwrap_err();
        assert!(why.contains(&format!("(github: {names}): ")), "{why}");
        assert!(why.contains("nothing was changed. Industry first"), "{why}");
    }
}

/// The factory's own cases of what counts as a difference, each with its right answer. The
/// two decisions are the same today: a case that is to part them stands here by its name.
#[test]
fn the_comparison_is_that_of_the_factory() {
    #[derive(Deserialize)]
    struct Case {
        name: String,
        then: serde_json::Map<String, Value>,
        now: serde_json::Map<String, Value>,
        differ: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Sample {
        api: u64,
        cases: Vec<Case>,
    }
    let sample = include_str!("../../../../vendor/tehas/api/plugins-lists.sample.json");
    let sample: Sample = serde_json::from_str(sample).unwrap();
    assert_eq!(sample.api, 1);
    let mut met = std::collections::BTreeSet::new();
    for case in sample.cases {
        let with = |members| {
            let mut list: Value = serde_json::from_str(CARRIED).unwrap();
            let entry = list["entries"][0]["entry"].as_object_mut().unwrap();
            entry.extend(members);
            list.to_string()
        };
        let (then, now) = (with(case.then), with(case.now));
        let package = package(PATCH, &[(REQUIRES, &asks(KNOWN)), (LISTS, now.as_bytes())]);
        let said = fits(&package, PATCH, KNOWN, OWN, &then);
        if case.differ.is_empty() {
            assert_eq!(said, Ok(()), "{}", case.name);
        } else {
            let names = format!("(github: {}): ", case.differ.join(", "));
            let why = said.unwrap_err();
            assert!(why.contains(&names), "{}: {why}", case.name);
        }
        met.extend(case.differ);
    }
    let all = ["git_root", "operations", "origins", "reach", "token_shapes"];
    assert_eq!(met.iter().collect::<Vec<_>>(), all, "each list has a case");
}

type Change = fn(&mut Value);

/// A member or a form that this industry does not know could be a rule that its gateway
/// does not keep. Of an older release only the form counts.
#[test]
fn a_list_that_is_not_known_is_refused() {
    let with = |change: Change| {
        let mut list: Value = serde_json::from_str(CARRIED).unwrap();
        change(&mut list);
        list.to_string().into_bytes()
    };
    let cases: [(&str, Change); 5] = [
        ("the member hosts of github,", |l| {
            l["entries"][0]["entry"]["hosts"] = json!([]);
        }),
        ("the member until of github,", |l| {
            l["entries"][0]["until"] = Value::Null;
        }),
        // One that is known in an entry is not known beside it.
        ("the member label of github,", |l| {
            l["entries"][0]["label"] = json!("GitHub");
        }),
        ("the member rules,", |l| l["rules"] = json!({})),
        ("the member version,", |l| l["version"] = json!("1")),
    ];
    for (names, change) in cases {
        let why = patch(&with(change)).unwrap_err();
        assert!(
            why.contains(names) && why.contains("which this industry does not know"),
            "{why}"
        );
        assert!(why.contains("nothing was changed. Industry first"), "{why}");
        assert_eq!(judged("v2.3.9", &[(LISTS, &with(change))]), Ok(()));
    }
    // Another form need not have what this one has.
    for list in [with(|l| l["api"] = json!(2)), br#"{"api": 2}"#.to_vec()] {
        for why in [patch(&list), judged("v2.3.9", &[(LISTS, &list)])] {
            let why = why.unwrap_err();
            let says = "it has the form 2, and this industry reads 1";
            assert!(why.contains(says), "{why}");
        }
    }
}

#[test]
fn a_patch_with_another_set_of_plugins_is_refused() {
    let list = |change: fn(&mut Vec<Value>)| {
        let mut list: Value = serde_json::from_str(CARRIED).unwrap();
        change(list["entries"].as_array_mut().unwrap());
        patch(list.to_string().as_bytes()).unwrap_err()
    };
    let why = list(|e| e[0]["plugin"] = json!("other"));
    assert!(why.contains("(github: left out; other: new)"), "{why}");
    let why = list(|e| e.push(e[0].clone()));
    assert!(why.contains("it names github twice"), "{why}");
}

/// A patch past the carried release says which industry it needs and holds its
/// lists, or it is refused.
#[test]
fn a_patch_that_does_not_say_what_it_needs_is_refused() {
    let lists = (LISTS, CARRIED.as_bytes());
    let with = |requires: &[u8]| judged(PATCH, &[(REQUIRES, requires), lists]);
    let long = format!(
        "{{\"api\": 1, \"industry\": \"v2.4.0\"}}{}",
        " ".repeat(1024)
    );
    for (requires, says) in [
        ("", "does not read"),
        ("{}", "does not read"),
        ("[1, \"v2.4.0\"]x", "does not read"),
        (
            r#"{"api": 1, "api": 1, "industry": "v2.4.0"}"#,
            "does not read",
        ),
        (r#"{"api": 2}"#, "has the form 2, and this industry reads 1"),
        (r#"{"api": 1}"#, "names no release"),
        (r#"{"api": 1, "industry": "2.4.0"}"#, "names no release"),
        (r#"{"api": 1, "industry": ""}"#, "names no release"),
        (long.as_str(), "more than the 1024 bytes"),
    ] {
        let why = with(requires.as_bytes()).unwrap_err();
        assert!(why.contains(says), "{requires}: {why}");
        assert!(why.contains("Industry first, then its factories"), "{why}");
    }
    let why = judged(PATCH, &[lists]).unwrap_err();
    assert!(why.contains("it has no api/requires.json"), "{why}");
    let why = judged(PATCH, &[(REQUIRES, &asks(KNOWN))]).unwrap_err();
    assert!(why.contains("its package has none"), "{why}");
    let why = patch(b"{").unwrap_err();
    assert!(why.contains("it does not read"), "{why}");
    // A field that this industry does not know informs, and asks nothing.
    let more = br#"{"api": 1, "industry": "v2.4.0", "more": [2]}"#;
    assert_eq!(with(more), Ok(()));
}

#[test]
fn a_patch_that_needs_a_later_industry_names_it() {
    let with = |industry: &str, own: &str| {
        let made = package(
            PATCH,
            &[(REQUIRES, &asks(industry)), (LISTS, CARRIED.as_bytes())],
        );
        fits(&made, PATCH, KNOWN, own, CARRIED)
    };
    for (industry, own) in [
        ("v2.4.1", "2.4.1"),
        ("v2.4.0-alpha.10", "2.4.0-beta.1"),
        ("v2.4.0-alpha.2", "2.4.0-alpha.10"),
        ("v2.4.0-rc.1", "2.4.0"),
    ] {
        assert_eq!(with(industry, own), Ok(()), "{industry} of {own}");
    }
    for (industry, own) in [
        ("v2.4.2", "2.4.1"),
        ("v2.4.0", "2.4.0-rc.9"),
        ("v2.4.0-alpha.10", "2.4.0-alpha.2"),
        ("v2.4.10", "2.4.9"),
    ] {
        let why = with(industry, own).unwrap_err();
        let says = format!(
            "the package of tehas {PATCH} needs industry {industry} or a later one, and this is v{own}"
        );
        assert!(why.starts_with(&says), "{why}");
    }
    let why = with("v2.4.0", "a build").unwrap_err();
    assert!(why.contains("this one, a build, is no release"), "{why}");
}

/// An older release is taken where the gateway lists each of its questions,
/// with the text that it asks.
#[test]
fn an_older_release_asks_no_question_that_is_not_listed() {
    let older = |list: &[u8]| judged("v2.3.9", &[(LISTS, list)]);
    assert_eq!(judged("v2.1.0", &[]), Ok(()));
    assert_eq!(
        judged("v2.1.0", &[(LISTS, br#"{"api": 1, "entries": []}"#)]),
        Ok(())
    );
    let question = a_question();
    let fewer = changed(&[(&question, ""), ("/reach", "null")]);
    assert_eq!(older(&fewer), Ok(()));
    let more = [
        ("/operations/NewOne", r#""0""#),
        ("/operations/NewTwo", r#""0""#),
    ];
    let why = older(&changed(&more)).unwrap_err();
    assert!(why.contains("asks 2 questions that v2.4.0"), "{why}");
    assert!(why.contains("NewOne among them"), "{why}");
    assert!(older(&changed(&[(&question, r#""0""#)])).is_err());
    let why = older(b"{").unwrap_err();
    assert!(why.contains("it does not read"), "{why}");
}

#[test]
fn the_carried_release_and_what_is_no_release_are_asked_nothing() {
    for tag in [KNOWN, "main"] {
        assert_eq!(fits(b"no package", tag, KNOWN, OWN, CARRIED), Ok(()));
    }
}
