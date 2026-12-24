//! The laws of the scope words: which certificate may ask which word, on
//! which road and in which version, what GitHub is then asked, and that a
//! refused word leaves nothing minted. They ask over the listener as the
//! product plans it and the shipped entry, before the fake GitHub. The two
//! words of a factory's supervisor, `cycle-lend` and `cycle-issues`
//! (tehas-app/tehas-industry#3290), are the version 2 `adapter` class of a
//! factory's alone.

use std::collections::BTreeSet;

use super::board_laws::{board_body, persisted_target, released_text};
use super::mint_laws::{
    API, Goes, MINTED, SETTINGS_REPO, adapter_v2, app, as_app, forwarded, github, holds_no_secret,
    mints, of_repo, own_project, request_v2, send_as, shipped, shipped_api, start_minting,
    start_shipped, start_shipped_saying,
};
use super::rows_laws::{NAMED, Placed, millwright_says, nothing_left, place, raw, refused_with};
use super::*;
use crate::adapter::app::installation_path;
use crate::adapter::mint::list_of;
use port_site::entry::SHIPPED_LIST;

type List = &'static [(&'static str, &'static str)];

const LEND: List = &[
    ("contents", "write"),
    ("pull_requests", "write"),
    ("issues", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];
const ISSUES: List = &[("issues", "write"), ("metadata", "read")];
/// The words of a factory's supervisor, each with its list.
const SUPERVISOR: [(&str, List); 2] = [("cycle-lend", LEND), ("cycle-issues", ISSUES)];

/// Every word of the table with its list, in the order of [`TABLE`]'s
/// columns.
const WORDS: [(&str, List); 7] = [
    (
        "full",
        &[
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ],
    ),
    (
        "session",
        &[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read"),
        ],
    ),
    (
        "read",
        &[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
        ],
    ),
    (
        "agent",
        &[
            ("contents", "read"),
            ("issues", "write"),
            ("pull_requests", "read"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ],
    ),
    ("files", &[("contents", "read")]),
    ("cycle-lend", LEND),
    ("cycle-issues", ISSUES),
];

/// Who asks: a factory's certificate, or a row of the rows file.
#[derive(Clone, Copy, Debug)]
enum Who {
    Factory,
    /// A row of the host for a factory's repository.
    Host,
    /// A row of the host for the settings repository.
    HostSettings,
    /// A row of the workshop for a project the settings show.
    Project,
    /// A row of the workshop for a repository that the chat's verbs alone
    /// act on.
    Verbs,
    /// A row of the workshop for the settings repository.
    Settings,
}

impl Who {
    /// Its row, and its repository.
    fn row(self) -> (Option<Placed<'static>>, &'static str) {
        let row = |place, repo| (Some(("c", place, "0000beef", repo)), repo);
        match self {
            Who::Factory => (None, "acme/web"),
            Who::Host => row("host", "acme/web"),
            Who::HostSettings => row("host", SETTINGS_REPO),
            Who::Project => row("workshop", "acme/web"),
            Who::Verbs => row("workshop", "acme/backlog"),
            Who::Settings => row("workshop", SETTINGS_REPO),
        }
    }
}

/// How a word is asked.
#[derive(Clone, Copy, Debug)]
enum Road {
    /// Version 1's `adapter` class, by the word's list.
    OneAdapter,
    /// Version 1's raw mint, by the word's list.
    OneCycle,
    /// Version 2's `adapter` class, on a path of the repository.
    Path,
    /// Version 2's `adapter` class, by a stored query.
    Stored,
    /// Version 2's raw mint.
    Raw,
}

impl Road {
    fn ask(self, repo: &str, word: &str, list: List) -> String {
        let issues = issues_of(repo);
        let bound: Vec<String> = list.iter().map(|(n, l)| format!("{n}:{l}")).collect();
        let bound = format!("Tehas-Permissions: {}\r\n", bound.join(" "));
        match self {
            Road::OneAdapter => request("GET", "adapter", &issues, &bound, "", FAR),
            Road::OneCycle => {
                let ask = raw("x").replace("/v2/mint/x", "/v1/mint/cycle");
                ask.replace("Connection:", &format!("{bound}Connection:"))
            }
            Road::Path => adapter_v2(&issues, word, FAR),
            Road::Stored => stored(repo, word, &released_text("Repository")),
            Road::Raw => raw(word),
        }
    }
}

/// The issues of `repo` on the shipped entry's API host.
fn issues_of(repo: &str) -> String {
    let own = own_project().replace("acme/web", repo);
    format!("{}{own}/issues", shipped_api())
}

/// The stored query `Repository` of `repo` with the text `text`, asked by
/// `word`.
fn stored(repo: &str, word: &str, text: &str) -> String {
    let (owner, name) = repo.split_once('/').unwrap();
    let variables = format!(r#"{{"owner":"{owner}","name":"{name}"}}"#);
    let body = board_body("Repository", text, &variables);
    let headers = format!("Tehas-Scope: {word}\r\nContent-Type: application/json\r\n");
    request_v2("POST", "adapter", &persisted_target(), &headers, &body, FAR)
}

/// The token is minted and the request answered.
const OK: &str = "minted";
const ALL_VERSION: [&str; 7] = ["version"; 7];
const ALL_SCOPE: [&str; 7] = ["scope"; 7];

/// Who may ask what: for each certificate and road the answer to each word,
/// in the order full, session, read, agent, files, cycle-lend, cycle-issues.
/// All but [`OK`] is the word of a `403`.
#[rustfmt::skip]
const TABLE: [(Who, Road, [&str; 7]); 30] = [
    (Who::Factory, Road::OneAdapter, [OK, OK, OK, "permissions", "permissions", "permissions", "permissions"]),
    (Who::Factory, Road::OneCycle, ["permissions", OK, OK, "permissions", "permissions", "permissions", "permissions"]),
    (Who::Factory, Road::Path, [OK, OK, OK, "scope", "scope", OK, OK]),
    (Who::Factory, Road::Stored, [OK, OK, OK, "scope", "scope", OK, OK]),
    (Who::Factory, Road::Raw, ["scope", OK, OK, "scope", "scope", "scope", "scope"]),
    (Who::Host, Road::OneAdapter, ALL_VERSION),
    (Who::Host, Road::OneCycle, ALL_VERSION),
    (Who::Host, Road::Path, [OK, OK, OK, "scope", "scope", "scope", "scope"]),
    (Who::Host, Road::Stored, [OK, OK, OK, "scope", "scope", "scope", "scope"]),
    (Who::Host, Road::Raw, ["scope", "scope", OK, "scope", "scope", "scope", "scope"]),
    (Who::HostSettings, Road::OneAdapter, ALL_VERSION),
    (Who::HostSettings, Road::OneCycle, ALL_VERSION),
    (Who::HostSettings, Road::Path, [OK, OK, OK, "scope", "scope", "scope", "scope"]),
    (Who::HostSettings, Road::Stored, [OK, OK, OK, "scope", "scope", "scope", "scope"]),
    (Who::HostSettings, Road::Raw, ["scope", "scope", OK, "scope", OK, "scope", "scope"]),
    (Who::Project, Road::OneAdapter, ALL_VERSION),
    (Who::Project, Road::OneCycle, ALL_VERSION),
    (Who::Project, Road::Path, [OK, OK, OK, OK, "scope", "scope", "scope"]),
    (Who::Project, Road::Stored, [OK, OK, OK, OK, "scope", "scope", "scope"]),
    (Who::Project, Road::Raw, ALL_SCOPE),
    (Who::Verbs, Road::OneAdapter, ALL_VERSION),
    (Who::Verbs, Road::OneCycle, ALL_VERSION),
    (Who::Verbs, Road::Path, ["scope", "scope", OK, OK, "scope", "scope", "scope"]),
    (Who::Verbs, Road::Stored, ["scope", "scope", OK, OK, "scope", "scope", "scope"]),
    (Who::Verbs, Road::Raw, ALL_SCOPE),
    (Who::Settings, Road::OneAdapter, ALL_VERSION),
    (Who::Settings, Road::OneCycle, ALL_VERSION),
    (Who::Settings, Road::Path, ALL_SCOPE),
    (Who::Settings, Road::Stored, ALL_SCOPE),
    (Who::Settings, Road::Raw, ["scope", "scope", "scope", "scope", OK, "scope", "scope"]),
];

/// Every certificate against every road and word. A word that may be asked
/// is one mint of exactly its list for the certificate's one repository; one
/// that may not is a `403` with nothing asked of GitHub.
#[tokio::test]
async fn each_certificate_is_given_these_words_on_these_roads_alone() {
    for (who, road, answers) in TABLE {
        // A fake and a listener of its own, so no token of another road is
        // kept and no raw mint of another waits out its minute.
        let sup = fake("supplier", github(Goes::Minted)).await;
        let say = |conf: &Path| millwright_says(conf, NAMED);
        let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, say).await;
        let (row, repo) = who.row();
        place(&run, row.as_slice());
        let letter = row.map_or("a", |r| r.0);
        let (_, name) = repo.split_once('/').unwrap();
        for ((word, list), answer) in WORDS.into_iter().zip(answers) {
            let what = format!("{who:?} by {road:?} asks {word}");
            sup.got.lock().unwrap().clear();
            let got = send_as(&run, letter, &road.ask(repo, word, list)).await;
            if answer == OK {
                assert_eq!(status_of(&got), 200, "{what}: {got}");
                assert_eq!(mints(&sup), [of_repo(name, list)], "{what}");
            } else {
                refused_with(&got, answer, &what);
                nothing_left(&sup, &what);
            }
        }
    }
}

/// A factory whose App is its own is minted nothing, whatever it asks.
#[tokio::test]
async fn a_factory_with_its_own_app_is_minted_no_word() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for (word, _) in SUPERVISOR {
        for ask in [
            adapter_v2(&minting_issues("solo/web"), word, FAR),
            raw(word),
        ] {
            let got = send_as(&run, "c", &ask).await;
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("own-app"), "{got}");
        }
    }
    nothing_left(&sup, "a factory with an App of its own");
}

