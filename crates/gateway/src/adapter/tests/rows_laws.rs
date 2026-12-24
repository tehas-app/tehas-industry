//! The laws of what a row of the rows file may ask, over the listener as
//! the product plans it and the shipped entry. A row of the workshop keeps
//! its key in a container, so these laws ask as one who holds that key:
//! no raw token, no version 1, and its own project alone. Client a is the
//! factory acme-web, b a row of the host and c a row of the workshop.

use super::super::shown::Script;
use super::board_laws::{board_body, persisted_target, released_text};
use super::mint_laws::{
    CLIENT_ID, CLIENT_SECRET, GOOD_SIGNIN_V2, Goes, MINTED, SETTINGS_REPO, USER_TOKEN, adapter_v2,
    add_factory, code_host_root, forwarded, github, have_read, holds_no_secret, industry_toml,
    mints, of_repo, of_web, own_project, request_v2, send_as, shipped_api, shipped_persisted,
    shipped_settings, show, signin_v2, start_shipped_as, start_shipped_reading,
    start_shipped_saying, start_shipped_shown, start_signing_at, webflow,
};
use super::*;
use port_site::entry::SHIPPED_LIST;

/// The rows of a file, each as (client letter, place, row id, repository).
pub(super) type Placed<'a> = (&'a str, &'a str, &'a str, &'a str);

const HOST: Placed = ("b", "host", "0000abcd", "beta/web");
const WORKSHOP: Placed = ("c", "workshop", "0000beef", "acme/web");

/// The rows file of `rows` written into the folder of `run`, each row at
/// its place, and read.
pub(super) fn place(run: &Running, rows: &[Placed]) {
    let rows: Vec<serde_json::Value> = rows
        .iter()
        .map(|(letter, place, id, repository)| {
            serde_json::json!({
                "id": id,
                "place": place,
                "repository": repository,
                "spki": [hex_pin(letter)],
            })
        })
        .collect();
    let file = serde_json::json!({"api": 1, "rows": rows, "factories": []});
    std::fs::write(run.dir.join("rows.json"), file.to_string()).unwrap();
    run.live.refresh();
    // A law may leave the settings broken: that is said, and is no word of
    // the rows file.
    let said = run.live.said();
    let rows = said.filter(|why| !why.starts_with("the factories' pins stay"));
    assert_eq!(rows, None, "the rows file reads");
}

/// A fake supplier and a listener of the shipped entry before it, with the
/// two rows at their places.
async fn start_placed() -> (Fake, Running) {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    place(&run, &[HOST, WORKSHOP]);
    (sup, run)
}

/// The raw mint route of version 2 asking `scope`.
pub(super) fn raw(scope: &str) -> String {
    format!(
        "POST /v2/mint/{scope} HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-m\r\n\
         Tehas-Deadline: {FAR}\r\nConnection: close\r\n\r\n"
    )
}

/// The raw mint of version 1, with the session's list as its bound.
fn cycle_of_the_session() -> String {
    format!(
        "POST /v1/mint/cycle HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-c\r\n\
         Tehas-Deadline: {FAR}\r\n\
         Tehas-Permissions: contents:write pull_requests:write issues:read\r\n\
         Connection: close\r\n\r\n"
    )
}

/// Nothing was asked of the supplier, neither a mint nor a forward.
#[track_caller]
pub(super) fn nothing_left(sup: &Fake, what: &str) {
    assert!(sup.got.lock().unwrap().is_empty(), "{what}: a request left");
}

/// `got` is a `403` of the word `word` with no token in it.
#[track_caller]
pub(super) fn refused_with(got: &str, word: &str, what: &str) {
    assert_eq!(status_of(got), 403, "{what}: {got}");
    assert_eq!(header_of(got, UPSTREAM_ERROR), Some(word), "{what}: {got}");
    holds_no_secret(what, got, true);
}

