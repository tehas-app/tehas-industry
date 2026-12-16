//! The reach laws, held on the fixture words: a depot, a root of yards
//! and sheds, and the one document it keeps. Two shapes of provider
//! words ride them, so no law rests on one supplier's spelling. Every
//! law is a table the host must refuse whole, or a request the host and
//! the gateway must judge alike.

use super::{
    AnswerIdentity, Answers, Asked, Authored, Chosen, Class, Exact, Fit, Headers, Persisted, Reach,
    Root, Search, Source, Var,
};
use std::collections::BTreeMap;

const REPO: &str = "acme/widgets";

fn text(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

fn root() -> Root {
    Root {
        origin: "depot".to_string(),
        path: "/v9/yards/{owner}/sheds/{name}".to_string(),
        barred: words(&["yards"]),
    }
}

fn search() -> Search {
    let mut order = BTreeMap::new();
    order.insert("order".to_string(), words(&["asc", "desc"]));
    order.insert(
        "sort".to_string(),
        words(&["created-asc", "updated-desc", "comments-desc"]),
    );
    Search {
        scope: "shed".to_string(),
        plain: words(&["is", "label", "in"]),
        dated: words(&["closed", "created", "updated"]),
        refused: words(&["org", "account"]),
        field: Some("seek".to_string()),
        argument: Some("query".to_string()),
        key: Some("q".to_string()),
        order: Some(order),
    }
}

/// The second shape of provider words: another origin's spelling of the
/// same rule, so a law proves the rule and not one fixture.
fn other_search() -> Search {
    let mut order = BTreeMap::new();
    order.insert("sort".to_string(), words(&["name-asc", "size-desc"]));
    Search {
        scope: "container".to_string(),
        plain: words(&["tag", "flag"]),
        dated: words(&["closed", "since"]),
        refused: words(&["org", "account"]),
        field: None,
        argument: None,
        key: None,
        order: Some(order),
    }
}

fn exact_search() -> Exact {
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/seek".to_string(),
        vars: BTreeMap::new(),
        keys: text(&[("q", "text(2000)"), ("sort", "text(16)")]),
        body: None,
        credential: Class::Person,
        search: Some(true),
        methods: words(&["depot.seek"]),
    }
}

fn exact_marks() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert(
        "owner".to_string(),
        Var {
            ty: "word".to_string(),
            source: Source::Instance,
        },
    );
    vars.insert(
        "name".to_string(),
        Var {
            ty: "word".to_string(),
            source: Source::Instance,
        },
    );
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/yards/{owner}/sheds/{name}/marks".to_string(),
        vars,
        keys: text(&[("state", "word")]),
        body: None,
        credential: Class::Factory,
        search: None,
        methods: words(&["depot.marks"]),
    }
}

fn answers() -> Answers {
    let mut roots = BTreeMap::new();
    roots.insert("note".to_string(), super::AnswerRoot::Own);
    roots.insert("found".to_string(), super::AnswerRoot::Found);
    roots.insert("me".to_string(), super::AnswerRoot::This);
    roots.insert("ids".to_string(), super::AnswerRoot::Ids);
    Answers {
        data: "note".to_string(),
        roots,
        identity: AnswerIdentity {
            at: words(&["at"]),
            number: "no".to_string(),
            name: "who".to_string(),
        },
        references: words(&["ref"]),
        accounts: words(&["account"]),
        account_keys: words(&["accountId"]),
        self_keys: words(&["mine"]),
        stub_keys: words(&["stub"]),
        bare_keys: words(&["bare"]),
        connection: words(&["page"]),
        items: "nodes".to_string(),
        linked: words(&["links"]),
        cut: Some("cursor".to_string()),
    }
}

fn reach() -> Reach {
    Reach {
        roots: vec![root()],
        locators: vec![],
        exact: vec![exact_search(), exact_marks()],
        chosen: vec![Chosen {
            method: "POST".to_string(),
            path: "/v9/comment".to_string(),
        }],
        persisted: Some(Persisted {
            origin: "depot".to_string(),
            path: "/v9/ask".to_string(),
        }),
        search: Some(search()),
        authored: Some(Authored {
            path: "/v9/note/self".to_string(),
            write: "PUT".to_string(),
            id: words(&["path"]),
            author: words(&["by"]),
            kind: Some(words(&["kind"])),
            own: Some("ours".to_string()),
        }),
        answers: Some(answers()),
        headers: Headers {
            send: Some(words(&["accept"])),
            read: Some(words(&["x-total"])),
            request_id: Some("request_id".to_string()),
        },
    }
}