/// The issues of `repo` at the listener of [`start_minting`].
fn minting_issues(repo: &str) -> String {
    let path = installation_path(repo).unwrap();
    format!("{API}{}", path.replace("/installation", "/issues"))
}

/// A certificate the listener does not know is given neither word, and one
/// that was a factory's is given neither once its pin is out of the rows file:
/// the handshake is refused, and nothing more is asked of GitHub.
#[tokio::test]
async fn an_unknown_and_a_revoked_certificate_are_given_neither_word() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let file = run.dir.join("rows.json");
    let say = |factories: &[(&str, &str)]| {
        write_rows(&file, &[], factories);
        run.live.refresh();
    };
    let ask = async |word: &str| {
        let tls = client(&[&version::TLS13], Some("c"), ALPN_H1);
        let text = adapter_v2(&issues_of("acme/web"), word, FAR);
        send(run.addr, tls, &text).await
    };
    for (word, _) in SUPERVISOR {
        refused_in_handshake(&ask(word).await);
    }
    nothing_left(&sup, "an unknown certificate");
    say(&[("c", "acme-web")]);
    for (word, _) in SUPERVISOR {
        let got = ask(word).await.expect("a pin of the factory's is taken");
        assert_eq!(status_of(&got), 200, "{word}: {got}");
    }
    // Both words' tokens are kept now, and serve the revoked pin no more.
    say(&[]);
    sup.got.lock().unwrap().clear();
    for (word, _) in SUPERVISOR {
        refused_in_handshake(&ask(word).await);
    }
    nothing_left(&sup, "a revoked certificate");
}