/// A row of the workshop is taken by its pin, bound as that row of that
/// place, and its name is on its line; its key is refused in the handshake
/// once the row is out of the file.
#[tokio::test]
async fn a_row_of_the_workshop_is_taken_and_stands_as_its_row() {
    let (_sup, run) = start_placed().await;
    let bound = run.live.bound(&pin_of("c")).expect("the row's pin stands");
    assert_eq!(bound.factory, "industry:0000beef");
    assert_eq!(bound.repo, "acme/web");
    assert!(bound.row && bound.workshop, "a row of the workshop");
    let host = run.live.bound(&pin_of("b")).expect("the host's row stands");
    assert!(host.row && !host.workshop, "a row of the host");
    let factory = run.live.bound(&pin_of("a")).expect("the factory stands");
    assert!(!factory.row && !factory.workshop, "a factory is no row");

    let target = format!("{}{}/issues", shipped_api(), own_project());
    let got = send_as(&run, "c", &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let l = lines(&run.records, 1).await;
    assert_eq!(l[0].0.factory, "industry:0000beef");

    place(&run, &[HOST]);
    refused_in_handshake(
        &send(
            run.addr,
            client(&[&version::TLS13], Some("c"), ALPN_H1),
            &adapter_v2(&target, "read", FAR),
        )
        .await,
    );
}

/// A row of the workshop is handed no token at all, and its refusal takes
/// no minute: a factory's own raw mints of the same scopes go right after.
#[tokio::test]
async fn a_row_of_the_workshop_is_given_no_raw_token() {
    let (sup, run) = start_placed().await;
    for scope in ["session", "read", "full", "files"] {
        let got = send_as(&run, "c", &raw(scope)).await;
        refused_with(&got, "scope", scope);
    }
    nothing_left(&sup, "a raw ask of the workshop");
    for scope in ["session", "read"] {
        let got = send_a(&run, &raw(scope)).await;
        assert_eq!(status_of(&got), 200, "the factory's {scope}: {got}");
        assert!(got.contains(MINTED), "the factory's {scope}: {got}");
    }
}

/// The agent's word is minted for a row of the workshop, on both roads that
/// ask by a word, a path of the API and a stored query: the code and the
/// changes read and not written, the tickets written, on its one repository.
/// A factory and a row of the host are refused it on both, with nothing
/// asked of the supplier.
#[tokio::test]
async fn agent_is_minted_for_a_row_of_the_workshop_alone() {
    let path = format!("{}{}/issues", shipped_api(), own_project());
    let query = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let headers = "Tehas-Scope: agent\r\nContent-Type: application/json\r\n";
    let roads = [
        ("a path", adapter_v2(&path, "agent", FAR)),
        (
            "a stored query",
            request_v2("POST", "adapter", &persisted_target(), headers, &query, FAR),
        ),
    ];
    for (road, ask) in &roads {
        // A supplier of its own each, so no token of the other road is kept.
        let (sup, run) = start_placed().await;
        place(&run, &[("b", "host", "0000abcd", "acme/web"), WORKSHOP]);
        for letter in ["a", "b"] {
            let got = send_as(&run, letter, ask).await;
            refused_with(&got, "scope", &format!("{road} of {letter}"));
        }
        nothing_left(&sup, road);
        let got = send_as(&run, "c", ask).await;
        assert_eq!(status_of(&got), 200, "{road} of the workshop: {got}");
        assert_eq!(
            mints(&sup),
            [of_web(&[
                ("contents", "read"),
                ("issues", "write"),
                ("pull_requests", "read"),
                ("metadata", "read"),
                ("actions", "read"),
                ("checks", "read"),
                ("statuses", "read"),
            ])],
            "{road}"
        );
        assert_eq!(forwarded(&sup).len(), 1, "{road}: one request went out");
    }
}

/// The agent's token is handed to nobody: the raw mint refuses its word to
/// a factory, a row of the host, and a row of the workshop, the settings
/// repository's too.
#[tokio::test]
async fn agent_is_never_raw() {
    let (sup, run) = start_placed().await;
    for rows in [
        vec![HOST, WORKSHOP],
        vec![("c", "workshop", "0000beef", SETTINGS_REPO)],
        vec![("b", "host", "0000abcd", SETTINGS_REPO)],
    ] {
        place(&run, &rows);
        for letter in rows.iter().map(|r| r.0).chain(["a"]) {
            let got = send_as(&run, letter, &raw("agent")).await;
            refused_with(&got, "scope", &format!("{letter} beside {rows:?}"));
        }
    }
    nothing_left(&sup, "a raw ask of the agent's word");
}

/// A row of the host is handed `read`, which the creation of a factory
/// asks, and no token that writes; its refusal takes no minute either. The
/// files reads are not its own where it is no row of the settings repository.
#[tokio::test]
async fn a_host_row_is_given_read_raw_and_no_more() {
    let (sup, run) = start_placed().await;
    place(&run, &[("b", "host", "0000abcd", "acme/web")]);
    for scope in ["session", "full", "files"] {
        let got = send_as(&run, "b", &raw(scope)).await;
        refused_with(&got, "scope", scope);
    }
    nothing_left(&sup, "a raw ask that writes");
    let got = send_as(&run, "b", &raw("read")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(got.contains("\"scope\":\"read\""), "{got}");
    let got = send_a(&run, &raw("session")).await;
    assert_eq!(status_of(&got), 200, "the factory's session: {got}");
}

/// The host's row of a repository whose files the settings have the host read
/// is handed them, though a factory works on that repository too: the code
/// read, and nothing else, of that one repository. The factory itself, the
/// workshop's row of the same repository and the host's row of another are
/// refused, with nothing asked of the supplier.
#[tokio::test]
async fn a_host_row_is_given_the_files_reads_the_settings_have_it_read() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let skills = ["Acme/Web"];
    let run = start_shipped_reading(sup.addr, None, SHIPPED_LIST, None, &[], None, &skills).await;
    place(&run, &[("b", "host", "0000abcd", "acme/other"), WORKSHOP]);
    for letter in ["a", "b", "c"] {
        let got = send_as(&run, letter, &raw("files")).await;
        refused_with(&got, "scope", letter);
    }
    nothing_left(&sup, "the files reads of no row that the settings name");
    place(&run, &[("b", "host", "0000abcd", "acme/web"), WORKSHOP]);
    let got = send_as(&run, "b", &raw("files")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(got.contains("\"scope\":\"files\""), "{got}");
    assert!(got.contains("\"name\":\"acme/web\""), "{got}");
    assert_eq!(mints(&sup), [of_web(&[("contents", "read")])]);
    assert!(forwarded(&sup).is_empty(), "the mint and nothing else");
    for scope in ["session", "full"] {
        let got = send_as(&run, "b", &raw(scope)).await;
        refused_with(&got, "scope", scope);
    }
}

/// The settings repository's row in the workshop is handed the files reads,
/// which keep its checkout, and no other token.
#[tokio::test]
async fn the_settings_row_of_the_workshop_is_given_the_files_reads_alone() {
    let (sup, run) = start_placed().await;
    place(&run, &[("c", "workshop", "0000beef", SETTINGS_REPO)]);
    for scope in ["session", "read", "full"] {
        let got = send_as(&run, "c", &raw(scope)).await;
        refused_with(&got, "scope", scope);
    }
    nothing_left(&sup, "a raw ask beside the files reads");
    let got = send_as(&run, "c", &raw("files")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(got.contains("\"scope\":\"files\""), "{got}");
}

/// The gateway serves the workshop the factories that `[workshop] factories`
/// names. A row of the workshop for another factory is refused each word, on
/// a path, in a stored query and raw, and a person's request, with nothing
/// asked of the supplier. That factory's own certificate and the host's row
/// of its repository are served as those of a factory that is shown.
#[tokio::test]
async fn a_row_of_the_workshop_is_served_for_a_factory_it_shows() {
    let api = shipped_api();
    let issues = format!("{api}{}/issues", own_project());
    let query = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let words = ["full", "session", "read", "agent"];
    let roads = |word: &str| {
        let headers = format!("Tehas-Scope: {word}\r\nContent-Type: application/json\r\n");
        let stored = persisted_target();
        [
            adapter_v2(&issues, word, FAR),
            request_v2("POST", "adapter", &stored, &headers, &query, FAR),
        ]
    };
    let account =
        format!("Authorization: {PERSON_TOKEN}\r\nTehas-Port-Method: code-host.facts\r\n");
    let project = format!("{api}{}", own_project());
    let person = request_v2("GET", "person", &project, &account, "", FAR);
    for shown in ["acme-web", "beta-web"] {
        let sup = fake("supplier", github(Goes::Minted)).await;
        // Two factories, acme-web and beta-web, and the workshop shows one.
        let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
            add_factory(conf, "beta-web", "beta/web");
            show(conf, &[shown]);
        })
        .await;
        place(&run, &[("b", "host", "0000abcd", "acme/web"), WORKSHOP]);
        for word in words.iter().chain(&["files"]) {
            refused_with(&send_as(&run, "c", &raw(word)).await, "scope", word);
        }
        nothing_left(&sup, "a raw ask of the workshop");
        let asks = words.iter().flat_map(|word| roads(word));
        for ask in asks.chain([person.clone()]) {
            let got = send_as(&run, "c", &ask).await;
            if shown == "acme-web" {
                assert_eq!(status_of(&got), 200, "{ask}: {got}");
            } else {
                refused_with(&got, "scope", &ask);
            }
        }
        if shown == "acme-web" {
            assert_eq!(mints(&sup).len(), words.len(), "one token for each word");
        } else {
            nothing_left(&sup, "a row of a factory that is not shown");
        }
        for ask in [raw("session"), raw("read"), cycle_of_the_session()] {
            let got = send_a(&run, &ask).await;
            assert_eq!(status_of(&got), 200, "the factory, {shown} shown: {got}");
        }
        for (letter, word) in [
            ("a", "full"),
            ("a", "session"),
            ("a", "read"),
            ("b", "full"),
        ] {
            for ask in roads(word) {
                let got = send_as(&run, letter, &ask).await;
                assert_eq!(status_of(&got), 200, "{letter}, {shown} shown: {got}");
            }
        }
        let got = send_as(&run, "b", &raw("read")).await;
        assert_eq!(status_of(&got), 200, "the host's row, {shown} shown: {got}");
    }
}

/// One gateway, never started anew, over its settings as they change under
/// it, with the pins of the workshop's rows in the rows file all the while. A
/// row of a factory that `[workshop] factories` no longer names is refused
/// every word. Where the settings do not read, or name no factory, every row
/// of a project is, the annex's too, and the settings repository's row goes
/// on. Settings that read again serve what they name, a factory that was not
/// there at the start among them. A factory's own certificate is served
/// through all of it.
#[tokio::test]
async fn the_workshop_is_served_what_the_settings_show_now() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        add_factory(conf, "acme-shop", "acme/shop");
        show(conf, &["acme-web", "acme-shop"]);
    })
    .await;
    let conf = run.dir.join("settings");
    let annex = settings::view::annex::spec(settings::view::annex::NAME).expect("the annex");
    let (acme, shop) = (WORKSHOP, ("d", "workshop", "0000feed", "acme/shop"));
    // The settings repository's row takes a new id for each look at it, since
    // a raw mint comes once a minute for a row.
    let settings_row = |id: &'static str| ("e", "workshop", id, SETTINGS_REPO);
    place(&run, &[acme, shop, settings_row("00000001")]);
    let read = |repo: &str, word: &str| {
        let own = own_project().replace("acme/web", repo);
        adapter_v2(&format!("{}{own}/issues", shipped_api()), word, FAR)
    };
    let served = async |letter: &str, repo: &str, when: &str| {
        for word in ["full", "session", "read", "agent"] {
            let got = send_as(&run, letter, &read(repo, word)).await;
            assert_eq!(status_of(&got), 200, "{when}: {repo} {word}: {got}");
        }
    };
    let refused = async |letter: &str, repo: &str, when: &str| {
        let before = sup.got.lock().unwrap().len();
        for word in ["full", "session", "read", "agent"] {
            let got = send_as(&run, letter, &read(repo, word)).await;
            refused_with(&got, "scope", &format!("{when}: {repo} {word}"));
        }
        for word in ["full", "session", "read", "agent", "files"] {
            let got = send_as(&run, letter, &raw(word)).await;
            refused_with(&got, "scope", &format!("{when}: {repo} raw {word}"));
        }
        let after = sup.got.lock().unwrap().len();
        assert_eq!(after, before, "{when}: {repo}: a request left");
    };
    // The factory's own certificate, and its three words.
    let own = async |when: &str| {
        for word in ["full", "session", "read"] {
            let got = send_a(&run, &read("acme/web", word)).await;
            assert_eq!(status_of(&got), 200, "{when}: the factory {word}: {got}");
        }
    };
    let files = async |when: &str| {
        let got = send_as(&run, "e", &raw("files")).await;
        assert_eq!(status_of(&got), 200, "{when}: {got}");
        refused_with(
            &send_as(&run, "e", &read(SETTINGS_REPO, "read")).await,
            "scope",
            when,
        );
    };

    served("c", "acme/web", "both shown").await;
    served("d", "acme/shop", "both shown").await;

    let when = "acme-web taken out";
    show(&conf, &["acme-shop"]);
    refused("c", "acme/web", when).await;
    served("d", "acme/shop", when).await;
    own(when).await;

    let when = "the last factory taken out";
    show(&conf, &[]);
    settings::load(&conf).expect_err("settings whose workshop names no factory");
    refused("c", "acme/web", when).await;
    refused("d", "acme/shop", when).await;
    own(when).await;
    files(when).await;

    let when = "both named again";
    show(&conf, &["acme-web", "acme-shop"]);
    served("c", "acme/web", when).await;
    served("d", "acme/shop", when).await;

    let toml = industry_toml(&conf);
    let whole = std::fs::read_to_string(&toml).unwrap();
    let of_annex = ("c", "workshop", "0000a22e", annex.repo);
    let (no_workshop, _) = whole.split_once("\n[workshop]\n").unwrap();
    let not_toml = format!("{whole}[workshop\n");
    for (when, text, id) in [
        ("settings that name no workshop", no_workshop, "00000002"),
        ("settings that do not read", &not_toml, "00000003"),
    ] {
        std::fs::write(&toml, text).unwrap();
        place(&run, &[acme, shop, settings_row(id)]);
        refused("c", "acme/web", when).await;
        refused("d", "acme/shop", when).await;
        own(when).await;
        files(when).await;
        place(&run, &[of_annex, shop]);
        refused("c", annex.repo, when).await;

        let when = format!("whole again after {when}");
        std::fs::write(&toml, &whole).unwrap();
        place(&run, &[acme, shop]);
        served("c", "acme/web", &when).await;
        served("d", "acme/shop", &when).await;
    }

    // `workshop create` writes the new row and its pin.
    let when = "a factory made while the gateway runs";
    let depot = ("e", "workshop", "0000cafe", "acme/depot");
    place(&run, &[acme, shop, depot]);
    refused("e", "acme/depot", "a pin alone").await;
    add_factory(&conf, "acme-depot", "acme/depot");
    show(&conf, &["acme-web", "acme-shop", "acme-depot"]);
    served("e", "acme/depot", when).await;
    served("c", "acme/web", when).await;
    own(when).await;
}