#[test]
fn the_fixture_reach_keeps_every_law() {
    reach().check().expect("the fixture reach");
}

#[test]
fn a_root_that_does_not_name_the_repository_is_refused() {
    let mut r = reach();
    r.roots[0].path = "/v9/yards/{owner}".to_string();
    assert!(r.check().is_err(), "the name is no segment");
    r.roots[0].path = "/v9/yards/{name}".to_string();
    assert!(r.check().is_err(), "the owner is no segment");
    r.roots[0].path = "/{owner}/yards/{name}".to_string();
    assert!(r.check().is_err(), "a variable does not open a root");
    r.roots[0].path = "/v9/yards/{repo}".to_string();
    assert_eq!(r.check(), Ok(()), "the repository alone names both");
}

#[test]
fn a_barred_word_or_an_escape_past_the_root_is_refused() {
    let mut r = reach();
    r.exact[1].path = "/v9/yards/{owner}/sheds/{name}/yards".to_string();
    assert!(r.check().is_err(), "a barred word walks past the root");
    r = reach();
    r.exact[1].path = "/v9/yards/{owner}/sheds/{name}/v9".to_string();
    assert!(
        r.check().is_err(),
        "the root's first word walks back past it"
    );
    let mut r = reach();
    r.exact[0].path = "/v9/see%6b".to_string();
    assert!(r.check().is_err(), "an escape is no path");

    // And the gateway keeps the same rule on the request itself.
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/yards",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "a barred word is no shed's name"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/ask;x",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "a semicolon is refused"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/ask%3bx",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "a semicolon is refused in an escape too"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/%2525ask",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "a twice-escaped sign is refused"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/other/../ask",
        query: None,
    };
    assert!(
        reach()
            .filled(REPO, Class::Factory, &asked)
            .contains(&Fit::Persisted),
        "a dot segment is taken at its word"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/../etc",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "no path goes above the top"
    );
}

#[test]
fn the_scope_word_is_in_no_other_list() {
    let mut r = reach();
    r.locators = words(&["shed"]);
    assert!(r.check().is_err(), "the scope is no locator");
    let mut r = reach();
    r.exact[1]
        .keys
        .insert("shed".to_string(), "word".to_string());
    assert!(r.check().is_err(), "the scope is no row's key");
    let mut r = reach();
    r.roots[0].barred = words(&["yards", "shed"]);
    assert!(r.check().is_err(), "the scope is no barred word");
    assert_eq!(reach().check(), Ok(()));
}

#[test]
fn a_persisted_reach_without_answers_is_refused() {
    let mut r = reach();
    r.answers = None;
    assert!(r.check().is_err(), "a kept document must say how it reads");
    let mut r = reach();
    r.persisted = None;
    r.answers = None;
    assert_eq!(r.check(), Ok(()), "without a document the answers may rest");
}

#[test]
fn an_exact_row_holds_no_free_text() {
    let mut r = reach();
    r.exact[1]
        .keys
        .insert("note".to_string(), "text(100)".to_string());
    assert!(r.check().is_err(), "a row that is no search takes no text");
    let mut r = reach();
    r.exact[0].search = None;
    assert!(
        r.check().is_err(),
        "a row carrying the search key must say it is the search"
    );
    let mut r = reach();
    r.exact[1].vars.insert(
        "title".to_string(),
        Var {
            ty: "text(50)".to_string(),
            source: Source::Argument,
        },
    );
    r.exact[1].path = "/v9/yards/{owner}/sheds/{name}/marks/{title}".to_string();
    assert!(r.check().is_err(), "free text fills no segment");
    let mut r = reach();
    r.exact[1].path = "/v9/yards/{owner}/sheds/text".to_string();
    assert!(r.check().is_err(), "no segment is spelt text");
    let mut r = reach();
    r.exact[1]
        .keys
        .insert("state".to_string(), "word(8)".to_string());
    assert_eq!(r.check(), Ok(()), "a bounded word is no free text");
}

