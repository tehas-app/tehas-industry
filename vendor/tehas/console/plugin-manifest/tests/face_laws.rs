//! What a caller outside this repository is promised of the crate, held
//! through its public functions alone.

use serde_json::{json, Value};
use tehas_plugin_manifest::face::{changes, name, read, unasked, version_fits, Ask, Face, Fit};

fn manifest(asks: &[&str], more: impl serde::Serialize) -> Vec<u8> {
    let more = serde_json::to_value(more).unwrap();
    let mut m = json!({"plugin": 2, "spec": "2.0.0-r8", "name": "demo", "label": "Demo",
        "driver": "dist/driver/main.js", "timeout": 600, "asks": asks});
    for (k, v) in more.as_object().unwrap() {
        m[k] = v.clone();
    }
    m.to_string().into_bytes()
}

/// Whether every character of `text` shows.
fn printable(text: &str) -> bool {
    !text.is_empty()
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
        })
}

fn face(asks: &[&str]) -> Face {
    read(&manifest(asks, json!({})), "demo").unwrap_or_else(|w| panic!("refused: {w:?}"))
}

fn ask<'a>(f: &'a Face, word: &str) -> &'a Ask {
    f.asks.iter().find(|a| a.word == word).expect(word)
}

#[test]
fn a_manifest_gives_its_name_first_and_is_then_read_by_it() {
    let m = manifest(&["product"], json!({"version": "1.2.3"}));
    assert_eq!(name(&m).as_deref(), Ok("demo"));
    let f = read(&m, "demo").unwrap();
    assert_eq!(
        (f.label.as_str(), f.version.as_deref()),
        ("Demo", Some("1.2.3"))
    );
    let broken = manifest(&[], json!({"later": 1}));
    let why = read(&broken, "other").unwrap_err();
    assert_eq!(why.len(), 2, "the name and the other rule: {why:?}");
    assert!(
        why[0].starts_with("name") && why[1].starts_with("later"),
        "{why:?}"
    );
    let why = read(&m, "oth\u{202e}er").unwrap_err().join(" ");
    assert!(
        why.contains("demo") && printable(&why),
        "another name: {why}"
    );
}

#[test]
fn a_name_that_is_none_is_refused_and_prints_safely() {
    for bad in [json!("De mo"), json!("a\u{202e}b"), json!(7), Value::Null] {
        let why = name(&manifest(&[], json!({"name": bad}))).unwrap_err();
        assert!(
            why.starts_with("name: ") && !why.contains('\u{202e}'),
            "{why}"
        );
    }
    assert!(name(b"[]").is_err() && name(b"{").is_err());
    assert!(name(&vec![b' '; 65537]).unwrap_err().contains("65536"));
}

/// Every kind a grants line takes and a manifest may ask, by a word of it
/// and the start of its sentence in the review. The line's eleventh kind,
/// `needs:`, is no ask of a manifest of version 2.
const GRANTABLE: [(&str, &str); 10] = [
    ("view", "its /out is served"),
    ("view:map", "one of its views"),
    ("menu", "its granted views are listed"),
    ("product", "reads all of the product's code"),
    ("model:999999999", "chat completions"),
    ("model:images", "images in its model requests"),
    ("action:refresh", "a button in the view"),
    ("hook:after:change.offered", "a run on each change"),
    ("skill:grill", "its text from the pinned commit"),
    ("tool:find", "the chats it names may call it"),
];

/// A manifest that asks each word of [`GRANTABLE`], with the parts they
/// need, and two words no grants line takes.
fn every_kind() -> Face {
    let mut asks: Vec<&str> = GRANTABLE.iter().map(|(w, _)| *w).collect();
    asks.extend(["every:1h", "keep"]);
    let args = json!({"type": "object", "properties": {}, "additionalProperties": false});
    let parts = json!({
        "views": [{"id": "map", "entry": "dist/view/map.html", "open": "dock"}],
        "actions": {"refresh": {"label": "Refresh", "args": args}},
        "skills": ["skills/grill/GRILL.md"],
        "hooks": [{"at": "hook:after:change.offered", "entry": "dist/hook/main.js"}],
    });
    read(&manifest(&asks, parts), "demo").unwrap_or_else(|w| panic!("refused: {w:?}"))
}

#[test]
fn an_ask_a_grants_line_takes_has_its_sentence_and_any_other_has_none() {
    let f = every_kind();
    for (word, start) in GRANTABLE {
        let a = ask(&f, word);
        assert!(a.grantable && !a.person_path, "{a:?}");
        assert!(a.does.is_some_and(|d| d.starts_with(start)), "{a:?}");
    }
    for word in ["every:1h", "keep"] {
        let a = ask(&f, word);
        assert!(!a.grantable && a.does.is_none(), "{a:?}");
    }
    let words = GRANTABLE.map(|(w, _)| w);
    let line = format!("{} {}", "a".repeat(40), words.join(" "));
    assert_eq!(tehas_plugin_manifest::grants(&line).unwrap().words, words);
}