/// The scope header belongs to version 2's `adapter` class: beside any other
/// class, and in version 1, a request that carries one of the two words is
/// not of the protocol's form.
#[tokio::test]
async fn the_words_are_taken_in_the_adapter_class_of_version_two_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let issues = issues_of("acme/web");
    for (word, _) in SUPERVISOR {
        let scope = format!("Tehas-Scope: {word}\r\n");
        let person = format!("{scope}Authorization: {PERSON_TOKEN}\r\n");
        let one = format!("{scope}Tehas-Permissions: contents:read\r\n");
        for ask in [
            request_v2("GET", "person", &issues, &person, "", FAR),
            request_v2("GET", "none", &issues, &scope, "", FAR),
            request_v2("GET", "open", &issues, &scope, "", FAR),
            request("GET", "adapter", &issues, &one, "", FAR),
        ] {
            let got = send_a(&run, &ask).await;
            assert_eq!(status_of(&got), 400, "{ask}: {got}");
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{got}");
        }
    }
    nothing_left(&sup, "a word outside the adapter class of version 2");
}

/// A word that is not one of the table, to the letter, is refused before
/// anything is minted: one of the grammar with `403` and `scope`, any other
/// spelling with `400` and `protocol`, and so are two words or the header
/// twice, though each be a word the factory may ask.
#[tokio::test]
async fn a_word_not_spelled_as_the_table_spells_it_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let unknown = [
        "cycle",
        "cycle-merge",
        "cycle-lends",
        "cycle-issue",
        "cyclelend",
        "lend",
        "issues",
    ];
    let misspelled = [
        "",
        "Cycle-Lend",
        "CYCLE-ISSUES",
        "cycle lend",
        "cycle_lend",
        "cycle-lend-",
        "cycle-lend,cycle-issues",
        "cycle-lend cycle-issues",
        "cycle-lend\r\nTehas-Scope: cycle-lend",
        "cycle-issues\r\nTehas-Scope: cycle-lend",
        "read\r\nTehas-Scope: cycle-lend",
    ];
    let asks = |word: &str| {
        let text = released_text("Repository");
        [
            adapter_v2(&issues_of("acme/web"), word, FAR),
            stored("acme/web", word, &text),
        ]
    };
    for word in unknown {
        for ask in asks(word) {
            refused_with(&send_a(&run, &ask).await, "scope", word);
        }
    }
    for word in misspelled {
        for ask in asks(word) {
            let got = send_a(&run, &ask).await;
            assert_eq!(status_of(&got), 400, "{word:?}: {got}");
            let said = header_of(&got, UPSTREAM_ERROR);
            assert_eq!(said, Some("protocol"), "{word:?}: {got}");
        }
    }
    nothing_left(&sup, "a word that is none of the table's");
}