/// acme-web's `millwright.env` in the settings `conf`, naming `lines` after
/// its own.
pub(super) fn millwright_says(conf: &std::path::Path, lines: &str) {
    let at = conf.join("factories/acme-web/millwright.env");
    std::fs::write(at, format!("MW_FACTORY=acme-web\n{lines}")).unwrap();
}

/// A backlog and a component of acme-web, the factory's own repository
/// named once more, and a component with none.
pub(super) const NAMED: &str =
    "MW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"web=acme/web parts=Acme/Parts host=-\"\n";
const BACKLOG: Placed = ("c", "workshop", "0000beef", "acme/backlog");
const PARTS: Placed = ("d", "workshop", "0000feed", "acme/parts");

/// The asks of a row of the workshop on `repo`, by `word`: a read on a path,
/// a ticket written and a stored query.
fn verbs_of(repo: &str, word: &str) -> [(String, String); 3] {
    let api = shipped_api();
    let own = format!("{api}{}", own_project().replace("acme/web", repo));
    let (owner, name) = repo.split_once('/').unwrap();
    let headers = format!("Tehas-Scope: {word}\r\nContent-Type: application/json\r\n");
    let query = board_body(
        "Repository",
        &released_text("Repository"),
        &format!(r#"{{"owner":"{owner}","name":"{name}"}}"#),
    );
    [
        (
            format!("a read by {word}"),
            adapter_v2(&format!("{own}/issues"), word, FAR),
        ),
        (
            format!("a ticket by {word}"),
            request_v2(
                "POST",
                "adapter",
                &format!("{own}/issues"),
                &headers,
                "{}",
                FAR,
            ),
        ),
        (
            format!("a stored query by {word}"),
            request_v2(
                "POST",
                "adapter",
                &persisted_target(),
                &headers,
                &query,
                FAR,
            ),
        ),
    ]
}

/// Everything else a row of the workshop may send on `repo`: the words that
/// write code, each raw mint, a person, a request with no credential, the
/// App's question and a sign-in.
fn not_verbs_of(repo: &str) -> Vec<(String, String)> {
    let api = shipped_api();
    let own = format!("{api}{}", own_project().replace("acme/web", repo));
    let mut asks: Vec<(String, String)> = ["full", "session"]
        .iter()
        .flat_map(|word| verbs_of(repo, word))
        .collect();
    for word in ["full", "session", "read", "agent", "files"] {
        asks.push((format!("raw {word}"), raw(word)));
    }
    let account =
        format!("Authorization: {PERSON_TOKEN}\r\nTehas-Port-Method: code-host.facts\r\n");
    asks.extend([
        (
            "a person".to_owned(),
            request_v2("GET", "person", &own, &account, "", FAR),
        ),
        (
            "none".to_owned(),
            request_v2("GET", "none", &own, "", "", FAR),
        ),
        (
            "the App".to_owned(),
            raw("files").replacen("POST /v2/mint/files", "GET /v2/app", 1),
        ),
        ("a sign-in".to_owned(), signin_v2(GOOD_SIGNIN_V2)),
    ]);
    asks
}

/// The host's row of a plugin's repository is given the files reads while the
/// plugin is on, and may ask what the App is; every other ask is refused, with
/// nothing asked of the supplier. The factory it is on for is refused the
/// files, though its own repository be the plugin's. Once the entry is gone
/// the row asks of the App alone.
#[tokio::test]
async fn a_row_of_a_plugin_is_given_its_files_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let entry = |name: &str, repo: &str| {
        format!(
            "\n[[plugin]]\nname = {name:?}\nrepo = \"{}{repo}\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
            code_host_root(),
            "1".repeat(40)
        )
    };
    let was = std::cell::RefCell::default();
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        let toml = industry_toml(conf);
        let text = std::fs::read_to_string(&toml).unwrap();
        let on = entry("notes", "acme/backlog") + &entry("own", "acme/web");
        std::fs::write(&toml, format!("{text}{on}")).unwrap();
        was.replace((toml, text));
    })
    .await;
    place(&run, &[("b", "host", "0000abcd", "acme/backlog"), WORKSHOP]);
    for (what, ask) in not_verbs_of("acme/backlog") {
        if what == "raw files" || what == "the App" {
            continue;
        }
        refused_with(&send_as(&run, "b", &ask).await, "scope", &what);
    }
    refused_with(&send_as(&run, "a", &raw("files")).await, "scope", "factory");
    nothing_left(&sup, "a plugin's row");
    let got = send_as(&run, "b", &raw("files")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup), [of_repo("backlog", &[("contents", "read")])]);

    let (toml, text): (std::path::PathBuf, String) = was.into_inner();
    std::fs::write(toml, text).unwrap();
    for (what, ask) in not_verbs_of("acme/backlog") {
        let got = send_as(&run, "b", &ask).await;
        if what == "the App" {
            assert_ne!(header_of(&got, UPSTREAM_ERROR), Some("scope"), "{got}");
        } else {
            refused_with(&got, "scope", &what);
        }
    }
}