#[test]
fn a_search_word_that_begins_as_a_locator_is_refused() {
    for word in [
        "user",
        "username",
        "repo",
        "repos",
        "org",
        "accounting",
        "owner",
    ] {
        let mut r = reach();
        r.search.as_mut().unwrap().plain.push(word.to_string());
        assert!(
            r.check().is_err(),
            "the plain word {word} begins as a locator"
        );
        let mut r = reach();
        r.search.as_mut().unwrap().dated.push(word.to_string());
        assert!(
            r.check().is_err(),
            "the dated word {word} begins as a locator"
        );
    }
}

#[test]
fn two_rows_of_one_path_class_and_method_are_refused() {
    let mut r = reach();
    r.exact.push(exact_search());
    assert!(r.check().is_err(), "one route is one row");
    let mut r = reach();
    let mut other = exact_search();
    other.method = "POST".to_string();
    r.exact.push(other);
    assert_eq!(r.check(), Ok(()), "another method is another route");
}

#[test]
fn a_search_names_our_repository_once() {
    let s = search();
    for good in [
        "shed:acme/widgets",
        "shed:Acme/Widgets is:open",
        "is:open shed:acme/widgets",
        "label:\"a\",\"b c\" shed:acme/widgets",
        "sort:updated-desc shed:acme/widgets",
        "closed:>=2026-12-01T00:00:00Z shed:acme/widgets",
        "in:title \"shed:evil/secrets\" shed:acme/widgets",
    ] {
        assert!(s.one_repository(good, REPO), "{good}");
    }
    for bad in [
        "shed:evil/secrets is:open",
        "shed:acme/widgets shed:other/thing",
        "shed:acme/widgets shed:ACME/WIDGETS",
        "is:open",
        "widgets",
        "shed:acme/widgets org:evil/x",
        "shed:acme/widgets OR widgets",
        "-shed:evil/y",
        "shed:acme/widgets|evil",
        "%20shed:acme/widgets",
        "shed:acme/widgets is:",
        "shed:acme/x/y",
        "shed:acme/widgets account:evil",
        "shed:acme/widgets \"unbalanced",
        "shed:acme/widgets tag:v1",
    ] {
        assert!(!s.one_repository(bad, REPO), "{bad}");
    }
    // The second shape of provider words, held to the same rule.
    let s = other_search();
    for good in [
        "container:depot/tools",
        "container:Depot/Tools tag:v1",
        "sort:name-asc since:>=2026-01-01 container:depot/tools",
    ] {
        assert!(s.one_repository(good, "depot/tools"), "{good}");
    }
    for bad in [
        "container:depot/tools container:depot/tools",
        "container:depot/tools org:evil/x",
        "container:depot/tools flag:>x",
        "container:depot/toolss",
        "tag:v1",
    ] {
        assert!(!s.one_repository(bad, "depot/tools"), "{bad}");
    }
}

#[test]
fn a_search_text_names_only_its_variables() {
    let s = search();
    assert_eq!(
        s.searched("query { seek(query: $term) { nodes { id } } }"),
        Some(vec!["term".to_string()])
    );
    // A second argument of the field is none of the rule's business.
    assert_eq!(
        s.searched("query { seek(query: $a, first: 10) { nodes { id } } }"),
        Some(vec!["a".to_string()])
    );
    for bad in [
        "query { seek(query: $a) { n } } # a note",
        "query ($a: String = \"x\") { seek(query: $a) { n } }",
        "query { seek(query: \"shed:acme/widgets\") { n } }",
        "query { seek(query: $a, query: $b) { n } }",
        "query { seek(query: $) { n } }",
        "query { seek(query: $a { n }",
    ] {
        assert_eq!(s.searched(bad), None, "{bad}");
    }
}