/// What GitHub is asked for each of the two words, whole: the factory's one
/// repository by its name and the word's list, and nothing beside. The
/// request then goes out once, a write as well as a read, with that token.
#[tokio::test]
async fn github_is_asked_the_words_list_for_the_one_repository() {
    let lend = r#"{"repositories": ["web"], "permissions": {"contents": "write",
        "pull_requests": "write", "issues": "read", "actions": "read",
        "checks": "read", "statuses": "read"}}"#;
    let issues = r#"{"repositories": ["web"],
        "permissions": {"issues": "write", "metadata": "read"}}"#;
    for (word, body) in [("cycle-lend", lend), ("cycle-issues", issues)] {
        for method in ["GET", "POST"] {
            let sup = fake("supplier", github(Goes::Minted)).await;
            let run = start_shipped(sup.addr).await;
            let sent = if method == "POST" { "{}" } else { "" };
            let scope = format!("Tehas-Scope: {word}\r\nContent-Type: application/json\r\n");
            let target = issues_of("acme/web");
            let ask = request_v2(method, "adapter", &target, &scope, sent, FAR);
            let got = send_a(&run, &ask).await;
            assert_eq!(status_of(&got), 200, "{method} by {word}: {got}");
            holds_no_secret(word, &got, true);

            let asked: Vec<Got> = sup.got.lock().unwrap().iter().cloned().collect();
            let [look_up, mint, out] = asked.as_slice() else {
                panic!("{word}: {asked:#?}")
            };
            assert!(as_app(look_up) && look_up.method == "GET", "{look_up:?}");
            assert!(as_app(mint) && mint.method == "POST", "{mint:?}");
            assert!(mint.target.contains("/77/"), "acme/web's: {}", mint.target);
            let read = |text: &[u8]| serde_json::from_slice::<serde_json::Value>(text).unwrap();
            assert_eq!(read(&mint.body), read(body.as_bytes()), "{word}");
            assert_eq!(out.method, method);
            let token = format!("Bearer {MINTED}1");
            assert_eq!(out.header("authorization"), Some(token.as_bytes()));
        }
    }
}