/// A git lock that a crash left stands before the first reading of the
/// settings: a command of the host still works on a factory's repository, by
/// the settings the gateway started with. It is refused a skill's files until
/// the settings can be read, and everything of a repository nothing names.
#[tokio::test]
async fn an_old_lock_at_the_start_leaves_the_host_its_factories() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        have_read(conf, &["acme/skills"]);
        let git = conf.parent().unwrap().join(".git");
        std::fs::create_dir(&git).unwrap();
        let lock = std::fs::File::create(git.join("index.lock")).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
        lock.set_modified(old).unwrap();
    })
    .await;
    let row = |repo| [("b", "host", "0000abcd", repo)];
    place(&run, &row("acme/web"));
    let got = send_as(&run, "b", &raw("read")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    for (repo, ask) in [("acme/skills", "files"), ("acme/notes", "read")] {
        place(&run, &row(repo));
        refused_with(&send_as(&run, "b", &raw(ask)).await, "scope", repo);
    }
}

/// The workshop's row of a repository that `MW_BACKLOG` or `MW_COMPONENTS`
/// of a factory the workshop shows names, and that is no project, is given
/// what the chat's verbs ask there and no more: the agent's word and `read`,
/// on a path and in a stored query, a token of that one repository each, the
/// code read and never written. Every other ask is refused, with nothing
/// asked of the supplier.
#[tokio::test]
async fn a_row_of_what_the_millwright_names_is_given_the_verbs_words_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        millwright_says(conf, NAMED);
    })
    .await;
    place(&run, &[BACKLOG, PARTS]);
    for (letter, _, _, repo) in [BACKLOG, PARTS] {
        for (what, ask) in not_verbs_of(repo) {
            let got = send_as(&run, letter, &ask).await;
            refused_with(&got, "scope", &format!("{repo}: {what}"));
        }
        nothing_left(&sup, repo);
        let before = mints(&sup).len();
        for word in ["agent", "read"] {
            for (what, ask) in verbs_of(repo, word) {
                let got = send_as(&run, letter, &ask).await;
                if what.starts_with("a ticket") && word == "read" {
                    // The road is open; the supplier is the one who says no.
                    assert_ne!(header_of(&got, UPSTREAM_ERROR), Some("scope"), "{got}");
                } else {
                    assert_eq!(status_of(&got), 200, "{repo}: {what}: {got}");
                }
            }
        }
        let (_, name) = repo.split_once('/').unwrap();
        let agent = of_repo(
            name,
            &[
                ("contents", "read"),
                ("issues", "write"),
                ("pull_requests", "read"),
                ("metadata", "read"),
                ("actions", "read"),
                ("checks", "read"),
                ("statuses", "read"),
            ],
        );
        let read = of_repo(
            name,
            &[
                ("contents", "read"),
                ("issues", "read"),
                ("pull_requests", "read"),
            ],
        );
        assert_eq!(mints(&sup)[before..], [agent, read], "{repo}");
        sup.got.lock().unwrap().clear();
    }
}

/// A pull that lands while a request of the workshop's row of
/// `acme/backlog` is judged does not leave the row unheld: before the pull
/// `MW_BACKLOG` names it, after it nothing does, and each question to what
/// the settings give the rows reads the next of the two. The row is judged
/// by one reading, so a word that writes code is refused, with nothing
/// asked of the supplier, wherever the pull lands.
#[tokio::test]
async fn a_pull_between_two_questions_leaves_no_row_unheld() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let script = Script::default();
    let shown = Shown::scripted(&script);
    let run = start_shipped_shown(
        sup.addr,
        None,
        SHIPPED_LIST,
        None,
        &[],
        None,
        (|_: &std::path::Path| {}, Some(shown)),
    )
    .await;
    place(&run, &[BACKLOG]);
    let (letter, _, _, repo) = BACKLOG;
    let projects = vec!["acme/web".to_owned()];
    let named = (projects.clone(), vec![repo.to_owned()]);
    let neither = (projects, Vec::new());
    for before in 0..4 {
        for word in ["full", "session"] {
            for (what, ask) in verbs_of(repo, word) {
                {
                    let mut script = script.lock().unwrap();
                    script.clear();
                    script.extend(std::iter::repeat_n(named.clone(), before));
                    script.extend(std::iter::repeat_n(neither.clone(), 8));
                }
                let got = send_as(&run, letter, &ask).await;
                let when = format!("the pull after {before} questions: {what}");
                refused_with(&got, "scope", &when);
            }
        }
    }
    nothing_left(&sup, repo);
}

/// One gateway, never started anew, as acme-web's `millwright.env` changes
/// under it. The workshop's row of a repository is given the verbs' words
/// while a setting names it, and refused every word once none does: when
/// `MW_BACKLOG` goes, when a value is of another shape, which names nothing,
/// and when the workshop no longer shows the factory. A setting that comes
/// back is served again with no restart, and a repository no setting names is
/// refused all the while.
#[tokio::test]
async fn a_row_of_what_the_millwright_names_goes_with_its_setting() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        add_factory(conf, "beta-web", "beta/web");
        show(conf, &["acme-web", "beta-web"]);
        millwright_says(conf, NAMED);
    })
    .await;
    let conf = run.dir.join("settings");
    let other: Placed = ("e", "workshop", "0000cafe", "acme/other");
    place(&run, &[BACKLOG, PARTS, other]);
    let served = async |(letter, _, _, repo): Placed<'_>, when: &str| {
        for word in ["agent", "read"] {
            let (what, ask) = &verbs_of(repo, word)[0];
            let got = send_as(&run, letter, ask).await;
            assert_eq!(status_of(&got), 200, "{when}: {repo}: {what}: {got}");
        }
    };
    let refused = async |(letter, _, _, repo): Placed<'_>, when: &str| {
        let before = sup.got.lock().unwrap().len();
        for word in ["agent", "read", "full", "session"] {
            for (what, ask) in verbs_of(repo, word) {
                let got = send_as(&run, letter, &ask).await;
                refused_with(&got, "scope", &format!("{when}: {repo}: {what}"));
            }
        }
        let after = sup.got.lock().unwrap().len();
        assert_eq!(after, before, "{when}: {repo}: a request left");
    };

    let when = "both named";
    served(BACKLOG, when).await;
    served(PARTS, when).await;
    refused(other, when).await;

    let when = "MW_BACKLOG taken out";
    millwright_says(&conf, "MW_COMPONENTS=parts=acme/parts\n");
    refused(BACKLOG, when).await;
    served(PARTS, when).await;

    let when = "a value of another shape";
    millwright_says(
        &conf,
        "MW_BACKLOG=backlog\nMW_COMPONENTS=parts=acme/parts\n",
    );
    refused(BACKLOG, when).await;
    refused(PARTS, when).await;

    let when = "both named again";
    millwright_says(&conf, NAMED);
    served(BACKLOG, when).await;
    served(PARTS, when).await;

    let when = "acme-web no longer shown";
    show(&conf, &["beta-web"]);
    refused(BACKLOG, when).await;
    refused(PARTS, when).await;
    refused(other, when).await;
}

