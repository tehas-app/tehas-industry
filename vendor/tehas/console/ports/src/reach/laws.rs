//! The reach laws, held on the fixture words: a depot, a root of yards
//! and sheds, and the one document it keeps. Two shapes of provider
//! words ride them, so no law rests on one supplier's spelling. Every
//! law is a table the host must refuse whole, or a request the host and
//! the gateway must judge alike.

use super::{
    Answer, AnswerIdentity, Answers, AppSpec, Asked, Authored, Carrier, Chosen, Class, Exact, Fit,
    Form, Headers, Member, Page, Pages, Persisted, Reach, Root, Search, Shape, Source,
    StandingLevel, Var,
};
use std::collections::BTreeMap;

const REPO: &str = "acme/widgets";

pub(super) fn text(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub(super) fn words(list: &[&str]) -> Vec<String> {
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
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

fn exact_marks() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert(
        "owner".to_string(),
        Var {
            ty: "word".to_string(),
            source: Source::Instance,
            after: None,
        },
    );
    vars.insert(
        "name".to_string(),
        Var {
            ty: "word".to_string(),
            source: Source::Instance,
            after: None,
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
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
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

pub(super) fn reach() -> Reach {
    Reach {
        roots: vec![root()],
        locators: vec![],
        exact: vec![exact_search(), exact_marks()],
        chosen: vec![Chosen {
            method: "POST".to_string(),
            path: "/v9/comment".to_string(),
            carried: None,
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

// The credential fixture: the mint pair of DS1 3.2, the person's row,
// the sign-in's exchange, and the wizard's pages beside them.

pub(super) fn word_member(list: &[&str]) -> Vec<Member> {
    list.iter().map(|w| Member::Word(w.to_string())).collect()
}

pub(super) fn takes(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<Member>> {
    pairs
        .iter()
        .map(|(w, p)| (w.to_string(), word_member(p)))
        .collect()
}

pub(super) fn shape_map(pairs: &[(&str, &str)]) -> Shape {
    Shape::Map(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), Shape::Text(v.to_string())))
            .collect(),
    )
}

pub(super) fn app_spec() -> AppSpec {
    AppSpec {
        assertion: "jwt-rs256".to_string(),
        levels: words(&["read", "write", "admin"]),
        beside: text(&[("metadata", "read")]),
    }
}

pub(super) fn mint_grants() -> BTreeMap<String, BTreeMap<String, String>> {
    let mut g = BTreeMap::new();
    g.insert(
        "full".to_string(),
        text(&[
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("packages", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ]),
    );
    g.insert(
        "session".to_string(),
        text(&[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
            ("metadata", "read"),
        ]),
    );
    g.insert("read".to_string(), text(&[("contents", "read")]));
    g.insert(
        "files".to_string(),
        text(&[("contents", "read"), ("metadata", "read")]),
    );
    g
}

pub(super) fn mint_needs() -> BTreeMap<String, String> {
    text(&[
        ("contents", "write"),
        ("issues", "write"),
        ("pull_requests", "write"),
    ])
}

pub(super) fn var(ty: &str, source: Source) -> Var {
    Var {
        ty: ty.to_string(),
        source,
        after: None,
    }
}

fn inst_vars() -> BTreeMap<String, Var> {
    let mut vars = BTreeMap::new();
    vars.insert("owner".to_string(), var("word", Source::Instance));
    vars.insert("name".to_string(), var("word", Source::Instance));
    vars
}

/// The row that reads the grant: the repository's installation, of
/// credential app, its path naming the instance.
pub(super) fn installation_row() -> Exact {
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/yards/{owner}/sheds/{name}/installation".to_string(),
        vars: inst_vars(),
        keys: text(&[]),
        body: None,
        credential: Class::App,
        search: None,
        methods: words(&["credentials.mint"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("granted", &["permissions"]),
                ("grant", &["id"]),
                ("account-id", &["account", "id"]),
                ("account-login", &["account", "login"]),
            ]),
            equal: text(&[]),
            standings: BTreeMap::new(),
            show: None,
        }),
        app: Some(app_spec()),
        grants: Some(mint_grants()),
        needs: Some(mint_needs()),
        pages: Some(entry_pages()),
        form: Some(entry_form()),
    }
}

/// The App's installed list, as the shipped entry words it: no answer
/// part at all, so the row takes nothing, and the code host answers it
/// with a list, not an object (tehas-app/tehas-factory#5533).
pub(super) fn listings_row() -> Exact {
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/installations".to_string(),
        vars: BTreeMap::new(),
        keys: text(&[]),
        body: None,
        credential: Class::App,
        search: None,
        methods: words(&["credentials.app"]),
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The row that mints: it takes the token and proves it against the
/// list that was sent, and its project through the one element of the
/// list the site answers by. The body names the project by its name
/// alone, the one word the address reads beside the ids.
pub(super) fn token_row() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert("grant".to_string(), var("number", Source::Taken));
    vars.insert("name".to_string(), var("text(100)", Source::Instance));
    Exact {
        origin: "depot".to_string(),
        method: "POST".to_string(),
        path: "/v9/installations/{grant}/access_tokens".to_string(),
        vars,
        keys: text(&[]),
        body: Some(Shape::Map(
            [
                (
                    "permissions".to_string(),
                    Shape::Text("{scope}".to_string()),
                ),
                (
                    "repositories".to_string(),
                    Shape::List(vec![Shape::Text("{name}".to_string())]),
                ),
            ]
            .into_iter()
            .collect(),
        )),
        credential: Class::App,
        search: None,
        methods: words(&["credentials.mint"]),
        at: None,
        answer: Some(Answer {
            take: {
                let mut take = takes(&[
                    ("token", &["token"]),
                    ("permissions", &["permissions"]),
                    ("until", &["expires_at"]),
                ]);
                take.insert(
                    "project".to_string(),
                    vec![
                        Member::Word("repositories".to_string()),
                        Member::Zero(0),
                        Member::Word("full_name".to_string()),
                    ],
                );
                take.insert(
                    "project-id".to_string(),
                    vec![
                        Member::Word("repositories".to_string()),
                        Member::Zero(0),
                        Member::Word("id".to_string()),
                    ],
                );
                take
            },
            equal: text(&[("repository_selection", "selected")]),
            standings: BTreeMap::new(),
            show: Some(words(&["expires_at"])),
        }),
        app: Some(app_spec()),
        grants: Some(mint_grants()),
        needs: Some(mint_needs()),
        pages: None,
        form: None,
    }
}

/// The person's own row: it reads the account, and takes no secret, so
/// it names no show.
pub(super) fn person_row() -> Exact {
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/user".to_string(),
        vars: BTreeMap::new(),
        keys: text(&[]),
        body: None,
        credential: Class::Person,
        search: None,
        methods: words(&["credentials.whoami"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("login", &["login"]),
                ("account-id", &["id"]),
                ("account-login", &["login"]),
            ]),
            equal: text(&[]),
            standings: BTreeMap::new(),
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The sign-in's exchange: the holder's client goes into the body of
/// this write alone (H19).
pub(super) fn exchange_row() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert("client-id".to_string(), var("client", Source::Holder));
    vars.insert("client-secret".to_string(), var("client", Source::Holder));
    vars.insert("code".to_string(), var("code", Source::Argument));
    vars.insert("back".to_string(), var("link", Source::Argument));
    Exact {
        origin: "depot".to_string(),
        method: "POST".to_string(),
        path: "/v9/login/oauth/access_token".to_string(),
        vars,
        keys: text(&[]),
        body: Some(shape_map(&[
            ("client_id", "{client-id}"),
            ("client_secret", "{client-secret}"),
            ("code", "{code}"),
            ("redirect_uri", "{back}"),
        ])),
        credential: Class::None,
        search: None,
        methods: words(&["credentials.exchange"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("token", &["access_token"]),
                ("account-id", &["account", "id"]),
                ("account-login", &["account", "login"]),
            ]),
            equal: text(&[]),
            standings: BTreeMap::new(),
            show: Some(words(&["scope"])),
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The row that turns a setup code into a person's credential: its
/// path holds the code, so the record is the template alone (3.6).
pub(super) fn conversion_row() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert("code".to_string(), var("code", Source::Argument));
    Exact {
        origin: "depot".to_string(),
        method: "POST".to_string(),
        path: "/v9/setups/{code}/conversion".to_string(),
        vars,
        keys: text(&[]),
        body: None,
        credential: Class::None,
        search: None,
        methods: words(&["credentials.convert"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("token", &["token"]),
                ("account-id", &["account", "id"]),
                ("account-login", &["account", "login"]),
            ]),
            equal: text(&[]),
            standings: BTreeMap::new(),
            show: Some(words(&["account-login"])),
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// H15's one exception: a row of `identity.standing`, of credential
/// factory, that method alone.
fn standing_row(path: &str) -> Exact {
    let mut standings = BTreeMap::new();
    standings.insert("member".to_string(), StandingLevel::Read);
    standings.insert("admin".to_string(), StandingLevel::Admin);
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: path.to_string(),
        vars: BTreeMap::new(),
        keys: text(&[]),
        body: None,
        credential: Class::Factory,
        search: None,
        methods: words(&["identity.standing"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("login", &["login"]),
                ("level", &["role"]),
                ("account-id", &["id"]),
                ("account-login", &["login"]),
            ]),
            equal: text(&[]),
            standings,
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The standing read's first row: the account by the id the host asked,
/// from which the host takes the login and the id it answered (DS7 3.4).
/// The asked id rides the call as the host's own word, so the component
/// neither names it nor answers for it.
pub(super) fn standing_account_row() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert("id".to_string(), var("bigid", Source::Argument));
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/users/{id}".to_string(),
        vars,
        keys: text(&[]),
        body: None,
        credential: Class::Factory,
        search: None,
        methods: words(&["identity.standing"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[("account-id", &["id"]), ("account-login", &["login"])]),
            equal: text(&[]),
            standings: BTreeMap::new(),
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The standing read's second row: the permission of the login the
/// first row took, on the call's project, from which the host takes the
/// level, the account's id, and the login the answer wears: the id and
/// the login must be the ones the first row read, or the rows answer
/// apart and the call is refused. The row's closed table turns that
/// level alone, and a named word outside it reads at the most (DS7 3.4).
pub(super) fn standing_permission_row() -> Exact {
    let mut vars = BTreeMap::new();
    vars.insert("owner".to_string(), var("word", Source::Instance));
    vars.insert("name".to_string(), var("word", Source::Instance));
    vars.insert("account-login".to_string(), var("login", Source::Taken));
    let mut standings = BTreeMap::new();
    standings.insert("member".to_string(), StandingLevel::Read);
    standings.insert("admin".to_string(), StandingLevel::Admin);
    Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/yards/{owner}/sheds/{name}/permissions/{account-login}".to_string(),
        vars,
        keys: text(&[]),
        body: None,
        credential: Class::Factory,
        search: None,
        methods: words(&["identity.standing"]),
        at: None,
        answer: Some(Answer {
            take: takes(&[
                ("level", &["role"]),
                ("account-id", &["user", "id"]),
                ("account-login", &["user", "login"]),
            ]),
            equal: text(&[]),
            standings,
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

fn entry_pages() -> Pages {
    Pages {
        sign_in: Some(Page {
            origin: "depot.test".to_string(),
            path: "/login/oauth/authorize".to_string(),
            query: text(&[
                ("client_id", "{client-id}"),
                ("redirect_uri", "{back}"),
                ("state", "{state}"),
                ("allow_signup", "false"),
            ]),
        }),
        new_app: Some(Page {
            origin: "depot.test".to_string(),
            path: "/settings/apps/new".to_string(),
            query: BTreeMap::new(),
        }),
        new_app_group: Some(Page {
            origin: "depot.test".to_string(),
            path: "/organizations/{owner}/settings/apps/new".to_string(),
            query: BTreeMap::new(),
        }),
        install: Some(Page {
            origin: "depot.test".to_string(),
            path: "/apps/{login}/installations/new".to_string(),
            query: BTreeMap::new(),
        }),
        app: Some(Page {
            origin: "depot.test".to_string(),
            path: "/settings/apps/tehas".to_string(),
            query: BTreeMap::new(),
        }),
        app_group: Some(Page {
            origin: "depot.test".to_string(),
            path: "/organizations/{owner}/settings/apps/tehas".to_string(),
            query: BTreeMap::new(),
        }),
        home: Some(Page {
            origin: "depot.test".to_string(),
            path: "/".to_string(),
            query: BTreeMap::new(),
        }),
    }
}

fn entry_form() -> Form {
    Form {
        field: "config".to_string(),
        state: "state".to_string(),
        body: shape_map(&[("name", "tehas"), ("permissions", "{scope}")]),
    }
}

/// The reach with the credential rows: the pair that mints, the
/// person's row, the exchange and the conversion.
fn credential_rows() -> Reach {
    let mut r = reach();
    r.exact.push(installation_row()); // 2
    r.exact.push(token_row()); // 3
    r.exact.push(person_row()); // 4
    r.exact.push(exchange_row()); // 5
    r.exact.push(conversion_row()); // 6
    r
}

#[test]
fn the_credential_fixture_keeps_every_law() {
    credential_rows().check().expect("the credential reach");
}

#[test]
fn a_h15_row_of_taken_credential_is_in_credentials_methods_alone() {
    // A row that takes from the call is a credential row, whatever it
    // is otherwise called: its methods must be the credential ports'.
    let mut r = credential_rows();
    r.exact[3].credential = Class::Taken;
    r.exact[3].methods = words(&["depot.seek"]);
    assert!(
        r.check().is_err(),
        "a row of taken credential answers no depot port (H15)"
    );
    let mut r = credential_rows();
    r.exact[3].methods = words(&["credentials.mint", "depot.seek"]);
    assert!(
        r.check().is_err(),
        "one plain method among the credentials is refused (H15)"
    );
    // A variable taken from an earlier answer makes the row one too.
    let mut r = credential_rows();
    r.exact[1]
        .vars
        .insert("token_of".to_string(), var("word", Source::Taken));
    assert!(
        r.check().is_err(),
        "a depot row holds no taken variable (H15)"
    );
    // And no other row answers a credential port.
    let mut r = credential_rows();
    r.exact[1].methods.push("credentials.whoami".to_string());
    assert!(
        r.check().is_err(),
        "a row of no credential answers none (H15)"
    );
    // A credential row holds no adapter variable.
    let mut r = credential_rows();
    r.exact[2]
        .vars
        .insert("flavour".to_string(), var("word", Source::Adapter));
    assert!(
        r.check().is_err(),
        "the adapter names no part of a credential row (H15)"
    );
    // The two rows of identity.standing are the one exception: of
    // credential factory, that method alone, taking its words.
    let mut r = credential_rows();
    r.exact.push(standing_row("/v9/whoami"));
    assert_eq!(r.check(), Ok(()), "the standing rows are H15's exception");
    let mut r = credential_rows();
    let mut row = standing_row("/v9/whoami");
    row.methods = words(&["identity.standing", "depot.marks"]);
    r.exact.push(row);
    assert!(
        r.check().is_err(),
        "a standing row answers its method alone (H15)"
    );
    let mut r = credential_rows();
    let mut row = standing_row("/v9/whoami");
    row.credential = Class::App;
    r.exact.push(row);
    assert!(
        r.check().is_err(),
        "a standing row is of credential factory (H15)"
    );
}

#[test]
fn a_h16_row_that_takes_a_secret_names_what_is_shown() {
    // The token is a secret: without a show the row is refused.
    let mut r = credential_rows();
    r.exact[3].answer.as_mut().unwrap().show = None;
    assert!(
        r.check().is_err(),
        "a row that takes a token names no show (H16)"
    );
    // No shown word is the first member of a taken secret.
    let mut r = credential_rows();
    r.exact[3].answer.as_mut().unwrap().show = Some(words(&["token"]));
    assert!(
        r.check().is_err(),
        "the secret's own member is shown to the component (H16)"
    );
    // An answer without a secret may leave show out: the person's row
    // reads its account and shows nothing named.
    let r = credential_rows();
    assert!(r.exact[4].answer.as_ref().unwrap().show.is_none());
    assert_eq!(r.check(), Ok(()), "no secret, no show to name (H16)");
}

#[test]
fn a_h17_token_row_takes_the_project_the_permissions_and_an_end() {
    for word in ["project", "project-id", "permissions"] {
        let mut r = credential_rows();
        r.exact[3].answer.as_mut().unwrap().take.remove(word);
        assert!(
            r.check().is_err(),
            "a token row takes a token and not {word} (H17)"
        );
    }
    let mut r = credential_rows();
    r.exact[3].answer.as_mut().unwrap().take.remove("until");
    assert!(
        r.check().is_err(),
        "a token with no end is kept forever (H17)"
    );
}

#[test]
fn a_h17_granted_row_is_app_names_the_instance_and_precedes() {
    // The row that reads the grant is of credential app.
    let mut r = credential_rows();
    r.exact[2].credential = Class::Taken;
    assert!(r.check().is_err(), "no taken row reads the grant (H17)");
    // Its path names the instance.
    let mut r = credential_rows();
    r.exact[2].path = "/v9/installation".to_string();
    assert!(
        r.check().is_err(),
        "the grant of no instance is no grant (H17)"
    );
    // It is sent before the token row: rows keep their order.
    let mut r = credential_rows();
    r.exact.swap(2, 3);
    assert!(
        r.check().is_err(),
        "the grant is read after the token (H17)"
    );
    // And there is one.
    let mut r = credential_rows();
    let mut again = installation_row();
    again.path = "/v9/yards/{owner}/sheds/{name}/installations".to_string();
    r.exact.push(again);
    assert!(
        r.check().is_err(),
        "the mint has two rows that take granted (H17)"
    );
    // A mint with no grants, no app or no needs is unsupported.
    let mut r = credential_rows();
    r.exact[3].grants = None;
    r.exact[3].needs = None;
    assert!(r.check().is_err(), "a mint without grants is refused (H17)");
    let mut r = credential_rows();
    r.exact[3].app = None;
    assert!(
        r.check().is_err(),
        "a mint without the app is refused (H17)"
    );
}

#[test]
fn a_h19_holder_secret_goes_into_the_body_of_a_write_alone() {
    // A holder secret on a read is refused.
    let mut r = credential_rows();
    r.exact[5].method = "GET".to_string();
    assert!(r.check().is_err(), "a holder secret rides no read (H19)");
    // On a write it must sit in the body the host fills, whole.
    let mut r = credential_rows();
    r.exact[5].body = Some(shape_map(&[("note", "x")]));
    assert!(
        r.check().is_err(),
        "the body holds no client secret to fill (H19)"
    );
    let mut r = credential_rows();
    r.exact[5].body = None;
    assert!(r.check().is_err(), "no body, no holder secret (H19)");
    // And the fixture keeps it: the exchange fills both holder values.
    assert_eq!(credential_rows().check(), Ok(()));
}

#[test]
fn a_credentials_row_names_only_kinds_and_sources_the_host_knows() {
    // The five credential calls are the host's to plan from the vetted
    // entry's rows: a row naming a kind the host cannot fill, or a source
    // it does not fill, is refused at the load of the entry, not at the
    // call that would have asked it (tehas-app/tehas-factory#5533).
    // A kind outside the closed list is refused whole.
    let mut r = credential_rows();
    r.exact[3]
        .vars
        .insert("flavour".to_string(), var("colour", Source::Argument));
    assert!(
        r.check().is_err(),
        "a credentials row names a kind the host has no check for"
    );
    // A source the host does not fill is refused whole with it: the
    // host's intent never reaches a path or body part, and the adapter
    // names nothing on a credential row.
    let mut r = credential_rows();
    r.exact[3]
        .vars
        .insert("turn".to_string(), var("word", Source::Intent));
    assert!(
        r.check().is_err(),
        "a credentials row names the host's intent as a source"
    );
    let mut r = credential_rows();
    r.exact[3]
        .vars
        .insert("flavour".to_string(), var("word", Source::Adapter));
    assert!(
        r.check().is_err(),
        "a credentials row names the adapter's word as a source"
    );
    // A kind the host knows stands whole, with a bare word, a bounded
    // text, the nullable question mark and the four credential words.
    let mut r = credential_rows();
    for (word, ty) in [
        ("w", "word"),
        ("t", "text(100)"),
        ("n", "number?"),
        ("c", "code"),
        ("l", "link"),
        ("cl", "client"),
        ("cd", "code"),
    ] {
        r.exact[3]
            .vars
            .insert(word.to_string(), var(ty, Source::Argument));
    }
    assert_eq!(
        r.check(),
        Ok(()),
        "the kinds and sources the host fills stand whole"
    );
}

#[test]
fn a_row_of_the_filename_kind_loads_whole() {
    // The load of an entry takes a variable of the filename kind, so the
    // fill answers for it; a word beside the closed list is still
    // refused whole at the load (tehas-app/tehas-factory#5570).
    let mut r = credential_rows();
    r.exact[3]
        .vars
        .insert("file".to_string(), var("filename?", Source::Argument));
    assert_eq!(
        r.check(),
        Ok(()),
        "a row of the filename kind loads, the nullable's mark and all"
    );
    let mut r = credential_rows();
    r.exact[3]
        .vars
        .insert("file".to_string(), var("filenames", Source::Argument));
    assert!(
        r.check().is_err(),
        "a word beside the closed list is refused at the load"
    );
}

#[test]
fn a_h20_full_holds_every_other_scope() {
    // A name at a level full does not hold.
    let mut r = credential_rows();
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("cycle".to_string(), text(&[("metadata", "admin")]));
    assert!(
        r.check().is_err(),
        "full reads metadata: cycle may not admin it (H20)"
    );
    // A name full does not hold at all.
    let mut r = credential_rows();
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("cycle".to_string(), text(&[("deployments", "read")]));
    assert!(
        r.check().is_err(),
        "full holds no deployments: no scope may (H20)"
    );
    // At the same level is held.
    let mut r = credential_rows();
    r.exact[2].grants.as_mut().unwrap().insert(
        "cycle".to_string(),
        text(&[("contents", "write"), ("metadata", "read")]),
    );
    assert_eq!(r.check(), Ok(()), "cycle within full is held (H20)");
}

#[test]
fn a_h21_page_holds_the_five_variables_and_names_no_secret() {
    // The origin is a host alone.
    let mut r = credential_rows();
    r.exact[2]
        .pages
        .as_mut()
        .unwrap()
        .sign_in
        .as_mut()
        .unwrap()
        .origin = "https://depot.test".to_string();
    assert!(r.check().is_err(), "a page names no host (H21)");
    // Only the five variables, and whole.
    let mut r = credential_rows();
    r.exact[2]
        .pages
        .as_mut()
        .unwrap()
        .home
        .as_mut()
        .unwrap()
        .path = "/{repo}".to_string();
    assert!(r.check().is_err(), "no repository walks a page (H21)");
    // The client secret is in no page.
    let mut r = credential_rows();
    r.exact[2]
        .pages
        .as_mut()
        .unwrap()
        .sign_in
        .as_mut()
        .unwrap()
        .query
        .insert("secret".to_string(), "{client-secret}".to_string());
    assert!(r.check().is_err(), "a page names the client secret (H21)");
    // A query key binds no variable.
    let mut r = credential_rows();
    r.exact[2]
        .pages
        .as_mut()
        .unwrap()
        .sign_in
        .as_mut()
        .unwrap()
        .query
        .insert("{state}".to_string(), "x".to_string());
    assert!(r.check().is_err(), "a variable binds no query key (H21)");
    // And in no form.
    let mut r = credential_rows();
    r.exact[2].form.as_mut().unwrap().body = shape_map(&[("secret", "{client-secret}")]);
    assert!(
        r.check().is_err(),
        "the wizard's form names the client secret (H21)"
    );
    // The form's body is a map of names.
    let mut r = credential_rows();
    r.exact[2].form.as_mut().unwrap().body = Shape::Text("x".to_string());
    assert!(r.check().is_err(), "the form holds no body of names (H21)");
}

#[test]
fn a_h22_first_word_of_levels_is_read_and_soft_scopes_do_not_write() {
    // The levels begin at read.
    let mut r = credential_rows();
    r.exact[3].app.as_mut().unwrap().levels = words(&["write", "admin"]);
    assert!(
        r.check().is_err(),
        "no write is the first word of levels (H22)"
    );
    // read and files hold the first level alone.
    let mut r = credential_rows();
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("files".to_string(), text(&[("contents", "write")]));
    assert!(r.check().is_err(), "files writes no branch (H22)");
    // session and agent hold none above the second word.
    let mut r = credential_rows();
    r.exact[2].app.as_mut().unwrap().levels = words(&["read", "triage", "write", "admin"]);
    r.exact[2].grants.as_mut().unwrap().insert(
        "session".to_string(),
        text(&[("contents", "read"), ("issues", "write")]),
    );
    r.exact[2].grants.as_mut().unwrap().insert(
        "full".to_string(),
        text(&[
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("packages", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ]),
    );
    assert!(r.check().is_err(), "a session holds no third word (H22)");
}

#[test]
fn a_h23_needs_is_within_full_and_holds_the_rest() {
    // needs is within full.
    let mut r = credential_rows();
    r.exact[2].needs = Some(text(&[("contents", "admin")]));
    assert!(
        r.check().is_err(),
        "needs asks beyond what full holds (H23)"
    );
    // Every other scope is within needs and beside: a name full holds
    // but needs does not name, and beside does not.
    let mut r = credential_rows();
    {
        let g = r.exact[2].grants.as_mut().unwrap();
        g.get_mut("full")
            .unwrap()
            .insert("reactions".to_string(), "read".to_string());
        g.insert("agent".to_string(), text(&[("reactions", "read")]));
    }
    assert!(
        r.check().is_err(),
        "the agent asks reactions, beyond needs and beside (H23)"
    );
    // needs is there exactly when full is.
    let mut r = credential_rows();
    r.exact[2].needs = None;
    assert!(r.check().is_err(), "full with no needs says nothing (H23)");
    let mut r = credential_rows();
    r.exact[2].grants.as_mut().unwrap().remove("full");
    assert!(
        r.check().is_err(),
        "needs with no full is within nothing (H23)"
    );
}

#[test]
fn an_answer_with_nothing_to_take_is_refused() {
    let mut r = credential_rows();
    r.exact[3].answer.as_mut().unwrap().take = BTreeMap::new();
    assert!(
        r.check().is_err(),
        "a row with nothing to take has no answer"
    );
}

#[test]
fn an_answer_takes_no_undesignated_word() {
    let mut r = credential_rows();
    r.exact[3]
        .answer
        .as_mut()
        .unwrap()
        .take
        .insert("password".to_string(), word_member(&["password"]));
    assert!(r.check().is_err(), "no undesignated word is taken out");
}

#[test]
fn an_answer_takes_half_an_account_as_no_account() {
    let mut r = credential_rows();
    r.exact[4]
        .answer
        .as_mut()
        .unwrap()
        .take
        .remove("account-login");
    assert!(r.check().is_err(), "an account has an id and a login");
}

#[test]
fn standings_come_only_with_a_level() {
    let mut r = credential_rows();
    let mut standings = BTreeMap::new();
    standings.insert("member".to_string(), StandingLevel::Read);
    r.exact[4].answer.as_mut().unwrap().standings = standings;
    assert!(
        r.check().is_err(),
        "standings with no level to take are none"
    );
}

#[test]
fn an_at_is_one_to_four_members_and_a_lone_zero() {
    let mut r = credential_rows();
    r.exact[2].at = Some(vec![]);
    assert!(r.check().is_err(), "no at of none");
    let mut r = credential_rows();
    r.exact[2].at = Some(vec![
        Member::Word("installation".to_string()),
        Member::Zero(0),
    ]);
    assert!(r.check().is_err(), "a zero is no member beside others");
    let mut r = credential_rows();
    r.exact[2].at = Some(vec![Member::Zero(0)]);
    assert_eq!(r.check(), Ok(()), "a lone zero is the only element");
}

#[test]
fn a_take_walks_the_one_of_a_list_through_a_zero_and_never_opens_one() {
    // The mint proves its project through the list the site answers by:
    // one project is one list of one element, and the words behind the
    // zero name the members of that element. A zero may walk a path
    // after a word, but it never opens one: the first member of a path
    // must name a member of the answer itself.
    let mut r = credential_rows();
    r.exact[3].answer.as_mut().unwrap().take.insert(
        "project".to_string(),
        vec![
            Member::Word("repositories".to_string()),
            Member::Zero(0),
            Member::Word("full_name".to_string()),
        ],
    );
    assert_eq!(
        r.check(),
        Ok(()),
        "a zero walks the one element of a list of one"
    );
    let mut r = credential_rows();
    r.exact[3]
        .answer
        .as_mut()
        .unwrap()
        .take
        .insert("project".to_string(), vec![Member::Zero(0)]);
    assert!(r.check().is_err(), "a zero opens no member of an answer");
}

#[test]
fn a_variable_takes_a_literal_of_eight_at_most_behind_it() {
    let mut r = credential_rows();
    r.exact[2].vars.get_mut("owner").unwrap().after = Some("123456789".to_string());
    assert!(r.check().is_err(), "no literal of more than eight");
    let mut r = credential_rows();
    r.exact[2].vars.get_mut("owner").unwrap().after = Some(".git".to_string());
    assert_eq!(r.check(), Ok(()), "a literal of eight is held");
}

#[test]
fn the_sign_in_link_is_built_from_the_rows_pages() {
    let r = credential_rows();
    let link = super::pages::sign_in(&r, "Iv1.abc", "https://host.test/cb", "STATE123")
        .expect("the sign-in link");
    assert!(
        link.starts_with("https://depot.test/login/oauth/authorize?"),
        "the page's origin is the entry's: {link}"
    );
    assert!(link.contains("client_id=Iv1.abc"), "{link}");
    assert!(
        link.contains("redirect_uri=https%3A%2F%2Fhost.test%2Fcb"),
        "the callback is escaped as it goes: {link}"
    );
    assert!(link.contains("state=STATE123"), "{link}");
    assert!(
        link.contains("allow_signup=false"),
        "no sign-up is offered: {link}"
    );
    assert!(
        super::pages::sign_in(&r, "bad id", "https://host.test/cb", "S1").is_err(),
        "a space is no client value"
    );
    // The caller's own callback is the one link that stands on http
    // (tehas-app/tehas-factory#5583); what is no address of host and
    // scheme, or carries credentials or a query trick inside its
    // authority, is still refused.
    let plain = super::pages::sign_in(&r, "Iv1.abc", "http://host.test/cb", "S1")
        .expect("the sign-in link over http");
    assert!(
        plain.contains("redirect_uri=http%3A%2F%2Fhost.test%2Fcb"),
        "the http callback is escaped as it goes: {plain}"
    );
    for back in [
        "http://",
        "http://user@host.test/cb",
        "http://host.test?a=b/c",
        "ftp://host.test/cb",
        "host.test/cb",
        "http://host.test/c b",
    ] {
        assert!(
            super::pages::sign_in(&r, "Iv1.abc", back, "S1").is_err(),
            "{back:?} is no callback"
        );
    }
    assert!(
        super::pages::sign_in(&r, "Iv1.abc", "https://host.test/cb", "").is_err(),
        "no empty state"
    );
    assert!(
        super::pages::install(&r, "tehas").is_ok(),
        "the install link by slug"
    );
    assert!(
        super::pages::new_app(&r, "acme", true).is_ok(),
        "the group's form"
    );
    assert!(
        super::pages::app_page(&r, "acme", "tehas", true).is_ok(),
        "the app's own page"
    );
    assert!(super::pages::home(&r, "acme").is_ok(), "the home page");
    assert!(super::pages::form(&r).is_some(), "the wizard has a form");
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
    assert!(
        r.check().is_err(),
        "a segment can hold no slash: no repository stands alone in a root"
    );
    r.roots[0].path = "/v9/yards/{owner}/{repo}".to_string();
    assert_eq!(
        r.check(),
        Ok(()),
        "the published pair names the instance beside the owner"
    );
}

#[test]
fn a_row_that_names_the_repository_alone_is_refused() {
    let mut r = reach();
    r.exact[1].path = "/v9/yards/{repo}/marks".to_string();
    r.exact[1].vars.remove("name");
    r.exact[1]
        .vars
        .insert("repo".to_string(), var("word", Source::Instance));
    assert!(
        r.check().is_err(),
        "no repository stands alone in a row either"
    );
    let mut r = reach();
    r.exact[1].path = "/v9/yards/{owner}/{repo}/marks".to_string();
    r.exact[1]
        .vars
        .insert("repo".to_string(), var("word", Source::Instance));
    assert_eq!(r.check(), Ok(()), "the published pair stands in a row too");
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
        path: "/v9/yards/acme/sheds/v9",
        ..asked
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "the root's first word is no shed's name either"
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
        path: "/../etc",
        query: None,
    };
    assert!(
        reach().filled(REPO, Class::Factory, &asked).is_empty(),
        "no path goes above the top"
    );
}

/// A path is asked in its whole segments: with an empty or a dot part in
/// its decoded form it fits no row, no document and no root.
#[test]
fn a_path_with_an_empty_or_a_dot_part_fits_no_route() {
    let r = reach();
    let marks = "/v9/yards/acme/sheds/widgets/marks";
    for (class, plain) in [
        (Class::Person, "/v9/seek"),
        (Class::Factory, marks),
        (Class::Factory, "/v9/ask"),
        (Class::Factory, "/v9/yards/acme/sheds/widgets"),
    ] {
        let f = |path: &str| {
            let asked = Asked {
                origin: "depot",
                method: "GET",
                path,
                query: None,
            };
            r.filled(REPO, class, &asked)
        };
        assert!(!f(plain).is_empty(), "{plain} fits");
        // One slash may close a path on a root, and no other.
        let closed = f(&format!("{plain}/"));
        let on_root = f(plain).contains(&Fit::Root);
        assert_eq!(closed, vec![Fit::Root; usize::from(on_root)], "{plain}/");
        for part in ["/", ".", "..", "%2E", "%2e", ".%2e", "%2E%2E", "a/..", "./"] {
            for n in 1..=plain.matches('/').count() {
                let (at, _) = plain.match_indices('/').nth(n - 1).expect("a slash");
                let part = part.trim_matches('/');
                let path = format!("{}/{part}{}", &plain[..at], &plain[at..]);
                assert_eq!(f(&path), vec![], "{path}");
            }
            let path = format!("{plain}/{part}");
            assert_eq!(f(&path), vec![], "{path}");
        }
    }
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
            after: None,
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
fn a_method_at_one_place_under_two_credentials_is_refused() {
    // The wire finds the row of a call by its method, so one method
    // rides one row of a place alone, whatever the credentials of the
    // rows beside it: the read of the marks under the factory's
    // credential and the same read under the person's may not both
    // name it, or the call would have to guess its row.
    let mut r = reach();
    let mut other = exact_marks();
    other.credential = Class::Person;
    r.exact.push(other);
    let found = r.check().expect_err("one method rides one row alone");
    assert!(
        found.contains("depot.marks"),
        "the refusal names the method: {found}"
    );
}

#[test]
fn the_three_rows_at_users_and_the_two_at_user_stand() {
    // Rows of one place stand side by side when their methods are
    // apart: three rows of the users read under the factory, none and
    // the person's credentials, and the standing read beside the read
    // of the assignable, the two of one credential and equal
    // variables. The call answers from the row its method names.
    let mut r = reach();
    let mut bot = exact_marks();
    bot.path = "/v9/yards/{owner}/sheds/{name}/users".to_string();
    bot.methods = words(&["depot.users"]);
    let mut group = exact_marks();
    group.path = bot.path.clone();
    group.credential = Class::None;
    group.methods = words(&["depot.users_group"]);
    let mut seen = exact_marks();
    seen.path = bot.path.clone();
    seen.credential = Class::Person;
    seen.methods = words(&["depot.users_seen"]);
    let mut standing = exact_marks();
    standing.path = "/v9/yards/{owner}/sheds/{name}/user".to_string();
    standing.methods = words(&["depot.standing"]);
    let mut by_id = exact_marks();
    by_id.path = standing.path.clone();
    by_id.methods = words(&["depot.user_by_id"]);
    r.exact.extend([bot, group, seen, standing, by_id]);
    assert_eq!(r.check(), Ok(()), "the published places stand whole");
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
        for class in [Class::Factory, Class::Person, Class::None] {
            // The host tells and the gateway admits by the same class:
            // the template answers the row of the asking class, never
            // the first row of the place, as the two rows of `/user`
            // stand side by side.
            let told = r.template(asked.origin, asked.method, asked.path, class);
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
                    // A row is a row even under a root: the host names
                    // the row, and the gateway may hold the root beside
                    // it, so only the row itself answers to its class.
                    assert_eq!(
                        fits.contains(&Fit::Exact(row)),
                        row.credential == class,
                        "{} {} admits its row to its class alone for {}: {fits:?}",
                        asked.method,
                        asked.path,
                        class_word(class)
                    );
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

/// Two rows of one place stand side by side under their own credentials,
/// the two rows of `/user`: the template answers the row of the asking
/// class, never the row that happens to stand first at the place, and it
/// answers the same with the two rows written in either order. A class
/// that holds no row at the place finds no row there: the place is
/// neither the document nor under a root, so the answer is the refusal
/// by name.
#[test]
fn the_template_answers_the_row_of_the_asking_class_in_either_order() {
    let base = Exact {
        origin: "depot".to_string(),
        method: "GET".to_string(),
        path: "/v9/self".to_string(),
        vars: BTreeMap::new(),
        keys: BTreeMap::new(),
        body: None,
        credential: Class::Person,
        search: None,
        methods: words(&["depot.self"]),
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    };
    let taken = Exact {
        credential: Class::Taken,
        methods: words(&["depot.token"]),
        ..base.clone()
    };
    for first_person in [true, false] {
        let mut r = reach();
        let (first, second) = if first_person {
            (&base, &taken)
        } else {
            (&taken, &base)
        };
        r.exact.extend([first.clone(), second.clone()]);
        assert!(
            matches!(
                r.template("depot", "GET", "/v9/self", Class::Person),
                Ok(Fit::Exact(row)) if row.credential == Class::Person && row.methods == base.methods
            ),
            "the person's own row answers the person's asking, first written: {first_person}"
        );
        assert!(
            matches!(
                r.template("depot", "GET", "/v9/self", Class::Taken),
                Ok(Fit::Exact(row)) if row.credential == Class::Taken && row.methods == taken.methods
            ),
            "the taken row answers the credential call, whoever stands first: {first_person}"
        );
        assert_eq!(
            r.template("depot", "GET", "/v9/self", Class::Factory),
            Err("no route names this path"),
            "no row of the place rides a class that holds none there: {first_person}"
        );
    }
}

fn class_word(c: Class) -> &'static str {
    match c {
        Class::Factory => "factory",
        Class::Person => "person",
        Class::None => "none",
        Class::App => "app",
        Class::Taken => "taken",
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
        r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "an escaped semicolon in a value is data: the value is one value, and the receiver splits before it decodes"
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

/// The carrier of the depot's chosen row: the figure of the item this
/// very call read, worn by the name the write binds, taken from the
/// named operation's answer under the named field, the pair naming the
/// item on each side.
fn carrier() -> Carrier {
    Carrier {
        variable: "figure".to_string(),
        read: "depot.read".to_string(),
        field: "no".to_string(),
        read_arg: "number".to_string(),
        write_arg: "item".to_string(),
    }
}

/// The carrier is a field of the chosen row: a reach that holds one on
/// the row it names keeps every law the rest of the reach keeps.
#[test]
fn the_carrier_row_keeps_the_reach_whole() {
    let mut r = reach();
    r.chosen[0].carried = Some(carrier());
    assert_eq!(r.check(), Ok(()), "the carrier stands on its row");
}

/// At most one carrier stands in a reach: the table carries one figure,
/// and a second carrier could name no figure of its own.
#[test]
fn at_most_one_carrier_stands_in_a_reach() {
    let mut r = reach();
    r.chosen[0].carried = Some(carrier());
    r.chosen.push(Chosen {
        method: "POST".to_string(),
        path: "/v9/note/self/{item}/figure/{figure}".to_string(),
        carried: Some(carrier()),
    });
    assert!(r.check().is_err(), "two carriers could name two figures");
}

/// Every word the carrier names is a word of the reach: variable, field
/// and pair, each named or the carrier is refused whole.
#[test]
fn a_carrier_of_no_named_word_is_refused() {
    for word in ["variable", "field", "read_arg", "write_arg"] {
        let mut c = carrier();
        match word {
            "variable" => c.variable = "a b".to_string(),
            "field" => c.field = "".to_string(),
            "read_arg" => c.read_arg = "-x".to_string(),
            _ => c.write_arg = "{item}".to_string(),
        }
        let mut r = reach();
        r.chosen[0].carried = Some(c);
        assert!(r.check().is_err(), "the {word} is no word");
    }
}

/// The read the carrier names is an operation: a name of no operation
/// names no reading, and the carrier with it is refused.
#[test]
fn a_carrier_that_reads_no_named_operation_is_refused() {
    for read in ["nothing", "", "depot.", ".get", "depot.rea d"] {
        let mut c = carrier();
        c.read = read.to_string();
        let mut r = reach();
        r.chosen[0].carried = Some(c);
        assert!(r.check().is_err(), "{read:?} names no operation");
    }
}

#[test]
fn a_barred_word_or_the_roots_first_literal_stands_past_the_first_segment() {
    // The rule of the issue on the depot's words, so the rule is the
    // rule and not one entry: the barred words and the root's first
    // literal are held on the segments the root binds and on the first
    // segment past the root, where a word could open another shape.
    // Deeper they are plain words: a folder may be called yards. Dots,
    // empty segments and an encoded slash are refused at every depth.
    let r = reach();
    for path in [
        "/v9/yards/acme/sheds/widgets/marks",
        "/v9/yards/acme/sheds/widgets/issues/7/comments",
        "/v9/yards/acme/sheds/widgets/marks/yards/x",
        "/v9/yards/acme/sheds/widgets/issues/yards/7/v9",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: None,
        };
        assert!(
            r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
            "a folder may be called yards: {path}"
        );
    }
    for path in [
        "/v9/yards/acme/sheds/widgets/yards",
        "/v9/yards/acme/sheds/widgets/yards/x",
        "/v9/yards/acme/sheds/widgets/V9",
        "/v9/yards/acme/sheds/yards",
        "/v9/yards/acme/sheds/widgets/./yards",
        "/v9/yards/acme/sheds/widgets/../yards",
        "/v9/yards/acme/sheds/widgets/yards%2fx",
        "/v9/yards/evil/sheds/widgets/yards/x",
        "/v9/yards/acme/others/widgets/yards/x",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: None,
        };
        assert!(
            !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
            "{path} opens no shape on the own project"
        );
    }
}

#[test]
fn the_bytes_a_path_and_a_query_may_carry_are_judged_whole() {
    // The same decoded word serves the rows, the document and the root.
    // The request itself may carry the wires visible alphabet and no
    // space and no backslash; an escape may bring the bytes a name of a
    // file holds, a space, an accent, an emoji, but no control byte, no
    // backslash, no second encoding, no semicolon and no slash. The
    // query is told apart at its ampersands first, so an escape can
    // never forge a key out of a value.
    let r = reach();
    for path in [
        "/v9/yards/acme/sheds/widgets/my%20file",
        "/v9/yards/acme/sheds/widgets/caf%C3%A9",
        "/v9/yards/acme/sheds/widgets/%F0%9F%98%80",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: None,
        };
        assert!(
            r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
            "a name the release holds stands: {path}"
        );
    }
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/widgets",
        query: Some("label=bug%3Ahigh"),
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "a label with a colon in the query stands"
    );
    // An escape in a value never opens a second key: the row of marks
    // keeps filling on its one state key.
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/widgets/marks",
        query: Some("state=open%26repo%3Dx"),
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked)
            .iter()
            .any(|f| matches!(f, Fit::Exact(_))),
        "an escape in a value forges no key"
    );
    for path in [
        "/v9/yards/acme/sheds/widgets/x\\x",
        "/v9/yards/acme/sheds/widgets/x%5cx",
        "/v9/yards/acme/sheds/widgets/x;x",
        "/v9/yards/acme/sheds/widgets/x%3bx",
        "/v9/yards/acme/sheds/widgets/x%252fx",
        "/v9/yards/acme/sheds/widgets/x%09x",
        "/v9/yards/acme/sheds/widgets/x%00x",
        "/v9/yards/acme/sheds/widgets/x%2fx",
        "/v9/yards/acme/sheds/widgets/x x",
        "/v9/yards/acme/sheds/widgets/x\u{1}x",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: None,
        };
        assert!(
            r.filled(REPO, Class::Factory, &asked).is_empty(),
            "{path} stands on nothing, row, document and root alike"
        );
    }
    // The same refusals fall on a row, not on the root alone.
    for path in [
        "/v9/yards/acme/sheds/widgets/x%5c/marks",
        "/v9/yards/acme/sheds/widgets/x%09/marks",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: Some("state=open"),
        };
        assert!(
            r.filled(REPO, Class::Factory, &asked)
                .iter()
                .all(|f| !matches!(f, Fit::Exact(_))),
            "no row reads a byte no path holds: {path}"
        );
    }
    // And on the document.
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/ask%3bx",
        query: None,
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked)
            .contains(&Fit::Persisted),
        "the document reads no semicolon either"
    );
}

#[test]
fn a_value_holds_a_slash_a_percent_and_a_backslash_as_data() {
    // A value is data, not a path: slash, percent, backslash ride; controls stay refused.
    let r = reach();
    let root = "/v9/yards/acme/sheds/widgets";
    let marks = "/v9/yards/acme/sheds/widgets/marks";
    let ask = |path, query| Asked {
        origin: "depot",
        method: "GET",
        path,
        query: Some(query),
    };
    let f = |p, q| r.filled(REPO, Class::Factory, &ask(p, q));
    let row = |q| f(marks, q).iter().any(|x| matches!(x, Fit::Exact(_)));
    for (query, stands) in [
        ("state=open/next", true),
        ("state=open%2Fnext", true),
        ("state=done%25more", true),
        ("state=a%5Cb", true),
        ("state=open%0Anext", false),
    ] {
        assert_eq!(
            f(root, query).contains(&Fit::Root),
            stands,
            "a value carries {query} as it should on the root"
        );
        assert_eq!(
            row(query),
            stands,
            "the marks row reads {query} as it should"
        );
    }
}
#[test]
fn a_name_key_beside_the_repository_root_is_the_labels() {
    // The depot's root with the published pair: the repository segment
    // beside the owner is the name, so the key rule reads it as it reads
    // the owner with the name.
    let mut r = reach();
    r.roots[0].path = "/v9/yards/{owner}/sheds/{repo}".to_string();
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/sheds/widgets",
        query: Some("name=bug"),
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
        "the key rule reads the owner with the repository as it reads the owner with the name"
    );
    for key in [
        "repo=evil/x",
        "owner=evil",
        "repository=evil/x",
        "accountName=evil",
        "name_it=x",
    ] {
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path: "/v9/yards/acme/sheds/widgets",
            query: Some(key),
        };
        assert!(
            !r.filled(REPO, Class::Factory, &asked).contains(&Fit::Root),
            "a key that names a project or an account is refused: {key}"
        );
    }
}

#[test]
fn a_row_that_names_the_pair_fills_from_the_instance() {
    // The published pair in a row path: the repository segment is the
    // instance's name, not its owner and name together.
    let mut r = reach();
    r.exact[1].path = "/v9/yards/{owner}/{repo}/marks".to_string();
    r.exact[1]
        .vars
        .insert("repo".to_string(), var("word", Source::Instance));
    let asked = Asked {
        origin: "depot",
        method: "GET",
        path: "/v9/yards/acme/widgets/marks",
        query: Some("state=open"),
    };
    assert!(
        r.filled(REPO, Class::Factory, &asked)
            .iter()
            .any(|f| matches!(f, Fit::Exact(_))),
        "the pair in a row fills on the instance"
    );
    let asked = Asked {
        path: "/v9/yards/acme/other/marks",
        ..asked
    };
    assert!(
        !r.filled(REPO, Class::Factory, &asked)
            .iter()
            .any(|f| matches!(f, Fit::Exact(_))),
        "another name fills no row"
    );
}

/// The gateway's reach holds a path to the type of its row: a segment
/// bound by a brace of no instance source stands only when it is of the
/// kind the variable names, answered by the one rule the host's fill
/// keeps: a nullable stripped, a scope refused, and a kind outside the
/// closed list saying false (tehas-app/tehas-factory#5570).
#[test]
fn a_bound_word_stands_only_on_a_row_whose_kind_it_is() {
    let stands = |ty: &str, path: &str| {
        let mut r = reach();
        r.exact[1].path = "/v9/users/{who}".to_string();
        let mut vars = BTreeMap::new();
        vars.insert("who".to_string(), var(ty, Source::Adapter));
        r.exact[1].vars = vars;
        let asked = Asked {
            origin: "depot",
            method: "GET",
            path,
            query: None,
        };
        r.filled(REPO, Class::Factory, &asked)
            .iter()
            .any(|f| matches!(f, Fit::Exact(_)))
    };
    assert!(
        stands("login", "/v9/users/octocat"),
        "a login of a login row stands"
    );
    assert!(
        !stands("login", "/v9/users/-bad"),
        "no word is a login the row took"
    );
    assert!(
        stands("login?", "/v9/users/octocat"),
        "a nullable is stripped as in the edge's fill"
    );
    assert!(
        !stands("gibberish", "/v9/users/octocat"),
        "a kind no check of the house answers for says false, as kind_ok does"
    );
    assert!(
        !stands("scope", "/v9/users/octocat"),
        "a scope becomes the object of permissions, never a path part"
    );
}

/// The supervisor's lend is a grant word of its own: the cycle's writes
/// and the CI reads that full holds and needs does not demand are taken,
/// while a third level (H22), a permission full does not hold (H20) and
/// a word of no scope are refused.
#[test]
fn the_lend_grant_is_held_within_full_and_below_the_third_level() {
    let lend = || {
        text(&[
            ("contents", "write"),
            ("issues", "read"),
            ("pull_requests", "write"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ])
    };
    let mut r = credential_rows();
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("cycle-lend".to_string(), lend());
    r.check()
        .expect("the lend's CI reads are within full, beyond needs");
    // Full holds the third word here, so H22 alone refuses the lend's.
    let mut r = credential_rows();
    let mut wide = lend();
    wide.insert("contents".to_string(), "admin".to_string());
    let g = r.exact[2].grants.as_mut().unwrap();
    g.get_mut("full")
        .unwrap()
        .insert("contents".to_string(), "admin".to_string());
    g.insert("cycle-lend".to_string(), wide);
    let why = r.check().expect_err("the lend holds no third word");
    assert!(why.contains("(H22)"), "{why}");
    let mut r = credential_rows();
    let mut wide = lend();
    wide.insert("reactions".to_string(), "read".to_string());
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("cycle-lend".to_string(), wide);
    assert!(
        r.check().is_err(),
        "the lend asks nothing full does not (H20)"
    );
    let mut r = credential_rows();
    r.exact[2]
        .grants
        .as_mut()
        .unwrap()
        .insert("cycle-borrow".to_string(), lend());
    assert!(r.check().is_err(), "a grant word of no scope is refused");
}
