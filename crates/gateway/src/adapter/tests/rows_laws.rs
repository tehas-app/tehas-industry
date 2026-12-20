//! The laws of what a row of the rows file may ask, over the listener as
//! the product plans it and the shipped entry. A row of the workshop keeps
//! its key in a container, so these laws ask as one who holds that key:
//! no raw token, no version 1, and its own project alone. Client a is the
//! factory acme-web, b a row of the host and c a row of the workshop.

use super::mint_laws::{
    CLIENT_ID, CLIENT_SECRET, GOOD_SIGNIN_V2, Goes, MINTED, SETTINGS_REPO, USER_TOKEN, adapter_v2,
    forwarded, github, holds_no_secret, own_project, request_v2, send_as, shipped_api,
    shipped_persisted, signin_v2, start_shipped_as, start_signing_at, webflow,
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
    assert_eq!(run.live.said(), None, "the rows file reads");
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
fn raw(scope: &str) -> String {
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
fn nothing_left(sup: &Fake, what: &str) {
    assert!(sup.got.lock().unwrap().is_empty(), "{what}: a request left");
}

/// `got` is a `403` of the word `word` with no token in it.
#[track_caller]
fn refused_with(got: &str, word: &str, what: &str) {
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