/// One gateway, never started anew, over its settings as they change under
/// it, with the pins of the host's rows in the rows file all the while. The
/// host's row of a repository that the settings have the host read is handed
/// its files: one named while the gateway runs is, and one taken out is
/// refused. Where the settings do not read, every such row is, one that only
/// the broken settings name too, and the settings repository's row goes on.
/// Settings with no workshop have the host read as any others do.
#[tokio::test]
async fn the_host_is_given_the_files_the_settings_have_it_read_now() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let skills = ["acme/shop"];
    let run = start_shipped_reading(sup.addr, None, SHIPPED_LIST, None, &[], None, &skills).await;
    let conf = run.dir.join("settings");
    let (shop, depot) = ("acme/shop", "acme/depot");
    // Each look is by rows of new ids, since a raw mint comes once a minute
    // for a row.
    let ids = std::cell::Cell::new(0);
    let look = async |when: &str, read: &[&str]| {
        for repo in [shop, depot, SETTINGS_REPO] {
            ids.set(ids.get() + 1);
            let (id, beside) = (format!("{:08x}", ids.get()), format!("f{:07x}", ids.get()));
            let rows = [("b", "host", &*id, repo), ("c", "workshop", &*beside, repo)];
            place(&run, &rows);
            let before = sup.got.lock().unwrap().len();
            let got = send_as(&run, "b", &raw("files")).await;
            if repo == SETTINGS_REPO || read.contains(&repo) {
                assert_eq!(status_of(&got), 200, "{when}: {repo}: {got}");
                let (_, name) = repo.split_once('/').unwrap();
                let files = of_repo(name, &[("contents", "read")]);
                assert_eq!(mints(&sup).pop(), Some(files), "{when}: {repo}");
            } else {
                refused_with(&got, "scope", &format!("{when}: {repo}"));
                let after = sup.got.lock().unwrap().len();
                assert_eq!(after, before, "{when}: {repo}: a request left");
            }
            if repo != SETTINGS_REPO {
                let got = send_as(&run, "c", &raw("files")).await;
                refused_with(&got, "scope", &format!("{when}: the workshop's {repo}"));
            }
            refused_with(&send_a(&run, &raw("files")).await, "scope", when);
        }
    };
    look("at the start", &[shop]).await;
    have_read(&conf, &[shop, depot]);
    look("one more named", &[shop, depot]).await;
    have_read(&conf, &[depot]);
    look("the first taken out", &[depot]).await;

    let toml = industry_toml(&conf);
    have_read(&conf, &[shop, depot]);
    let both = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, format!("{both}[workshop\n")).unwrap();
    settings::load(&conf).expect_err("settings that do not read");
    look("settings that do not read", &[]).await;
    std::fs::write(&toml, &both).unwrap();
    look("whole again", &[shop, depot]).await;

    let (no_workshop, _) = both.split_once("\n[workshop]\n").unwrap();
    std::fs::write(&toml, no_workshop).unwrap();
    have_read(&conf, &[shop]);
    look("settings that name no workshop", &[shop]).await;
    have_read(&conf, &[]);
    look("none named", &[]).await;
}

/// The annex takes the workshop's reports in a repository of its own, which
/// no factory works on: its row is a project's, and is served as one.
#[tokio::test]
async fn the_annexs_row_of_the_workshop_is_no_settings_row() {
    let (sup, run) = start_placed().await;
    let annex = settings::view::annex::spec(settings::view::annex::NAME).expect("the annex");
    place(&run, &[("c", "workshop", "0000beef", annex.repo)]);
    let own = own_project().replace("acme/web", annex.repo);
    let read = adapter_v2(&format!("{}{own}/issues", shipped_api()), "read", FAR);
    let got = send_as(&run, "c", &read).await;
    assert_ne!(header_of(&got, UPSTREAM_ERROR), Some("scope"), "{got}");
    let asked = sup.got.lock().unwrap().len();
    assert_eq!(asked, 1, "the App's installation there is asked for: {got}");
}

/// The same row's forwarding road is shut, for the files word too: its key is
/// in a container, and what is written to that repository is loaded by root
/// on the host. No read, write, stored query or download goes out on it, and
/// no question about the App and no sign-in is made. The host's own row of
/// that repository goes on as it was.
#[tokio::test]
async fn the_settings_row_of_the_workshop_forwards_nothing() {
    let (sup, run) = start_placed().await;
    place(
        &run,
        &[
            ("b", "host", "0000abcd", SETTINGS_REPO),
            ("c", "workshop", "0000beef", SETTINGS_REPO),
        ],
    );
    let api = shipped_api();
    let own = format!("{api}{}", own_project().replace("acme/web", SETTINGS_REPO));
    let change = |scope: &str, verb, path: &str| {
        let headers = format!("Tehas-Scope: {scope}\r\nContent-Type: application/json\r\n");
        request_v2(verb, "adapter", path, &headers, "{}", FAR)
    };
    let mut asks = vec![
        (
            "the App",
            raw("files").replacen("POST /v2/mint/files", "GET /v2/app", 1),
        ),
        ("a sign-in", signin_v2(GOOD_SIGNIN_V2)),
        ("none", request_v2("GET", "none", &own, "", "", FAR)),
    ];
    let persisted = format!("{api}{}", shipped_persisted().path);
    for scope in ["full", "session", "read", "files"] {
        asks.extend([
            ("a read", adapter_v2(&format!("{own}/issues"), scope, FAR)),
            (
                "a file",
                change(scope, "PUT", &format!("{own}/contents/a-file")),
            ),
            ("a ticket", change(scope, "POST", &format!("{own}/issues"))),
            ("a stored query", change(scope, "POST", &persisted)),
        ]);
    }
    for (what, text) in &asks {
        refused_with(&send_as(&run, "c", text).await, "scope", what);
    }
    nothing_left(&sup, "the workshop's settings row");
    let read = adapter_v2(&format!("{own}/issues"), "read", FAR);
    let got = send_as(&run, "b", &read).await;
    assert_eq!(status_of(&got), 200, "the host's row: {got}");
}

/// A row speaks version 2 alone, whatever its place: version 1 would hand
/// it the session's token and forward `person` and `none` to any project
/// without the reach. A factory's version 1 is served as before.
#[tokio::test]
async fn a_row_speaks_version_two_alone() {
    let (sup, run) = start_placed().await;
    let api = shipped_api();
    let other = own_project().replace("acme", "gamma");
    let plain = port_site::entry::adapter(
        SHIPPED_LIST,
        port_site::entry::SHIPPED_PIN,
        port_site::entry::SHIPPED_WORLD,
    )
    .expect("the shipped entry reads")
    .origins
    .into_iter()
    .find(|o| !o.credential)
    .expect("the entry names an origin of no credential")
    .host;
    let asks = [
        ("the mint", cycle_of_the_session()),
        ("a person", person_get(&format!("{api}{other}/issues"))),
        ("none", none_get(&format!("{plain}/any/path"))),
        (
            "the adapter",
            request(
                "GET",
                "adapter",
                &format!("{api}{}/issues", own_project()),
                "Tehas-Permissions: issues:read\r\n",
                "",
                FAR,
            ),
        ),
    ];
    for letter in ["b", "c"] {
        for (what, text) in &asks {
            let got = send_as(&run, letter, text).await;
            refused_with(&got, "version", &format!("{what} of {letter}"));
        }
    }
    nothing_left(&sup, "version 1 of a row");
    let got = send_a(&run, &cycle_of_the_session()).await;
    assert_eq!(status_of(&got), 200, "the factory's version 1: {got}");
}

