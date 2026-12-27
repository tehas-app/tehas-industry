use super::*;

const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";
const REPO: &str = "https://example.org/acme/notes";

fn manifest(version: Option<&str>, asks: &str) -> Vec<u8> {
    let asks: Vec<String> = words(asks).iter().map(|a| format!("{a:?}")).collect();
    let version = version.map_or(String::new(), |v| format!(r#""version": "{v}", "#));
    format!(
        r#"{{"plugin": 2, "spec": "2.0.0-r8", "name": "notes", "label": "Notes", {version}"asks": [{}]}}"#,
        asks.join(", ")
    )
    .into_bytes()
}

/// Version 1.2.0 at `C1`, on for `acme-web`.
fn entry(grants: Option<&str>, ceiling: &str) -> Plugin {
    Plugin {
        name: "notes".to_owned(),
        repo: REPO.to_owned(),
        commit: C1.to_owned(),
        ceiling: ceiling.to_owned(),
        version: Some("1.2.0".to_owned()),
        grants: grants.map(str::to_owned),
        factories: vec!["acme-web".to_owned()],
    }
}

/// `entry` at `version` and `commit`, or a new one, on for two factories.
fn wanted(e: Option<&Plugin>, version: &str, commit: &str) -> Plugin {
    Plugin {
        commit: commit.to_owned(),
        version: Some(version.to_owned()),
        factories: vec!["acme-api".to_owned(), "acme-web".to_owned()],
        ..e.cloned().unwrap_or_else(|| entry(None, ""))
    }
}

fn new(asks: &str) -> Weighed {
    weigh(
        &wanted(None, "1.2.0", C1),
        None,
        None,
        &manifest(None, asks),
    )
    .unwrap()
}

fn enabled(e: &Plugin, asks: &str) -> Weighed {
    let want = wanted(Some(e), "1.2.0", C1);
    weigh(&want, Some(e), None, &manifest(None, asks)).unwrap()
}

fn to_version(e: &Plugin, version: &str, old: &str, new: &str) -> Weighed {
    let old = manifest(None, old);
    let want = wanted(Some(e), version, C2);
    weigh(&want, Some(e), Some(Ok(&old)), &manifest(None, new)).unwrap()
}

fn updated(e: &Plugin, old: &str, new: &str) -> Weighed {
    to_version(e, "1.3.0", old, new)
}

fn said(lines: &[String], what: &str) -> bool {
    lines.iter().any(|l| l.contains(what))
}

#[test]
fn a_new_plugin_shows_where_it_is_from_first_and_needs_a_person() {
    let w = new("product");
    assert_eq!(w.lines[0], format!("plugin notes from {REPO}"));
    assert_eq!(w.lines[1], format!("commit {C1}"));
    assert_eq!(w.lines[2], "version 1.2.0");
    assert!(said(&w.lines, "it asks for product: "), "{:#?}", w.lines);
    assert!(said(&w.lines, "it will be on for acme-api, acme-web"));
    assert_eq!(w.lines.last().unwrap(), "it calls itself \"Notes\"");
    assert_eq!(w.refused, Vec::<String>::new());
    assert_eq!(w.asks_a_person, ["it is a new plugin"]);
    assert_eq!(w.grants, "product");
}

#[test]
fn a_plugin_that_asks_for_nothing_says_so_and_has_empty_grants() {
    let w = new("");
    assert!(said(&w.lines, "it asks for nothing"));
    assert_eq!(w.grants, "");
    assert_eq!(w.refused, Vec::<String>::new());
}

/// The grants a person cut stay as they are for the factories that have
/// the plugin already.
#[test]
fn enable_leaves_the_grants_and_a_yes_by_commit_covers_them() {
    let w = enabled(
        &entry(Some("product model:1000000"), "product model:2000000"),
        "product model:2000000",
    );
    assert_eq!(w.grants, "product model:1000000");
    assert!(said(&w.lines, "it asks for model:2000000: "));
    assert!(said(&w.lines, "it gets model:1000000"));
    assert_eq!(w.refused, Vec::<String>::new());
    assert_eq!(w.asks_a_person, Vec::<String>::new());
}

/// The number that is written, though the plugin asks for less now.
#[test]
fn enable_shows_the_number_the_grants_have() {
    let grants = "product model:3000000";
    let w = enabled(&entry(Some(grants), grants), "product model:2000000");
    assert_eq!(w.grants, grants);
    assert!(said(&w.lines, "it gets model:3000000"), "{:#?}", w.lines);
    assert!(!said(&w.lines, "gives more"), "{:#?}", w.lines);
}

/// Also a word the manifest doesn't ask for: taking it out is no `enable`.
#[test]
fn enable_writes_the_grants_as_they_are() {
    let w = enabled(&entry(Some("product menu"), "product menu"), "product");
    assert_eq!(w.grants, "product menu");
    assert!(said(&w.lines, "granted and not asked for: menu"));
}

/// It was asked for before and left out, so nobody has said yes to it.
#[test]
fn an_ask_the_grants_lack_needs_a_person_though_it_is_not_new_in_the_manifest() {
    let e = entry(Some("product"), "product menu");
    let w = updated(&e, "product menu", "product menu");
    assert_eq!(w.asks_a_person.len(), 1, "{:#?}", w.asks_a_person);
    assert!(w.asks_a_person[0].starts_with("new: menu: "));
}

#[test]
fn enable_refuses_an_ask_the_grants_lack_and_names_update() {
    let w = enabled(&entry(Some("product"), "product menu"), "product menu");
    assert_eq!(w.refused.len(), 1, "{:#?}", w.refused);
    assert!(w.refused[0].starts_with("menu: "));
    assert!(w.refused[0].contains("industry plugin update"));
    // It gives nothing, so it gives no more.
    assert!(!said(&w.lines, "gives more"), "{:#?}", w.lines);
}

/// The version may be older than what the commit is, and nobody can tell.
#[test]
fn an_entry_with_no_version_is_updated_by_a_person() {
    let mut e = entry(Some("product"), "product");
    e.version = None;
    let w = updated(&e, "product", "product");
    assert_eq!(w.asks_a_person.len(), 1, "{:#?}", w.asks_a_person);
    assert!(w.asks_a_person[0].contains("no version"));
    assert!(said(&w.lines, "the settings have no version of it"));
}

#[test]
fn an_entry_nobody_granted_gets_its_grants_from_a_person() {
    let w = enabled(&entry(None, "product menu"), "product");
    assert_eq!(w.grants, "product");
    assert_eq!(w.refused, Vec::<String>::new());
    assert_eq!(
        w.asks_a_person,
        ["nobody has said yes to what it asks for yet"]
    );
}

#[test]
fn update_with_the_same_asks_is_covered_by_a_yes_by_commit() {
    let w = updated(&entry(Some("product"), "product"), "product", "product");
    assert_eq!(w.asks_a_person, Vec::<String>::new());
    assert!(!said(&w.lines, "more than"), "{:#?}", w.lines);
}

#[test]
fn update_shows_what_is_new_and_what_went_and_needs_a_person() {
    let w = updated(&entry(Some("product"), "product menu"), "product", "menu");
    assert!(
        said(&w.lines, "new in this version: menu"),
        "{:#?}",
        w.lines
    );
    assert!(said(&w.lines, "no longer asked for: product"));
    assert!(said(
        &w.lines,
        "this gives more than the settings have now: menu"
    ));
    assert!(said(&w.lines, "granted and not asked for: product"));
    assert_eq!(w.asks_a_person.len(), 1, "{:#?}", w.asks_a_person);
    assert!(w.asks_a_person[0].starts_with("new: menu: "));
    assert_eq!(w.grants, "menu");
}

/// A grant that gave nothing would come alive with nobody asked.
#[test]
fn an_ask_that_was_granted_before_it_was_asked_for_needs_a_person() {
    let w = updated(
        &entry(Some("product menu"), "product menu"),
        "product",
        "product menu",
    );
    assert!(
        w.asks_a_person[0].starts_with("new: menu: "),
        "{:#?}",
        w.asks_a_person
    );
}

#[test]
fn an_old_manifest_that_does_not_read_makes_every_ask_new() {
    let e = entry(Some("product"), "product");
    for before in [Err("the commit is gone".to_owned()), Ok(&b"{"[..])] {
        let want = wanted(Some(&e), "1.3.0", C2);
        let w = weigh(&want, Some(&e), Some(before), &manifest(None, "product")).unwrap();
        assert!(said(&w.lines, "every ask counts as new"), "{:#?}", w.lines);
        assert!(said(&w.asks_a_person, "every ask counts as new"));
        assert!(said(&w.asks_a_person, "new: product"));
    }
}

/// The number written is the lowest of the ask, the grant and the ceiling.
#[test]
fn a_count_of_tokens_is_never_raised() {
    for (had, ceiling, gets) in [
        (Some("model:1000000"), "model:3000000", "model:1000000"),
        (Some("model:3000000"), "model:3000000", "model:2000000"),
        (Some("product"), "product model:1500000", "model:1500000"),
        (None, "model:9000000", "model:2000000"),
    ] {
        let w = updated(&entry(had, ceiling), "model:2000000", "model:2000000");
        assert_eq!(w.grants, gets, "{had:?} under {ceiling}");
        // A lower number is not more.
        let more = had == Some("product");
        assert_eq!(said(&w.lines, "gives more"), more, "{:#?}", w.lines);
        assert_eq!(w.refused, Vec::<String>::new(), "{had:?} under {ceiling}");
    }
}

#[test]
fn an_ask_over_the_ceiling_is_refused_with_the_line_to_write() {
    for asks in ["product menu", "product model:1000000"] {
        let w = updated(&entry(Some("product"), "product"), "product", asks);
        let new = asks.strip_prefix("product ").unwrap();
        assert!(said(&w.lines, &format!("new in this version: {new}")));
        assert!(
            w.refused[0].starts_with(&format!("{new}: ")),
            "{:#?}",
            w.refused
        );
        assert!(w.refused[0].contains("over the plugin's ceiling"));
        assert!(w.refused[1].ends_with(&format!("ceiling = \"{asks}\"")));
    }
}

#[test]
fn an_ask_on_a_persons_path_or_not_grantable_is_refused() {
    // A wider ceiling would not help either of them, so none is named.
    let e = entry(Some("product"), "product");
    for (ask, why) in [
        ("hook:before:change.merge", "it needs a grant of its own"),
        ("keep", "can't grant it"),
    ] {
        for w in [new(ask), updated(&e, "product", ask)] {
            assert_eq!(w.refused.len(), 1, "{ask}: {:#?}", w.refused);
            assert!(
                w.refused[0].starts_with(ask) && w.refused[0].contains(why),
                "{:#?}",
                w.refused
            );
        }
    }
}

/// Going back may bring a mended fault with it.
#[test]
fn an_older_version_is_said_to_be_older_and_needs_a_person() {
    let e = entry(Some("product"), "product");
    for (version, older) in [
        ("1.1.9", true),
        ("1.2.0-rc.1", true),
        ("1.10.0", false),
        ("1.2.1-alpha.1", false),
    ] {
        let w = to_version(&e, version, "product", "product");
        assert_eq!(said(&w.lines, "is older than 1.2.0"), older, "{version}");
        assert_eq!(w.asks_a_person.len(), usize::from(older), "{version}");
    }
    for (a, b) in [
        ("1.0.0-alpha.2", "1.0.0-alpha.10"),
        ("1.0.0-alpha", "1.0.0-alpha.1"),
        ("1.0.0-1", "1.0.0-a"),
    ] {
        assert!(is_older(a, b) && !is_older(b, a), "{a} {b}");
    }
}

#[test]
fn a_version_that_is_not_the_tags_is_refused_with_nothing_shown() {
    let of = |version, named| {
        let want = wanted(None, version, C1);
        weigh(&want, None, None, &manifest(named, "product"))
    };
    let why = of("1.3.0", Some("1.2.0")).unwrap_err();
    assert!(
        why[0].contains("1.2.0") && why[0].contains("1.3.0"),
        "{why:?}"
    );
    // One that names none, and a pre-release, pass with a note.
    for (version, named) in [("1.3.0", None), ("1.3.0-rc.1", Some("1.3.0"))] {
        let w = of(version, named).unwrap();
        let fitted = face::version_fits(&format!("v{version}"), named).unwrap();
        assert!(
            w.lines.contains(&plain(&fitted.says.unwrap())),
            "{:#?}",
            w.lines
        );
    }
}

#[test]
fn another_plugins_manifest_is_refused() {
    let want = Plugin {
        name: "other".to_owned(),
        ..wanted(None, "1.2.0", C1)
    };
    assert!(weigh(&want, None, None, &manifest(None, "product")).is_err());
}

#[test]
fn text_is_printed_as_plain_characters_on_one_line() {
    assert_eq!(
        plain("a\u{1b}[2K\nb\u{202e}é"),
        "a\\u{1b}[2K\\u{a}b\\u{202e}\\u{e9}"
    );
}

/// Grants the reader can't sort are still shown, each word of them.
#[test]
fn grants_that_do_not_all_read_are_shown_whole() {
    let grants = "product no-such-word";
    let w = enabled(&entry(Some(grants), grants), "product");
    assert!(said(&w.lines, grants), "{:#?}", w.lines);
}

/// `manifest` with `origins`: an id, its address, and whether a credential
/// goes there.
fn going(origins: &[(&str, &str, bool)]) -> Vec<u8> {
    let all: Vec<String> = origins
        .iter()
        .map(|(id, url, credential)| {
            format!(
                r#""{id}": {{"url": "{url}", "credential": {credential}, "methods": ["GET"], "body": "none"}}"#
            )
        })
        .collect();
    let text = String::from_utf8(manifest(None, "product")).unwrap();
    let origins = format!(r#""origins": {{{}}}, "asks""#, all.join(", "));
    text.replace(r#""asks""#, &origins).into_bytes()
}

const API: &str = "https://api.example.com";
const FILES: &str = "https://files.example.com";

/// Each address stands once, with a credential where one of its names has it,
/// in words that do not say these are all the places it may reach (#3383).
#[test]
fn the_origins_a_manifest_declares_are_shown() {
    let both = going(&[
        ("api", API, false),
        ("files", FILES, false),
        ("own", API, true),
    ]);
    let w = weigh(&wanted(None, "1.2.0", C1), None, None, &both).unwrap();
    let shown: Vec<&String> = w.lines.iter().filter(|l| l.contains("origin")).collect();
    assert_eq!(
        shown,
        [
            "it declares the origin https://api.example.com, where a credential may go (api, own)",
            "it declares the origin https://files.example.com (files)",
        ]
    );
    assert!(said(&w.lines, "this command grants none of them"));
    assert!(w.refused.is_empty(), "{:#?}", w.refused);
    assert_eq!(w.grants, "product", "it is given nothing for them");
    assert!(!said(&new("product").lines, "origin"));
}

/// What an update changes of the origins, and which of it takes a person.
#[test]
fn an_update_shows_what_changed_of_the_origins() {
    let e = entry(Some("product"), "product");
    let to = |old: &[u8], new: &[u8]| {
        weigh(&wanted(Some(&e), "1.3.0", C2), Some(&e), Some(Ok(old)), new).unwrap()
    };
    let plain = going(&[("api", API, false)]);
    let signed = going(&[("api", API, true)]);
    let two = going(&[("api", API, false), ("files", FILES, false)]);
    let none = manifest(None, "product");

    let w = to(&plain, &two);
    let line = "new origin in this version: https://files.example.com";
    assert!(w.lines.iter().any(|l| l == line), "{:#?}", w.lines);
    assert_eq!(w.asks_a_person, [line]);

    let w = to(&plain, &signed);
    let line = "a credential may go there from this version on: https://api.example.com";
    assert!(w.lines.iter().any(|l| l == line), "{:#?}", w.lines);
    assert_eq!(w.asks_a_person, [line]);

    let w = to(&none, &signed);
    let line = "new origin in this version: https://api.example.com, where a credential may go";
    assert_eq!(w.asks_a_person, [line]);

    // Of the same addresses, how they are called is not shown, so a change
    // there takes a person too.
    let post = String::from_utf8(plain.clone())
        .unwrap()
        .replace("GET", "POST");
    let w = to(&plain, post.as_bytes());
    let line =
        "the manifest now says something else of the origin https://api.example.com, such as";
    assert!(said(&w.lines, line), "{:#?}", w.lines);
    assert!(said(&w.asks_a_person, line), "{:#?}", w.asks_a_person);

    // Both commits to compare are named, as the change itself is not shown.
    let look =
        "compare the manifest at the commit your settings have with the one at the commit above";
    assert!(w.asks_a_person[0].contains(look), "{:#?}", w.asks_a_person);
    // Of a key given twice the last one counts, as it does for the factory.
    let doubled = |last: &str| {
        String::from_utf8(plain.clone()).unwrap().replace(
            r#""methods": ["GET"]"#,
            &format!(r#""methods": ["PUT"], "methods": ["{last}"]"#),
        )
    };
    assert_eq!(to(&plain, doubled("GET").as_bytes()).asks_a_person, [""; 0]);
    let w = to(&plain, doubled("POST").as_bytes());
    assert!(said(&w.asks_a_person, line), "{:#?}", w.asks_a_person);

    // Nor does one that goes away hide it.
    let w = to(&two, post.as_bytes());
    assert!(said(&w.lines, "origins no longer declared: 1"));
    assert!(said(&w.asks_a_person, line), "{:#?}", w.asks_a_person);
    // Nor does a credential that is new there.
    let both = String::from_utf8(signed.clone())
        .unwrap()
        .replace("GET", "POST");
    let w = to(&plain, both.as_bytes());
    assert_eq!(w.asks_a_person.len(), 2, "{:#?}", w.asks_a_person);
    assert!(said(&w.asks_a_person, line), "{:#?}", w.asks_a_person);
    // Nor does another name of the address that a credential went to before.
    let text = |signed: &str| {
        let entry = |id: &str, terms: &str| {
            let signed = signed.contains(id);
            format!(r#""{id}": {{"url": "{API}", "credential": {signed}, {terms}}}"#)
        };
        let (get, post) = (
            r#""methods": ["GET"], "body": "none""#,
            r#""methods": ["GET", "POST"], "body": "none""#,
        );
        let origins = format!(
            r#""origins": {{{}, {}}}, "asks""#,
            entry("read", get),
            entry("send", post)
        );
        let text = String::from_utf8(manifest(None, "product")).unwrap();
        text.replace(r#""asks""#, &origins).into_bytes()
    };
    for now in ["send", "read send"] {
        let w = to(&text("read"), &text(now));
        assert!(said(&w.lines, line), "{now}: {:#?}", w.lines);
        assert!(
            said(&w.asks_a_person, line),
            "{now}: {:#?}",
            w.asks_a_person
        );
    }
    let w = to(&text("read send"), &text("read"));
    assert!(w.asks_a_person.is_empty(), "{:#?}", w.asks_a_person);
    // The same in another order, or under another name, is no more than before.
    let turned = String::from_utf8(text("read"))
        .unwrap()
        .replace(r#""GET", "POST""#, r#""POST", "GET""#)
        .replace(
            r#""methods": ["GET"], "body": "none""#,
            r#""body": "none", "methods": ["GET"]"#,
        );
    let w = to(&text("read"), turned.as_bytes());
    assert!(w.asks_a_person.is_empty(), "{:#?}", w.asks_a_person);
    let w = to(&plain, &going(&[("other", API, false)]));
    assert!(w.asks_a_person.is_empty(), "{:#?}", w.asks_a_person);

    // Less than before is said, and a yes by the commit covers it.
    for (old, new, line) in [
        (&two, &plain, "origins no longer declared: 1"),
        (
            &signed,
            &plain,
            "a credential no longer goes there: https://api.example.com",
        ),
    ] {
        let w = to(old, new);
        assert!(w.lines.iter().any(|l| l == line), "{:#?}", w.lines);
        assert!(w.asks_a_person.is_empty(), "{:#?}", w.asks_a_person);
    }
    for (old, new) in [(&two, &two), (&none, &none)] {
        let w = to(old, new);
        assert!(w.asks_a_person.is_empty(), "{:#?}", w.asks_a_person);
        assert!(!said(&w.lines, "new origin"), "{:#?}", w.lines);
    }

    // An old manifest that does not read vouches for none of them.
    for old in [&b"{"[..], &manifest(Some("no version"), "product")] {
        let w = to(old, &plain);
        let why = "whether its origins are new is not known";
        assert!(said(&w.lines, why), "{:#?}", w.lines);
        assert!(said(&w.asks_a_person, why), "{:#?}", w.asks_a_person);
    }
}

/// More than a person can read in one look is refused and not listed.
#[test]
fn a_manifest_with_too_many_origins_is_refused() {
    let many = |n: usize| {
        let all: Vec<(String, String)> = (0..n)
            .map(|i| (format!("o{i}"), format!("https://o{i}.example.com")))
            .collect();
        let all: Vec<(&str, &str, bool)> = all.iter().map(|(i, u)| (&**i, &**u, true)).collect();
        going(&all)
    };
    let w = weigh(&wanted(None, "1.2.0", C1), None, None, &many(24)).unwrap();
    assert!(w.refused.is_empty(), "{:#?}", w.refused);
    let why = "it declares 25 origins, and a person is shown 24 at most: no setting raises that, so ask who makes the plugin for a version that declares fewer";
    let w = weigh(&wanted(None, "1.2.0", C1), None, None, &many(25)).unwrap();
    assert_eq!(w.refused, [why]);
    assert!(!said(&w.lines, "https://o1."), "{:#?}", w.lines);
    let e = entry(Some("product"), "product");
    let old = manifest(None, "product");
    let want = wanted(Some(&e), "1.3.0", C2);
    let w = weigh(&want, Some(&e), Some(Ok(&old)), &many(25)).unwrap();
    assert_eq!(w.refused, [why]);
    assert!(!said(&w.lines, "https://o1."), "{:#?}", w.lines);
}

/// An adapter asks for nothing, so it is refused by what it is, new or in
/// place of a plugin.
#[test]
fn an_adapter_is_refused_with_where_it_comes_from() {
    let world = tehas_plugin_manifest::manifest::adapter_world("2.0.0");
    let adapter = format!(
        r#"{{"plugin": 2, "spec": "2.0.0-r8", "name": "notes", "label": "Notes",
            "kind": "adapter", "runtime": "component", "asks": [],
            "origins": {{"api": {{"url": "{API}", "credential": true, "methods": ["GET"], "body": "none"}}}},
            "adapter": {{"world": "{world}", "component": "dist/wasm/adapter.wasm",
                "realms": ["code-host"], "ports": ["status"], "credential": "github"}}}}"#
    )
    .into_bytes();
    let why = "it is an adapter, by which a factory reaches a code host or a tracker: \
               an adapter comes with a release of tehas or an entry of its own, not by this list";
    let w = weigh(&wanted(None, "1.2.0", C1), None, None, &adapter).unwrap();
    assert_eq!(w.refused, [why]);
    assert!(said(&w.lines, API), "{:#?}", w.lines);

    let e = entry(Some("product"), "product");
    let old = manifest(None, "product");
    let want = wanted(Some(&e), "1.3.0", C2);
    let w = weigh(&want, Some(&e), Some(Ok(&old)), &adapter).unwrap();
    assert_eq!(w.refused, [why]);
}