#[test]
fn an_ask_on_a_persons_path_is_marked() {
    let words = [
        "hook:before:change.offered",
        "phase:review",
        "answer:plan",
        "product",
    ];
    let f = face(&words);
    let marked: Vec<bool> = words.iter().map(|w| ask(&f, w).person_path).collect();
    assert_eq!(marked, [true, true, true, false]);
}

/// All the words called grantable make one line the factory's own reader
/// takes: so of two token counts, which it refuses together, one is. A
/// count that is not keeps its sentence: the release grants the thing, at
/// another number.
#[test]
fn the_grants_line_of_every_grantable_ask_is_taken() {
    for (asks, takes) in [
        (
            vec!["product", "model:999999999", "model:images", "keep"],
            vec!["product", "model:999999999", "model:images"],
        ),
        (
            vec!["model:5", "model:6", "model:7", "product"],
            vec!["model:5", "product"],
        ),
        (
            vec!["model:0", "model:1000000000", "product"],
            vec!["product"],
        ),
        (vec!["model:0", "model:5"], vec!["model:5"]),
    ] {
        let f = face(&asks);
        let words: Vec<&str> = f
            .asks
            .iter()
            .filter(|a| a.grantable)
            .map(|a| a.word.as_str())
            .collect();
        assert_eq!(words, takes);
        let line = format!("{} {}", "a".repeat(40), words.join(" "));
        assert_eq!(tehas_plugin_manifest::grants(&line).unwrap().words, takes);
        for a in f.asks.iter().filter(|a| a.word != "keep") {
            assert!(a.does.is_some(), "{a:?}");
        }
    }
}

#[test]
fn a_warning_of_the_review_is_given() {
    let f = every_kind();
    assert_eq!(
        f.warnings,
        [tehas_plugin_manifest::review::VIEW_AND_PRODUCT]
    );
    assert!(face(&["product"]).warnings.is_empty());
}

#[test]
fn a_granted_word_not_asked_is_named_and_a_word_no_line_takes_is_refused() {
    let f = face(&["product", "model:2000000"]);
    assert_eq!(unasked(&f, &["product", "model:5"]), Ok(vec![]));
    assert_eq!(unasked(&f, &[]), Ok(vec![]));
    let two = unasked(&f, &["menu", "product", "skill:x"]).unwrap();
    assert_eq!(two, ["menu", "skill:x"]);
    assert_eq!(unasked(&f, &["needs:x"]), Ok(vec!["needs:x".to_string()]));
    for bad in [
        &["keep"][..],
        &["product menu"],
        &["product menu", "skill:x"],
        &[""],
        &["product", "product"],
        &["action:\u{1b}[2J\u{202e}"],
    ] {
        assert!(printable(&unasked(&f, bad).unwrap_err()), "{bad:?}");
    }
}

#[test]
fn an_unknown_field_ask_or_major_is_refused_with_its_place() {
    for (m, place) in [
        (manifest(&[], json!({"later": 1})), "later"),
        (manifest(&["later"], json!({})), "asks"),
        (manifest(&[], json!({"plugin": 3})), "plugin"),
    ] {
        let why = read(&m, "demo").unwrap_err();
        assert!(why.iter().any(|w| w.starts_with(place)), "{place}: {why:?}");
    }
}

/// Wherever a manifest puts a hostile text, what comes out shows it and has
/// an end.
#[test]
fn no_text_of_a_manifest_comes_out_raw() {
    let bad = format!("x\u{1b}[2J\u{202e}{}", "y".repeat(5000));
    let hostile = [
        manifest(&[&bad], json!({})),
        manifest(&[], json!({bad.as_str(): 1})),
        manifest(&[], json!({"name": bad})),
        manifest(&[], json!({"spec": bad})),
        manifest(&[], json!({"driver": bad})),
    ];
    for m in &hostile {
        for why in read(m, "demo").unwrap_err() {
            assert!(printable(&why) && why.chars().count() <= 401, "{why:?}");
        }
    }
    let c = changes(
        &manifest(&[], json!({})),
        &manifest(&[&bad], json!({bad.as_str(): 1})),
    )
    .unwrap();
    for text in [c.added, c.other].concat() {
        assert!(printable(&text), "{text:?}");
    }
}

#[test]
fn what_changed_is_the_asks_and_the_other_fields() {
    let old = manifest(&["product", "menu"], json!({"version": "1.0.0"}));
    let new = manifest(&["product", "model:5"], json!({"version": "1.1.0"}));
    let c = changes(&old, &new).unwrap();
    assert_eq!(c.added, ["model:5"]);
    assert_eq!(c.dropped, ["menu"]);
    assert_eq!(c.other, ["version changed"]);
    assert_eq!(changes(&old, &old).unwrap(), Default::default());
    assert!(changes(b"{", &new).is_err() && changes(&old, b"[]").is_err());
}

/// A changed ask is the word itself, however long, so a caller finds it
/// among the asks.
#[test]
fn a_long_ask_that_changed_keeps_its_exact_word() {
    let word = "clock:mon-fri@06:00,07:00,08:00,09:00,10:00,11:00,12:00";
    let (old, new) = (manifest(&[], json!({})), manifest(&[word], json!({})));
    assert_eq!(changes(&old, &new).unwrap().added, [word]);
    assert_eq!(ask(&read(&new, "demo").unwrap(), word).word, word);
}