/// A row of the workshop reaches its one project: the project of another
/// row is refused, though that row stands in the same file, and nothing is
/// minted for it.
#[tokio::test]
async fn a_row_of_the_workshop_reaches_its_one_project() {
    let (sup, run) = start_placed().await;
    let api = shipped_api();
    let theirs = own_project().replace("acme", "beta");
    let got = send_as(
        &run,
        "c",
        &adapter_v2(&format!("{api}{theirs}/issues"), "read", FAR),
    )
    .await;
    refused_with(&got, "repository", "another row's project");
    let got = send_as(
        &run,
        "c",
        &request_v2(
            "PATCH",
            "adapter",
            &format!("{api}{theirs}/issues/1"),
            "Tehas-Scope: full\r\nContent-Type: application/json\r\n",
            "{}",
            FAR,
        ),
    )
    .await;
    refused_with(&got, "repository", "a write to another row's project");
    nothing_left(&sup, "another row's project");
    let own = format!("{api}{}/issues", own_project());
    let got = send_as(&run, "c", &adapter_v2(&own, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(forwarded(&sup).len(), 1, "its own project alone");
}

/// A sign-in belongs to industry's App and to no project: the row of a
/// factory that acts as an App of its own trades a person's code. The
/// factory's own certificate does not: the codes of its people are its own
/// App's, which the gateway's client cannot trade.
#[tokio::test]
async fn a_row_signs_a_person_in_though_its_factory_has_an_app_of_its_own() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let web = webfake(webflow()).await;
    let root = format!("http://{}", web.addr);
    // Client c is solo-web of solo/web, the factory of its own App.
    let run = start_signing_at(sup.addr, Some((CLIENT_ID, CLIENT_SECRET)), &root).await;
    place(&run, &[("d", "workshop", "0000beef", "solo/web")]);
    let got = send_as(&run, "c", &signin_v2(GOOD_SIGNIN_V2)).await;
    assert_eq!(status_of(&got), 503, "the factory: {got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("own-app"), "{got}");
    assert!(web.got.lock().unwrap().is_empty(), "no code is spent");
    let got = send_as(&run, "d", &signin_v2(GOOD_SIGNIN_V2)).await;
    assert_eq!(status_of(&got), 200, "the workshop's row: {got}");
    assert!(got.contains(USER_TOKEN), "the workshop's row: {got}");
    assert_eq!(web.got.lock().unwrap().len(), 1, "one exchange");
}

/// The files root's writer refuses are files this reader refuses: the two
/// read one table, so a file the writer takes never stops the listener.
#[test]
fn what_the_writer_takes_the_gateway_takes() {
    let table: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../provision/tests/fixtures/rows-refused.json"
    ))
    .unwrap();
    let dir = testing::TestDir::new("gateway-rows-refused");
    let file = dir.path().join("rows.json");
    let read = |text: &str| {
        std::fs::write(&file, text).unwrap();
        let base = Pins::from([([0xcc; 32], acme())]);
        let by_factory = BTreeMap::from([("acme-web".to_owned(), acme())]);
        LivePins::new(base, by_factory, Some(file.clone()))
    };
    assert_eq!(table["settings"], "c".repeat(64));
    let good = table["good"].as_str().unwrap();
    let live = read(good).expect("the good file is taken");
    assert!(live.stands(&[0xdd; 32]) && live.stands(&[0xee; 32]));
    let refused = table["refused"].as_array().unwrap();
    assert!(refused.len() >= 14, "{}", refused.len());
    for case in refused {
        let (from, to) = (case["from"].as_str().unwrap(), case["to"].as_str().unwrap());
        assert!(good.contains(from), "{from}");
        assert!(read(&good.replace(from, to)).is_err(), "{}", case["why"]);
    }
}

/// A gateway that runs, on a settings folder of its own whose acme-web the
/// laws give other pins, and the rows file root writes after each pull.
pub(super) struct Pulled {
    pub(super) dir: testing::TestDir,
    live: Arc<LivePins>,
    /// The listener, for a law that connects to it.
    ready: Option<Ready>,
}

impl Pulled {
    pub(super) fn new(pins: &[[u8; 32]]) -> Pulled {
        let dir = testing::TestDir::new("gateway-pulled-pins");
        let at = dir.join("settings");
        shipped_settings(&at);
        add_factory(&at, "beta-web", "beta/web");
        settle(&at, pins, None);
        std::fs::create_dir(dir.join("adapter")).unwrap();
        let ready = ready_at(&dir);
        let live = Arc::clone(&ready.live);
        live.refresh();
        Pulled {
            dir,
            live,
            ready: Some(ready),
        }
    }

    /// The listener served, at the address it answers.
    async fn serve(&mut self) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve(self.ready.take().unwrap(), listener));
        addr
    }

    pub(super) fn settings(&self) -> PathBuf {
        self.dir.join("settings")
    }

    fn rows(&self) -> PathBuf {
        self.dir.join("adapter/rows.json")
    }

    /// The rows file's folder with `mode`: with none, nobody but root may
    /// look into it.
    fn folder(&self, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(self.dir.join("adapter"), mode).unwrap();
    }

    /// One pull: the settings change, and root writes the rows file anew.
    fn pull(&self, pins: &[[u8; 32]]) {
        settle(&self.settings(), pins, None);
        self.rows_anew();
    }

    /// The rows file as root's writer leaves it: another file each time,
    /// also where its text is the same.
    fn rows_anew(&self) {
        self.rows_written();
        self.live.refresh();
    }

    /// As [`Pulled::rows_anew`], with nobody who looks at it.
    pub(super) fn rows_written(&self) {
        let beside = self.dir.join("rows.json.new");
        write_rows(&beside, &[("c", "0000beef", "acme/other")], &[]);
        std::fs::rename(&beside, self.rows()).unwrap();
    }

    /// Git's lock on the checkout, as a run that goes on now holds it.
    fn lock(&self) -> (PathBuf, std::fs::File) {
        let git = self.settings().join(".git");
        std::fs::create_dir_all(&git).unwrap();
        let lock = git.join("index.lock");
        let held = std::fs::File::create(&lock).unwrap();
        (lock, held)
    }

    /// Whether `pin` stands once the pause of a read that did not go well is
    /// over and the next look came.
    fn after_the_pause(&self, pin: &[u8; 32]) -> bool {
        self.live.wait();
        self.live.refresh();
        self.live.stands(pin)
    }
}

/// The listener of the settings and the rows file that a [`Pulled`] has in
/// `dir`.
pub(super) fn ready_at(dir: &Path) -> Ready {
    let at = dir.join("settings");
    let s = settings::load(&at).unwrap_or_else(|p| panic!("{:?}", p.0));
    let setup = Setup {
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        rows: Some(dir.join("adapter/rows.json")),
        ..Setup::of(&s, |_| None).unwrap()
    };
    let setup = setup.with_settings(&s, &at, None);
    setup.ready(&dir.join("records.jsonl")).unwrap()
}

/// The settings at `at` with `pins` as acme-web's, or with none named, and
/// with `origins` as its `adapter_origins`, where it has any.
pub(super) fn settle(at: &Path, pins: &[[u8; 32]], origins: Option<&BTreeMap<String, bool>>) {
    settle_of(at, "acme-web", pins, origins);
}

