//! The laws of the board: the `POST` a factory sends to the persisted
//! document of the entry (tehas-app/tehas-industry#3096). The body is
//! read once, within a bound, and must be one JSON object naming a
//! released query of the entry exactly: `query`, `operationName` and
//! `variables` each there once, the sha256 of the text the entry's own
//! for that name, `query` the first word of the text, and every variable
//! holding the factory's own project alone — the reach's own rule
//! holding a search to it. What stands goes out byte for byte with the
//! factory's minted token. Every other shape is refused with `403` and
//! the word `board` — on a tree without the rule a `POST` to that
//! address dies with the word `repository`, so every refusal law is red
//! there, and so is every law of this file — and nothing of a refused
//! body is written anywhere or sent.

use super::mint_laws::{
    Goes, MINTED, forwarded, github, request_v2, seen_bytes, shipped_api, shipped_persisted,
    start_shipped, start_shipped_with, written,
};
use super::*;

/// The released Repository query, byte for byte as the release composes
/// it; the shipped entry names its hash.
const REPOSITORY: &str = "query Repository($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { databaseId nameWithOwner } }";
/// The released SearchCount query, whole.
const SEARCH_COUNT: &str =
    "query SearchCount($q: String!) { search(type: ISSUE, query: $q, first: 0) { issueCount } }";
/// The released Viewer query, whole.
const VIEWER: &str = "query Viewer { viewer { login databaseId } }";
/// A mutation text: no name may ever let it through, and a fixture entry
/// that names this mutation alone is what the mutation law stands on.
const MUTATION: &str =
    "mutation AddLabel($id: ID!) { addLabel(input: {labelableId: $id}) { label { name } } }";
/// The sha256 of [`MUTATION`], as an entry that named it would hold it.
const MUTATION_HASH: &str = "77b648f8c38690a3bdd23a99df1bd760c73c20d9b8d75baa0c689430bd908d86";

/// The body of a board request: the three fields the host composes, the
/// text `query` under the name `name`, and `variables` whole.
fn board_body(name: &str, query: &str, variables: &str) -> String {
    format!(r#"{{"query":"{query}","operationName":"{name}","variables":{variables}}}"#)
}

/// A factory's `POST` of `body` with its scope word, to the address
/// `target`.
fn board_post(target: &str, body: &str) -> String {
    request_v2(
        "POST",
        "adapter",
        target,
        "Tehas-Scope: read\r\nContent-Type: application/json\r\n",
        body,
        FAR,
    )
}

/// The persisted address of the shipped entry, on its api host: every
/// law aims here and types no path of its own.
fn persisted_target() -> String {
    format!("{}{}", shipped_api(), shipped_persisted().path)
}

/// The one refusal of the board: `403`, the word the board names, and
/// nothing minted or sent. `why` says what the body was.
#[track_caller]
fn refused_board(got: &str, sup: &Fake, why: &str) {
    assert_eq!(status_of(got), 403, "{why}: {got}");
    assert_eq!(
        header_of(got, UPSTREAM_ERROR),
        Some("board"),
        "{why}: {got}"
    );
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "{why}: nothing minted or sent"
    );
}

/// One whole read over the board: a released query enters the real
/// listener at the persisted address, stands on the entry's own hash,
/// mints with the factory's App and leaves for the wire byte for byte as
/// it was read, with the factory's token alone.
#[tokio::test]
async fn a_released_query_walks_the_persisted_address_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("Repository", REPOSITORY, r#"{"owner":"acme","name":"web"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(out[0].method, "POST", "a query rides as a POST");
    assert_eq!(
        out[0].target,
        shipped_persisted().path,
        "to the persisted document, whole"
    );
    assert_eq!(out[0].body, body.as_bytes(), "the bytes exactly as read");
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token of that factory, and nothing of its own"
    );
    assert_eq!(out[0].header("host"), Some(shipped_api().as_bytes()));
    let lines = lines(&run.records, 1).await;
    let (seen, _) = &lines[0];
    assert_eq!(seen.status, 200, "the line of the request that left");
    assert_eq!(seen.class.as_deref(), Some("adapter"));
    assert_eq!(
        seen.path.as_deref(),
        Some(shipped_persisted().path.as_str()),
        "the path without its query"
    );
}

/// A search of the own project passes the reach's own rule and rides out
/// whole: the search string holds the repository, so the board lets the
/// query go as the released host composed it.
#[tokio::test]
async fn a_search_over_the_own_project_walks_the_persisted_address_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body(
        "SearchCount",
        SEARCH_COUNT,
        r#"{"q":"repo:acme/web is:open"}"#,
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(out[0].body, body.as_bytes(), "the bytes exactly as read");
}