/// Each word has a token of its own: none of the four serves another, though
/// all four are kept, and none serves another factory, a bound of version 1
/// that spells the word's list, or a raw ask.
#[tokio::test]
async fn a_kept_token_serves_its_own_word_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let carried = |sup: &Fake| {
        let last = forwarded(sup).pop().expect("a request went out");
        String::from_utf8(last.header("authorization").unwrap().to_vec()).unwrap()
    };
    let acme = minting_issues("acme/web");
    let words = ["session", "full", "cycle-lend", "cycle-issues"];
    for round in ["minted", "kept"] {
        for (n, word) in words.iter().enumerate() {
            let got = send_a(&run, &adapter_v2(&acme, word, FAR)).await;
            assert_eq!(status_of(&got), 200, "{round} {word}: {got}");
            let own = format!("Bearer {MINTED}{}", n + 1);
            assert_eq!(carried(&sup), own, "{round} {word}");
        }
        assert!(round == "minted" || mints(&sup).len() == words.len());
    }
    let sent = forwarded(&sup).len();
    for (word, list) in SUPERVISOR {
        let pairs: Vec<String> = list.iter().map(|(n, l)| format!("{n}:{l}")).collect();
        let bound = format!("Tehas-Permissions: {}\r\n", pairs.join(" "));
        let one = request("GET", "adapter", &acme, &bound, "", FAR);
        refused_with(&send_a(&run, &one).await, "permissions", word);
        refused_with(&send_a(&run, &raw(word)).await, "scope", word);
    }
    assert_eq!(forwarded(&sup).len(), sent, "a refused ask went out");
    assert_eq!(mints(&sup).len(), words.len(), "a refused ask was minted");
    let beta = adapter_v2(&minting_issues("beta/web"), "cycle-lend", FAR);
    let got = send_as(&run, "b", &beta).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(carried(&sup), format!("Bearer {MINTED}5"), "beta's own");
}

/// The other rules of the listener hold for the two words as they do for
/// `session`: another repository, a host the entry does not name, the App's
/// own row, a query that is not a released one or is on another project, and
/// a method that is not taken are refused alike, with nothing minted.
#[tokio::test]
async fn the_two_words_open_no_road_that_session_does_not() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let entry = shipped();
    let mut rows = entry.reach.exact.iter().filter(|r| r.method == "POST");
    let row = rows
        .find(|r| r.methods.iter().any(|m| m == "credentials.mint"))
        .expect("the mint's row");
    let mint = format!("{}{}", shipped_api(), row.path.replace("{grant}", "77"));
    let released = released_text("Repository");
    for word in ["session", "cycle-lend", "cycle-issues"] {
        let scope = format!("Tehas-Scope: {word}\r\n");
        let own = issues_of("acme/web");
        for (what, ask, status, said) in [
            (
                "another repository",
                adapter_v2(&issues_of("acme/other"), word, FAR),
                403,
                "repository",
            ),
            (
                "another host",
                adapter_v2("elsewhere.test/items", word, FAR),
                403,
                "destination",
            ),
            (
                "the App's row",
                request_v2("POST", "adapter", &mint, &scope, "{}", FAR),
                403,
                "repository",
            ),
            (
                "a query of its own",
                stored("acme/web", word, "query Repository { viewer { login } }"),
                403,
                "unknown-query",
            ),
            (
                "a query on another project",
                stored("acme/other", word, &released),
                403,
                "board",
            ),
            (
                "a method not taken",
                request_v2("OPTIONS", "adapter", &own, &scope, "", FAR),
                400,
                "protocol",
            ),
        ] {
            let got = send_a(&run, &ask).await;
            assert_eq!(status_of(&got), status, "{what} by {word}: {got}");
            let heard = header_of(&got, UPSTREAM_ERROR);
            assert_eq!(heard, Some(said), "{what} by {word}: {got}");
        }
    }
    nothing_left(&sup, "a road that session does not have");
}