/// As [`settle`], for the factory `name`.
fn settle_of(at: &Path, name: &str, pins: &[[u8; 32]], origins: Option<&BTreeMap<String, bool>>) {
    let at = at.join(settings::factory_file(name));
    let text = std::fs::read_to_string(&at).unwrap();
    let kept = text
        .lines()
        .filter(|l| !l.starts_with("adapter_spki") && !l.starts_with("adapter_origins"));
    let mut lines: Vec<String> = kept.map(str::to_owned).collect();
    if !pins.is_empty() {
        let hex = |p: &[u8; 32]| p.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let pins: Vec<String> = pins.iter().map(hex).collect();
        lines.insert(0, format!("adapter_spki = {pins:?}"));
    }
    if let Some(origins) = origins {
        let one = |(host, credential): (&String, &bool)| {
            format!("{{ origin = \"https://{host}\", credential = {credential} }}")
        };
        let all: Vec<String> = origins.iter().map(one).collect();
        lines.insert(0, format!("adapter_origins = [{}]", all.join(", ")));
    }
    std::fs::write(&at, lines.join("\n")).unwrap();
}

const NOW: [u8; 32] = [0x41; 32];
const NEXT: [u8; 32] = [0x42; 32];

/// The settings give the factories' pins while the gateway runs: after a
/// pull, one that is out of them is served no more, and one that came in is.
#[test]
fn a_pull_changes_the_factories_pins_with_no_restart() {
    let run = Pulled::new(&[NOW]);
    assert!(run.live.admits(&NOW) && !run.live.admits(&NEXT));
    run.pull(&[NOW, NEXT]);
    assert!(run.live.admits(&NOW) && run.live.admits(&NEXT), "both");
    run.pull(&[NEXT]);
    assert!(!run.live.admits(&NOW), "the pin that went is served still");
    assert!(run.live.admits(&NEXT));
    run.pull(&[]);
    assert!(!run.live.admits(&NEXT), "no pin is named any more");
    assert!(run.live.stands(&pin_of("c")), "the rows stand all along");
}

/// Settings that do not load, and settings that git's lock says are between
/// two states, change no pin, and the log says why once: the pins stay as the
/// last good read gave them, and the rows are taken all the same. They are
/// read again after a pause with no other word of a pull.
#[test]
fn settings_that_cannot_be_read_keep_the_factories_pins_and_are_read_again() {
    for (broken, says) in [(true, "do not load"), (false, "a git run changes them now")] {
        let run = Pulled::new(&[NOW]);
        let toml = industry_toml(&run.settings());
        let good = std::fs::read_to_string(&toml).unwrap();
        settle(&run.settings(), &[NEXT], None);
        let lock = if broken {
            std::fs::write(&toml, "no settings").unwrap();
            None
        } else {
            Some(run.lock().0)
        };
        run.rows_anew();
        assert!(run.live.admits(&NOW) && !run.live.admits(&NEXT), "{says}");
        assert!(run.live.stands(&pin_of("c")), "{says}: the rows are taken");
        let said = run.live.said().expect("the reason is said");
        assert!(said.contains(says), "{said}");
        assert!(run.after_the_pause(&NOW), "{says}: still");
        assert_eq!(run.live.log(), [said], "said once");
        std::fs::write(&toml, &good).unwrap();
        lock.iter().for_each(|l| std::fs::remove_file(l).unwrap());
        run.live.refresh();
        assert!(run.live.stands(&NOW), "{says}: the pause is not over");
        assert!(!run.after_the_pause(&NOW), "{says}: read again");
        assert!(run.live.stands(&NEXT));
        assert_eq!(run.live.said(), None);
        let log = run.live.log();
        assert_eq!(log.len(), 2, "{log:#?}");
        assert!(log[1].contains("were read"), "{log:#?}");
    }
}

/// A lock that a git run left behind holds no pin: once it is older than any
/// run, the settings beside it are read.
#[test]
fn a_lock_left_behind_does_not_keep_the_pins() {
    let run = Pulled::new(&[NOW]);
    let (_, held) = run.lock();
    settle(&run.settings(), &[], None);
    run.rows_anew();
    assert!(run.after_the_pause(&NOW), "a run goes on");
    let old = std::time::SystemTime::now() - Duration::from_secs(120);
    held.set_modified(old).unwrap();
    assert!(!run.after_the_pause(&NOW));
    assert_eq!(run.live.said(), None);
}

/// A pull counts though nothing connects before the settings break: the
/// listener looks at the rows file by itself, again and again.
#[tokio::test]
async fn a_pull_counts_with_no_connection_before_the_next_one() {
    let mut run = Pulled::new(&[pin_of("a")]);
    let addr = run.serve().await;
    // The first pull may be what the first look sees; the second is not.
    for pins in [vec![pin_of("a"), NEXT], vec![]] {
        settle(&run.settings(), &pins, None);
        run.rows_written();
        for _ in 0..150 {
            if run.live.stands(&NEXT) != pins.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(run.live.stands(&pin_of("a")), !pins.is_empty());
    }
    std::fs::write(industry_toml(&run.settings()), "no settings").unwrap();
    let as_a = || client(&[&version::TLS13], Some("a"), ALPN_H1);
    refused_in_handshake(&send(addr, as_a(), GOOD).await);
    run.rows_written();
    refused_in_handshake(&send(addr, as_a(), GOOD).await);
}

/// Settings that name a pin a row has: the rows stay as they were, and the
/// pin stays the row's. The factories' other pins go as the settings have
/// them: one that is out of them is served no more, one that is another
/// factory's now is served as that one, and one that is new waits.
#[test]
fn a_pin_out_of_the_settings_goes_also_where_the_rows_are_refused() {
    let (row, moved) = (pin_of("c"), [0x43; 32]);
    let run = Pulled::new(&[NOW, moved]);
    run.rows_anew();
    let of_row = run.live.bound(&row).unwrap();
    assert!(of_row.row);
    settle(&run.settings(), &[row], None);
    settle_of(&run.settings(), "beta-web", &[moved, NEXT], None);
    run.rows_anew();
    let said = run.live.said().expect("the refusal is said");
    assert!(said.contains("while the settings give it too"), "{said}");
    assert!(said.contains("a new pin of the settings waits"), "{said}");
    assert!(!run.live.stands(&NOW), "the pin is out of the settings");
    assert_eq!(run.live.bound(&row), Some(of_row.clone()), "the row's");
    assert_eq!(run.live.bound(&moved).unwrap().factory, "beta-web");
    assert!(!run.live.stands(&NEXT), "a new pin waits for the rows");
    // The row's pin leaves the settings again: it is the row's all along,
    // also while the rows file does not read.
    settle(&run.settings(), &[], None);
    std::fs::write(run.rows(), "no rows").unwrap();
    run.live.refresh();
    let said = run.live.said().expect("the refusal is said");
    assert!(said.contains("does not read"), "{said}");
    assert_eq!(run.live.bound(&row), Some(of_row.clone()));
    run.rows_written();
    assert!(run.after_the_pause(&NEXT));
    assert_eq!(run.live.bound(&row), Some(of_row));
    assert_eq!(run.live.said(), None);
}

/// Connections do not have settings read that were just read: where the
/// settings do not load, and where the rows are refused, one read serves all
/// that come before the pause is over.
#[test]
fn many_looks_in_a_broken_state_read_the_settings_once() {
    for broken in [true, false] {
        let run = Pulled::new(&[NOW]);
        if broken {
            std::fs::write(industry_toml(&run.settings()), "no settings").unwrap();
        } else {
            settle(&run.settings(), &[pin_of("c")], None);
        }
        let before = run.live.reads();
        run.rows_written();
        for _ in 0..40 {
            run.live.refresh();
            assert!(!run.live.admits(&NEXT));
        }
        assert_eq!(run.live.reads(), before + 1, "broken: {broken}");
        run.live.wait();
        for _ in 0..40 {
            run.live.refresh();
        }
        assert_eq!(run.live.reads(), before + 2, "broken: {broken}");
    }
}

/// As above, with looks that come while the read is still under way: the
/// pause begins before the read, so they read nothing.
#[test]
fn looks_at_the_same_time_read_broken_settings_once() {
    let run = Pulled::new(&[NOW]);
    std::fs::write(industry_toml(&run.settings()), "no settings").unwrap();
    run.rows_anew();
    run.live.wait();
    let before = run.live.reads();
    let (resume, slow) = held_read(&run, &run.settings());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| run.live.refresh());
        }
    });
    let during = run.live.reads();
    resume.send(()).unwrap();
    slow.join().unwrap();
    assert_eq!(during, before + 1);
    assert_eq!(run.live.reads(), before + 1);
}