#[test]
fn every_reader_of_bytes_has_the_factorys_limit() {
    let big = manifest(&[], json!({"label": "x".repeat(65536)}));
    let small = manifest(&[], json!({}));
    let whys = [
        name(&big).unwrap_err(),
        read(&big, "demo").unwrap_err().join(" "),
        changes(&small, &big).unwrap_err(),
        changes(&big, &small).unwrap_err(),
    ];
    assert!(
        whys.iter().all(|w| w.contains("over 65536 bytes")),
        "{whys:?}"
    );
}

/// The answer and the sentence come together, so they cannot disagree.
#[test]
fn a_tag_is_held_to_the_version_its_manifest_names() {
    for (tag, version, fit, said) in [
        ("v1.2.3", Some("1.2.3"), Fit::Same, vec![]),
        (
            "v1.2.3-rc.1",
            Some("1.2.3"),
            Fit::Numbers,
            vec!["v1.2.3-rc.1", "only the numbers"],
        ),
        (
            "v1.2.3",
            None,
            Fit::Unnamed,
            vec!["v1.2.3", "names no version"],
        ),
        (
            "v1.2.3",
            Some("1.2.4"),
            Fit::Differs,
            vec!["v1.2.3", "1.2.4", "must match", "new release"],
        ),
        (
            "v1.2.3-rc.1",
            Some("1.2.4"),
            Fit::Differs,
            vec!["v1.2.3-rc.1", "1.2.4"],
        ),
    ] {
        let got = version_fits(tag, version).unwrap();
        assert_eq!(got.fit, fit, "{tag} {version:?}");
        let says = got.says.unwrap_or_default();
        assert_eq!(says.is_empty(), said.is_empty(), "{says}");
        assert!(said.iter().all(|s| says.contains(s)), "{says}");
    }
    let hostile = version_fits("v1.2.3", Some("1\u{1b}\u{202e}")).unwrap();
    assert!(printable(&hostile.says.unwrap()));
}

#[test]
fn a_tag_that_is_no_version_is_an_error_of_its_own() {
    for tag in [
        "1.2.3",
        "v1.2",
        "v01.2.3",
        "main",
        "v1.2.3-",
        "v1.2.3-rc..1",
        "v1.2.3-01",
        "v1.2.3+b",
        "v1.2.3\u{202e}",
        "",
    ] {
        let why = version_fits(tag, Some("1.2.3")).unwrap_err();
        assert!(
            why.contains("expected v<major>") && printable(&why),
            "{why}"
        );
    }
    let long = |n: usize| format!("v1.2.3-{}", "a".repeat(n - 7));
    assert!(version_fits(&long(64), None).is_ok());
    assert!(version_fits(&long(65), None)
        .unwrap_err()
        .contains("over 64 bytes"));
}

/// A manifest that is no JSON is told with its place, and by `changes` with
/// which of the two it is.
#[test]
fn json_that_does_not_read_is_told_with_its_place() {
    let bad = b"{\"name\": \"de\nmo\"}";
    let good = manifest(&[], json!({}));
    let whys = [
        name(bad).unwrap_err(),
        read(bad, "demo").unwrap_err().join(" "),
        changes(bad, &good).unwrap_err(),
        changes(&good, bad).unwrap_err(),
    ];
    assert!(
        whys.iter().all(|w| w.contains("at line 2 column")),
        "{whys:?}"
    );
    assert!(whys[2].starts_with("the old manifest"), "{whys:?}");
    assert!(whys[3].starts_with("the new manifest"), "{whys:?}");
}

#[test]
fn a_fault_said_many_times_is_said_once_and_the_list_has_an_end() {
    let same = manifest(&[], json!({"asks": vec![0; 1000]}));
    let why = read(&same, "demo").unwrap_err();
    assert!(why.len() < 5, "{} lines", why.len());
    let asks: Vec<String> = (0..1000).map(|n| format!("later{n}")).collect();
    let many = manifest(&[], json!({"asks": asks}));
    let why = read(&many, "demo").unwrap_err();
    assert_eq!(why.len(), 65);
    assert!(why[64].contains("more"), "{}", why[64]);
    let twice = manifest(&["menu", "menu"], json!({}));
    let c = changes(&manifest(&[], json!({})), &twice).unwrap();
    assert_eq!(c.added, ["menu"]);
    let c = changes(&twice, &manifest(&[], json!({}))).unwrap();
    assert_eq!(c.dropped, ["menu"]);
}

#[test]
fn a_granted_word_too_long_for_a_line_is_told_with_the_reason() {
    for text in ["x".repeat(5000), "\u{1b}".repeat(100)] {
        let long = format!("action:{text}");
        let why = unasked(&face(&[]), &[&long]).unwrap_err();
        assert!(why.contains("too long") && why.len() < 400, "{why}");
    }
}