/// A batch is not one query: the body must be one object, so an array of
/// them is refused and nothing leaves the listener.
#[tokio::test]
async fn a_batch_body_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let got = send_a(&run, &board_post(&persisted_target(), r#"[{"query":"x"}]"#)).await;
    refused_board(&got, &sup, "a batch is not one query");
}

/// A text with one byte changed is no longer the text the entry hashed:
/// the hash is the whole of what the name stands for, and a near miss is
/// refused.
#[tokio::test]
async fn a_text_with_one_byte_changed_from_the_released_one_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let altered = REPOSITORY.replacen("databaseId", "database1d", 1);
    assert_ne!(altered, REPOSITORY, "one byte stands changed");
    let body = board_body("Repository", &altered, r#"{"owner":"acme","name":"web"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a near miss is no released text");
}

/// The name of one released query carrying the text of another is the
/// pair the entry never made: refused, whatever either text alone is.
#[tokio::test]
async fn a_released_name_carrying_the_text_of_another_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("Repository", VIEWER, "{}");
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "the pair the entry never named");
}

/// A fourth field is one too many: the host composes exactly the three,
/// and a body that names anything beside them is refused.
#[tokio::test]
async fn a_field_more_than_the_three_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = format!(
        r#"{{"query":"{REPOSITORY}","operationName":"Repository","variables":{{"owner":"acme","name":"web"}},"extra":1}}"#
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a field beside the three");
}

/// A field named twice is two fields wearing one name: the host writes
/// each exactly once, and a body that brings one twice is refused — a
/// plain parse would merge the pair and let the second answer for both.
#[tokio::test]
async fn a_field_named_twice_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = format!(
        r#"{{"query":"{REPOSITORY}","query":"{REPOSITORY}","operationName":"Repository","variables":{{}}}}"#
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a field that comes twice");
}

/// A variable naming another owner names another project: the factory
/// speaks for its own repository alone, whoever the body would have it
/// ask.
#[tokio::test]
async fn a_variable_naming_another_owner_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("Repository", REPOSITORY, r#"{"owner":"beta","name":"web"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "an owner beside the factory's own");
}

/// A search over another project fails the reach's own rule: the scope
/// qualifier must name the factory's repository, and one that names
/// another is refused though the text and name are the released pair.
#[tokio::test]
async fn a_search_over_another_project_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body(
        "SearchCount",
        SEARCH_COUNT,
        r#"{"q":"repo:beta/web is:open"}"#,
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a search over another project");
}

/// Any string of the locator shape holds the own project: a bare
/// `owner/name` value beside any key names a project, and one that is
/// not the factory's is refused.
#[tokio::test]
async fn a_locator_of_another_project_in_a_variable_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("Repository", REPOSITORY, r#"{"note":"beta/widgets"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a locator of another project");
}

/// A body over the bound is refused whole: the listener reads the body
/// once and within the bound, and one past it never reaches the wire.
#[tokio::test]
async fn a_body_over_the_bound_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let pad = "x".repeat(64 * 1024);
    let body = board_body("Repository", REPOSITORY, &format!(r#"{{"pad":"{pad}"}}"#));
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a body past the bound");
}

/// A named mutation is still a mutation: the entry's own names are only
/// queries, and the first word of the text says what the text is. The
/// fixture entry names this mutation alone, so the pair of name and text
/// stands while the text itself is refused.
#[tokio::test]
async fn a_mutation_named_by_the_entry_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let mut operations = BTreeMap::new();
    operations.insert("AddLabel".to_owned(), MUTATION_HASH.to_owned());
    let run = start_shipped_with(sup.addr, Some(Arc::new(operations))).await;
    let body = board_body("AddLabel", MUTATION, r#"{"id":"LA_1"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a mutation is no query, named or not");
}

/// A name the entry does not carry names no released query: the entry is
/// the only one asked, and it says nothing of that name.
#[tokio::test]
async fn a_name_no_operation_of_the_entry_names_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("NoSuchQuery", REPOSITORY, "{}");
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a name no operation of the entry carries");
}

/// The persisted address takes no query: a key on the target is not the
/// address the entry names, and the request is refused whole.
#[tokio::test]
async fn a_query_key_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let target = format!("{}?x=1", persisted_target());
    let body = board_body("Repository", REPOSITORY, r#"{"owner":"acme","name":"web"}"#);
    let got = send_a(&run, &board_post(&target, &body)).await;
    refused_board(&got, &sup, "a query key on the persisted address");
}

/// A refused body leaves nothing: the marker it holds stands in no line
/// of the records and in no byte the fake saw, and nothing of it reached
/// the wire — the body is read to be judged, never to be kept.
#[tokio::test]
async fn a_refused_board_body_leaves_no_record_and_reaches_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = r#"[{"marker":"s3cr3t-board-marker-4f7a","query":"x"}]"#;
    let got = send_a(&run, &board_post(&persisted_target(), body)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("board"));
    assert!(
        !written(&run).contains("s3cr3t-board-marker-4f7a"),
        "no record holds a byte of it"
    );
    assert!(
        !seen_bytes(&sup).contains("s3cr3t-board-marker-4f7a"),
        "the wire never saw it"
    );
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}