/// Keys that nobody pinned have the rows read, and that stops no read of
/// the settings that is under way: the pin that went out of them goes.
#[test]
fn an_unknown_key_does_not_stop_a_read_of_the_settings() {
    let run = Pulled::new(&[NOW]);
    let (lock, _) = run.lock();
    settle(&run.settings(), &[], None);
    run.rows_anew();
    assert!(run.live.stands(&NOW), "git holds the settings");
    std::fs::remove_file(lock).unwrap();
    run.live.wait();
    let (resume, slow) = held_read(&run, &run.settings());
    assert!(!run.live.admits(&NEXT));
    resume.send(()).unwrap();
    slow.join().unwrap();
    assert!(!run.live.stands(&NOW));
    assert_eq!(run.live.said(), None);
}

/// A rows file in a folder that the gateway may not enter is not taken for
/// one that is gone. The rows stay as they were, a pin that left the
/// settings goes, and nothing that was refused before is let in. The log
/// says it once, and once more when it is over.
#[test]
fn rows_that_cannot_be_looked_at_stay_and_let_nothing_new_in() {
    let run = Pulled::new(&[NOW]);
    run.rows_anew();
    run.rows_written();
    run.folder(0o000);
    settle(&run.settings(), &[NEXT], None);
    run.live.refresh();
    for _ in 0..3 {
        assert!(run.live.stands(&pin_of("c")), "the row stays");
        assert!(!run.live.admits(&NOW), "the pin is out of the settings");
        assert!(!run.live.admits(&NEXT), "a new pin waits");
        assert!(!run.live.admits(&pin_of("d")), "a key nobody pinned");
        run.live.wait();
        run.live.refresh();
    }
    let log = run.live.log();
    assert_eq!(log.len(), 1, "{log:#?}");
    for part in ["cannot be looked at", "ermission denied", "waits until"] {
        assert!(log[0].contains(part), "{log:#?}");
    }
    run.folder(0o755);
    assert!(run.after_the_pause(&NEXT) && run.live.stands(&pin_of("c")));
    assert!(!run.live.admits(&NOW) && !run.live.admits(&pin_of("d")));
    assert_eq!(run.live.log().len(), 2);
    assert_eq!(run.live.said(), None);
}

/// The look itself tells the two apart: where no rows file stood and its
/// folder is closed then, that is a change, and the settings are read.
#[test]
fn a_folder_that_closes_is_no_missing_rows_file() {
    let run = Pulled::new(&[NOW]);
    assert_eq!(run.live.said(), None, "no file is no fault");
    settle(&run.settings(), &[NEXT], None);
    run.live.refresh();
    assert!(run.live.stands(&NOW), "no word of a pull");
    run.folder(0o000);
    run.live.refresh();
    run.folder(0o755);
    let said = run.live.said().expect("the reason is said");
    assert!(said.contains("cannot be looked at"), "{said}");
    assert!(!run.live.stands(&NOW) && !run.live.stands(&NEXT));
}

/// A read of `run`'s pins on a thread of its own, held after it read `path`:
/// the word that lets it go, and the thread.
fn held_read(
    run: &Pulled,
    path: &Path,
) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (entered, resume) = tls::plant_read_pause(path);
    let live = Arc::clone(&run.live);
    let slow = std::thread::spawn(move || live.refresh());
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the read reached its pause");
    (resume, slow)
}

/// Settings whose files move while they are loaded are not taken: the read
/// is made again after the pause, and gives what stands then.
#[test]
fn settings_that_move_while_they_are_loaded_are_read_again() {
    let run = Pulled::new(&[NOW]);
    run.rows_written();
    let (resume, slow) = held_read(&run, &run.settings());
    settle(&run.settings(), &[NEXT], None);
    resume.send(()).unwrap();
    slow.join().unwrap();
    assert!(!run.after_the_pause(&NOW) && run.live.stands(&NEXT));
}

/// A pull that lands while the rows are read has the settings read again
/// with them.
#[test]
fn a_pull_during_a_read_has_the_settings_read_again() {
    let run = Pulled::new(&[NOW]);
    run.rows_written();
    let (resume, slow) = held_read(&run, &run.rows());
    settle(&run.settings(), &[NEXT], None);
    run.rows_written();
    resume.send(()).unwrap();
    slow.join().unwrap();
    assert!(!run.live.stands(&NOW) && run.live.stands(&NEXT));
}

/// A read that did not get the settings and ends last undoes nothing of a
/// good one that came between.
#[test]
fn a_failed_read_that_ends_last_leaves_the_good_one() {
    let run = Pulled::new(&[NOW]);
    let toml = industry_toml(&run.settings());
    let good = std::fs::read_to_string(&toml).unwrap();
    settle(&run.settings(), &[NEXT], None);
    std::fs::write(&toml, "no settings").unwrap();
    run.rows_written();
    let (resume, slow) = held_read(&run, &run.settings());
    std::fs::write(&toml, good).unwrap();
    run.live.refresh();
    assert!(!run.live.stands(&NOW) && run.live.stands(&NEXT));
    resume.send(()).unwrap();
    slow.join().unwrap();
    assert!(!run.live.stands(&NOW) && run.live.stands(&NEXT));
    assert_eq!(run.live.said(), None);
}

/// A connection whose pin becomes another factory's before its request comes
/// is ended with no answer: it is neither the one nor the other.
#[tokio::test]
async fn a_pin_that_becomes_another_factorys_ends_the_connection() {
    let mut run = Pulled::new(&[pin_of("a")]);
    let records = run.ready.as_ref().unwrap().records.clone();
    let addr = run.serve().await;
    let mut tls = connect_with(addr, "a").await;
    settle(&run.settings(), &[], None);
    settle_of(&run.settings(), "beta-web", &[pin_of("a")], None);
    run.rows_written();
    tls.write_all(GOOD.as_bytes()).await.unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(5)).await;
    assert!(!got.contains("HTTP/"), "an answer came: {got:.200}");
    assert!(closed, "the connection stayed open");
    assert_eq!(run.live.bound(&pin_of("a")).unwrap().factory, "beta-web");
    let text = std::fs::read_to_string(&records).unwrap_or_default();
    assert_eq!(text, "", "a line was written");
}

/// A key nobody pinned has the rows read again, never the settings: a
/// stranger's connection is no pull.
#[test]
fn a_strangers_key_has_no_settings_read() {
    let run = Pulled::new(&[NOW]);
    run.rows_anew();
    settle(&run.settings(), &[NEXT], None);
    assert!(!run.live.admits(&NEXT), "no pull came yet");
    assert!(run.live.admits(&NOW));
}