/// An installation that lacks one permission of a word, or holds it at a
/// lower level, is a `403` with `permissions`: GitHub is asked for the grant
/// and for no token, neither a narrower nor a wider one. An installation that
/// grants the list and no more is enough.
#[tokio::test]
async fn an_installation_short_of_the_list_is_minted_nothing_in_its_place() {
    let answered = async |word: &str, grants: Vec<(&'static str, &'static str)>| {
        let grants = Goes::Grants(Vec::leak(grants));
        let sup = fake("supplier", github(grants)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let ask = adapter_v2(&minting_issues("acme/web"), word, FAR);
        (send_a(&run, &ask).await, sup)
    };
    for (word, list) in SUPERVISOR {
        for (n, (name, level)) in list.iter().enumerate() {
            let mut without = list.to_vec();
            without.remove(n);
            let mut short = vec![(format!("no {name}"), without)];
            if *level == "write" {
                let mut lower = list.to_vec();
                lower[n].1 = "read";
                short.push((format!("{name} read alone"), lower));
            }
            for (what, grants) in short {
                let (got, sup) = answered(word, grants).await;
                refused_with(&got, "permissions", &format!("{word}, {what}"));
                assert_eq!(sup.got.lock().unwrap().len(), 1, "{word}, {what}");
                assert!(mints(&sup).is_empty(), "{word}, {what}");
            }
        }
        let (got, sup) = answered(word, list.to_vec()).await;
        assert_eq!(status_of(&got), 200, "{word}, just granted: {got}");
        assert_eq!(mints(&sup), [of_repo("web", list)], "{word}");
    }
}

/// A token that GitHub says reaches more than the word's list is not used.
#[tokio::test]
async fn a_token_wider_than_the_word_is_not_used() {
    for (word, _) in SUPERVISOR {
        let sup = fake("supplier", github(Goes::Wider)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let ask = adapter_v2(&minting_issues("acme/web"), word, FAR);
        let got = send_a(&run, &ask).await;
        assert_eq!(status_of(&got), 502, "{word}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{got}");
        assert!(forwarded(&sup).is_empty(), "{word}: it was sent on");
    }
}

/// The lists of the factory's own entry, as this repository carries it, are
/// the gateway's for every word the two share, so a pull that brings another
/// list turns this red. The agent's differs on purpose: the factory's writes
/// pull requests and the gateway's reads them. The entry names neither
/// `cycle-lend` nor `cycle-issues` now, so neither is compared here until it
/// does: their lists are held by the literal tests of the two repositories.
#[test]
fn the_factorys_entry_spells_the_same_lists() {
    let entry = shipped();
    let grants = entry.reach.exact.iter().filter_map(|r| r.grants.as_ref());
    let mut shared = BTreeSet::new();
    for (word, theirs) in grants.flatten().filter(|(word, _)| *word != "agent") {
        let Some(ours) = list_of(word) else { continue };
        let ours: BTreeMap<String, String> = ours
            .iter()
            .map(|(name, level)| ((*name).to_owned(), level.word().to_owned()))
            .collect();
        assert_eq!(&ours, theirs, "{word}");
        shared.insert(word.as_str());
    }
    for word in ["files", "full", "read", "session"] {
        assert!(shared.contains(word), "the entry no longer spells {word}");
    }
}