#[test]
fn the_host_and_the_gateway_admit_the_same() {
    let r = reach();
    let cases: Vec<Asked<'static>> = vec![
        Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/seek",
            query: Some("q=hello&sort=updated-desc"),
        },
        Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/ask",
            query: None,
        },
        Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/yards/acme/sheds/widgets",
            query: None,
        },
        Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/yards/acme/sheds/widgets/marks",
            query: None,
        },
        Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/nowhere",
            query: None,
        },
        Asked {
            origin: "depot",
            method: "POST",
            path: "/v9/ask",
            query: None,
        },
    ];
    for asked in cases {
        let told = r.template(asked.origin, asked.method, asked.path);
        for class in [Class::Factory, Class::Person, Class::None] {
            let fits = r.filled(REPO, class, &asked);
            match &told {
                Err(_) => assert!(
                    fits.is_empty(),
                    "{} {} fits for {}: {fits:?}",
                    asked.method,
                    asked.path,
                    class_word(class)
                ),
                Ok(Fit::Exact(row)) => {
                    assert_eq!(
                        !fits.is_empty(),
                        row.credential == class,
                        "{} {} for {}",
                        asked.method,
                        asked.path,
                        class_word(class)
                    );
                    if row.credential == class {
                        assert!(
                            fits.contains(&Fit::Exact(row)),
                            "{} {} admits its row",
                            asked.method,
                            asked.path
                        );
                    }
                }
                Ok(want) => {
                    assert!(
                        fits.contains(want),
                        "{} {} admits {} for {}: {fits:?}",
                        asked.method,
                        asked.path,
                        class_word(class),
                        kind_of(want)
                    );
                }
            }
        }
    }
}

fn class_word(c: Class) -> &'static str {
    match c {
        Class::Factory => "factory",
        Class::Person => "person",
        Class::None => "none",
    }
}

fn kind_of(f: &Fit<'_>) -> &'static str {
    match f {
        Fit::Root => "the root",
        Fit::Persisted => "the document",
        Fit::Exact(_) => "a row",
    }
}

#[test]
fn the_gateway_binds_the_root_to_the_instance() {
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/other/sheds/widgets",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "another owner's sheds are no fit"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/other",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "another shed is no fit"
    );
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/ACME/sheds/WIDGETS",
        query: None,
    };
    assert!(
        reach()
            .filled(REPO, Class::Factory, &asked)
            .contains(&Fit::Root),
        "the instance's own, in any case, is a fit"
    );
}

#[test]
fn a_key_that_names_a_repository_or_an_account_is_no_fit() {
    let r = reach();
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/widgets",
        query: Some("repo=evil/x"),
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a repo key names a repository"
    );
    let asked = Asked {
        query: Some("owner=evil&label=bug"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "an owner key names an account, whatever rides beside it"
    );
    let asked = Asked {
        query: Some("%6fwner=evil"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "an owner spelled in codes names an account too"
    );
    let asked = Asked {
        query: Some("state=open;owner=evil"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a semicolon hiding an owner in a query is refused as it is in a path"
    );
    let asked = Asked {
        query: Some("state=open%3bowner=evil"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a semicolon spelled in codes is refused as it is in a path"
    );
    let asked = Asked {
        query: Some("repository=evil/x"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a word beginning as a locator names a repository"
    );
    let asked = Asked {
        query: Some("accountName=evil"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "an account key names an account"
    );
    let asked = Asked {
        query: Some("state=open&label=bug"),
        ..asked
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "plain keys ride the root"
    );
    let asked = Asked {
        query: Some("name=the-label"),
        ..asked
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a name past a root that names both words is the label's"
    );
    let asked = Asked {
        query: Some("name_it=x"),
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a name bound up with more is no label's"
    );
    // The row takes its named keys alone.
    let asked = Asked {
        path: "/v9/seek",
        origin: "depot",
        method: "GET",
        query: Some("q=hello&evil=1"),
    };
    assert!(
        r.filled(REPO, Class::Person, &asked).is_empty(),
        "a key of no row leaves the row out"
    );
    let asked = Asked {
        path: "/v9/yards/acme/sheds/widgets/marks",
        origin: "depot",
        method: "GET",
        query: Some("state=open"),
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked)
            .iter()
            .any(|f| matches!(f, Fit::Exact(_))),
        "a key the row names is taken"
    );
    // A locator the reach names beside the words it always holds.
    let mut r = reach();
    r.locators = vec!["folder".to_string()];
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/widgets",
        query: Some("my_folder=evil"),
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a word the reach names beside them is held too"
    );
}
