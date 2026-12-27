//! The laws of the board: the `POST` a factory sends to the persisted
//! document of the entry (tehas-app/tehas-industry#3096). The body is
//! the kind the entry speaks — `application/json`, `identity` alone as
//! its encoding — and comes whole on the shared reader, under the same
//! bound as every other request's. It must be one JSON object naming a
//! released query of the entry exactly: `query`, `operationName` and
//! `variables` each there once, the sha256 of the text the entry's own
//! for that name, `query` the first word of the text, and every variable
//! holding the factory's own project alone — the reach's own rule
//! holding a search to it. The variables are read as the host makes
//! them: numbers, bools, nulls and lists are the host's own, and no
//! paged query dies for its first cursor. What stands goes out byte for
//! byte with the factory's minted token. Every other shape is refused —
//! with `403` and the word `board` or `unknown-query`, or the shared
//! reader's own refusal —
//! on a tree without the rule a `POST` to that address dies with the
//! word `repository`, so every law of this file is red there, and
//! nothing of a refused body is written anywhere or sent.

use super::mint_laws::{
    Goes, MINTED, forwarded, github, request_v2, seen_bytes, shipped_api, shipped_operations,
    shipped_over, shipped_persisted, soon, start_shipped, start_shipped_with, written,
};
use super::*;
use sha2::{Digest, Sha256};

/// A mutation text: no name may ever let it through, and a fixture entry
/// that names this mutation alone is what the mutation law stands on.
const MUTATION: &str =
    "mutation AddLabel($id: ID!) { addLabel(input: {labelableId: $id}) { label { name } } }";
/// The sha256 of [`MUTATION`], as an entry that named it would hold it.
const MUTATION_HASH: &str = "77b648f8c38690a3bdd23a99df1bd760c73c20d9b8d75baa0c689430bd908d86";
/// The variables as the host of the factory makes them for a released
/// query of the instance: its own project by both spellings, its own
/// search string, and the kinds a real page carries — a number, a bool,
/// a first cursor that is a null, and a list. The word in the list of
/// states is made up: the board reads the shape the host carries, never
/// the states themselves, so a made-up word does the very same.
const HOST_VARIABLES: &str = r#"{"owner":"acme","name":"web","q":"repo:acme/web is:open","first":25,"cursor":null,"draft":true,"states":["a-state"]}"#;

/// The released text of `name` from the operations file of the release
/// the vendored pin names: read by name, and its sha256 must be the hash
/// the entry's own map holds for that name before a byte of it is sent.
/// The laws hold no text of GitHub's: the next released table moves them
/// by itself.
pub(super) fn released_text(name: &str) -> String {
    let released: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("board-operations.json"))
            .expect("the released operations stand"),
    )
    .expect("the released operations read");
    let list = released["operations"]
        .as_array()
        .expect("the operations list");
    let found = list
        .iter()
        .find(|op| op["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("{name}: the release names no such operation"));
    let text = found["text"].as_str().expect("an operation text");
    let hex: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let held = shipped_operations()
        .get(name)
        .unwrap_or_else(|| panic!("{name}: the entry carries no such operation"))
        .clone();
    assert_eq!(hex, held, "{name}: the text is the entry's own");
    text.to_owned()
}

/// The body as the wire spells it, before any parse: the fields of
/// `fields` in the order given, each pair written as the caller spells
/// it — a field given twice is written twice — and the whole closed into
/// one object. The law names its fields and their values; the writer
/// knows no name of its own.
fn raw_body(fields: &[(&str, &str)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("\"{name}\":{value}"))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// The body of a board request: the three fields the host composes, the
/// text `query` under the name `name`, and `variables` whole.
pub(super) fn board_body(name: &str, query: &str, variables: &str) -> String {
    let vars: serde_json::Value = serde_json::from_str(variables).expect("the variables read");
    serde_json::json!({"query": query, "operationName": name, "variables": vars}).to_string()
}

/// A factory's `POST` of `body` with its scope word, to the address
/// `target`, of the kind the entry speaks.
pub(super) fn board_post(target: &str, body: &str) -> String {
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
pub(super) fn persisted_target() -> String {
    format!("{}{}", shipped_api(), shipped_persisted().path)
}

/// The board's own refusal: `403`, the word the board names, and
/// nothing minted or sent. `why` says what the body was.
#[track_caller]
fn refused_board(got: &str, sup: &Fake, why: &str) {
    refused_by(got, sup, "board", why);
}

/// The refusal of a query this release's list does not hold: as
/// [`refused_board`], in its own word.
#[track_caller]
fn refused_unknown(got: &str, sup: &Fake, why: &str) {
    refused_by(got, sup, "unknown-query", why);
}

#[track_caller]
fn refused_by(got: &str, sup: &Fake, word: &str, why: &str) {
    assert_eq!(status_of(got), 403, "{why}: {got}");
    assert_eq!(header_of(got, UPSTREAM_ERROR), Some(word), "{why}: {got}");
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
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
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

/// Every operation the shipped entry names, with its released text and
/// variables as the host makes them — a number, a bool, a null cursor
/// and a list among them — walks the persisted address to the wire: the
/// board reads the whole shape the host composes and refuses none of the
/// release for the kinds its variables carry. The fixture is the
/// operations file of tehas-app/tehas-plugin-github@v2.0.0-beta.1,
/// the release the vendored pin names, byte for byte as that release
/// composes it, and the entry's map is its only authority: each text
/// must hash to the hash the entry holds for its name before a byte
/// of it is sent.
#[tokio::test]
async fn every_operation_of_the_shipped_entry_walks_the_persisted_address_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let released: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("board-operations.json"))
            .expect("the released operations stand"),
    )
    .expect("the released operations read");
    let entry = shipped_operations();
    let list = released["operations"]
        .as_array()
        .expect("the operations list");
    assert_eq!(
        list.len(),
        entry.len(),
        "the release and the entry name as many"
    );
    for op in list {
        let name = op["name"].as_str().expect("an operation name");
        let text = op["text"].as_str().expect("an operation text");
        let hex: String = Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let held = entry
            .get(name)
            .unwrap_or_else(|| panic!("{name}: the entry carries no such operation"));
        assert_eq!(hex, *held, "{name}: the text is the entry's own");
        let body = board_body(name, text, HOST_VARIABLES);
        let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
        assert_eq!(status_of(&got), 200, "{name}: {got}");
    }
    let out = forwarded(&sup);
    assert_eq!(
        out.len(),
        entry.len(),
        "one request of each released operation left for the wire"
    );
    assert!(
        out.iter()
            .all(|got| got.method == "POST" && got.target == shipped_persisted().path),
        "every one rode the persisted address as a POST"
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
        &released_text("SearchCount"),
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
    let body = format!("[{}]", raw_body(&[("query", "\"x\"")]));
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a batch is not one query");
}

/// A text with one byte changed is no longer the text the entry hashed:
/// the hash is the whole of what the name stands for, and a near miss is
/// refused.
#[tokio::test]
async fn a_text_with_one_byte_changed_from_the_released_one_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let repository = released_text("Repository");
    let altered = repository.replacen("databaseId", "database1d", 1);
    assert_ne!(altered, repository, "one byte stands changed");
    let body = board_body("Repository", &altered, r#"{"owner":"acme","name":"web"}"#);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_unknown(&got, &sup, "a near miss is no released text");
}

/// The name of one released query carrying the text of another is the
/// pair the entry never made: refused, whatever either text alone is.
#[tokio::test]
async fn a_released_name_carrying_the_text_of_another_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body("Repository", &released_text("Viewer"), "{}");
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_unknown(&got, &sup, "the pair the entry never named");
}

/// A fourth field is one too many: the host composes exactly the three,
/// and a body that names anything beside them is refused.
#[tokio::test]
async fn a_field_more_than_the_three_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let repository = format!("\"{}\"", released_text("Repository"));
    let body = raw_body(&[
        ("query", repository.as_str()),
        ("operationName", "\"Repository\""),
        ("variables", r#"{"owner":"acme","name":"web"}"#),
        ("extra", "1"),
    ]);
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
    let repository = format!("\"{}\"", released_text("Repository"));
    let body = raw_body(&[
        ("query", repository.as_str()),
        ("query", repository.as_str()),
        ("operationName", "\"Repository\""),
        ("variables", "{}"),
    ]);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a field that comes twice");
}

/// A key doubled inside the variables is one key wearing its name twice:
/// the shared reader keeps both times it came, and the board refuses
/// them — a plain parse would merge the pair and let the second answer
/// for both, of a search among them.
#[tokio::test]
async fn a_doubled_key_inside_the_variables_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let search = format!("\"{}\"", released_text("SearchCount"));
    let body = raw_body(&[
        ("query", search.as_str()),
        ("operationName", "\"SearchCount\""),
        (
            "variables",
            r#"{"q":"repo:acme/web is:open","q":"repo:acme/web is:open"}"#,
        ),
    ]);
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a key that comes twice inside the variables");
}

/// A variable naming another owner names another project: the factory
/// speaks for its own repository alone, whoever the body would have it
/// ask.
#[tokio::test]
async fn a_variable_naming_another_owner_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"beta","name":"web"}"#,
    );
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
        &released_text("SearchCount"),
        r#"{"q":"repo:beta/web is:open"}"#,
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_board(&got, &sup, "a search over another project");
}

/// A body over the cap of a request is refused whole on the shared
/// reader, as it is for every other forwarded class: the listener reads
/// no further than the cap, and one past it never reaches the wire.
#[tokio::test]
async fn a_body_over_the_bound_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let pad = "x".repeat(64 * 1024);
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        &format!(r#"{{"pad":"{pad}"}}"#),
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    assert_eq!(status_of(&got), 400, "the shared reader of the body: {got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "a body past the cap minted nothing and sent nothing"
    );
}

/// A body that does not come is cut at its time like every other
/// request's: the read rides under the forward's own bound, and a body
/// that stalls past the deadline is answered with the deadline's refusal
/// and nothing ever leaves for the wire.
#[tokio::test]
async fn a_slow_body_on_the_persisted_address_is_cut_at_its_time() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let text = request_v2(
        "POST",
        "adapter",
        &persisted_target(),
        "Tehas-Scope: read\r\nContent-Type: application/json\r\n",
        &body,
        &soon(3),
    );
    // The head goes whole; the body comes half and then stands silent.
    let got = send_a(&run, &text[..text.len() - body.len() / 2]).await;
    assert_eq!(status_of(&got), 504, "cut at the deadline: {got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "a body cut at its time minted nothing and sent nothing"
    );
}

/// The adapter host names no kind on a stored query, and it is read as the
/// JSON it is: what leaves is the body as it came. A body that names none
/// is judged as one that does, so a changed text and a body that is no
/// JSON are refused, and so is a kind named twice, or a coding beside none.
#[tokio::test]
async fn a_released_query_that_names_no_kind_is_read_as_json_and_judged_alike() {
    let (sup, run) = shipped_over(Goes::Minted).await;
    let text = released_text("Repository");
    let own = r#"{"owner":"acme","name":"web"}"#;
    let good = board_body("Repository", &text, own);
    let post = |kind: &str, body: &str| {
        let extra = format!("Tehas-Scope: read\r\n{kind}");
        request_v2("POST", "adapter", &persisted_target(), &extra, body, FAR)
    };
    for (kind, body, why) in [
        ("", "not json".to_owned(), "no kind named, and no JSON"),
        (
            "",
            board_body("Repository", &text, r#"{"owner":"other","name":"web"}"#),
            "no kind named, and another owner's project",
        ),
        ("Content-Type:\r\n", good.clone(), "an empty kind"),
        (
            "Content-Type: application/json\r\nContent-Type: application/json\r\n",
            good.clone(),
            "a kind named twice",
        ),
        (
            "Content-Encoding: gzip\r\n",
            good.clone(),
            "no kind named, and a coding",
        ),
    ] {
        let got = send_a(&run, &post(kind, &body)).await;
        refused_board(&got, &sup, why);
    }
    let longer = board_body("Repository", &format!("{text} "), own);
    let got = send_a(&run, &post("", &longer)).await;
    refused_unknown(&got, &sup, "no kind named, and a text with one byte more");
    let got = send_a(&run, &post("", &good)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "the one good query left");
    assert_eq!(out[0].body, good.as_bytes(), "byte for byte");
}

/// The kind of the body is pinned by the gateway: a `Content-Type` of
/// anything beside `application/json` is refused unread, and so is a
/// body that would have to be inflated to be judged — only `identity`
/// of an encoding stands.
#[tokio::test]
async fn a_body_that_is_not_of_the_pinned_kind_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let foreign = request_v2(
        "POST",
        "adapter",
        &persisted_target(),
        "Tehas-Scope: read\r\nContent-Type: text/plain\r\n",
        &body,
        FAR,
    );
    let got = send_a(&run, &foreign).await;
    refused_board(&got, &sup, "a content type the entry does not speak");
    let inflated = request_v2(
        "POST",
        "adapter",
        &persisted_target(),
        "Tehas-Scope: read\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\n",
        &body,
        FAR,
    );
    let got = send_a(&run, &inflated).await;
    refused_board(
        &got,
        &sup,
        "a body that would have to be inflated to be judged",
    );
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

/// A listed text whose searches the rule can not read is no query of the
/// board: its own name and its own hash do not carry it past.
#[tokio::test]
async fn a_listed_text_whose_searches_do_not_read_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let texts = [
        "query Found { search(query: \"repo:beta/web\", type: ISSUE, first: 1) { total } }",
        "query Found($q: String! = \"repo:beta/web\") \
         { search(query: $q, type: ISSUE, first: 1) { total } }",
        "query Found($q: String!) { # all\n search(query: $q, type: ISSUE, first: 1) { total } }",
    ];
    for text in texts {
        let hash: String = Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let operations = BTreeMap::from([("Found".to_owned(), hash)]);
        let run = start_shipped_with(sup.addr, Some(Arc::new(operations))).await;
        let body = board_body("Found", text, "{}");
        let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
        refused_board(&got, &sup, text);
    }
}

/// A name the entry does not carry names no released query: the entry is
/// the only one asked, and it says nothing of that name.
#[tokio::test]
async fn a_name_no_operation_of_the_entry_names_is_refused() {
    let (sup, run) = shipped_over(Goes::Minted).await;
    let body = board_body("NoSuchQuery", &released_text("Repository"), "{}");
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    refused_unknown(&got, &sup, "a name no operation of the entry carries");
}

/// The word for an unknown query is said of a query whose form stands and
/// whose variables name no other project: a name or a text of no list with a
/// variable that names another, by itself or in a search, is no query, has a member too many
/// or a key twice, is the board's own refusal as it is for a released one.
#[tokio::test]
async fn an_unknown_query_off_the_project_or_of_a_wrong_form_is_the_boards() {
    let (sup, run) = shipped_over(Goes::Minted).await;
    let named = "query Newer($owner: String!, $name: String!) \
                 { repository(owner: $owner, name: $name) { id } }";
    let searching = "query Newer($q: String!) { search(query: $q, type: ISSUE, first: 1) \
                     { total } }";
    let own = r#"{"owner":"acme","name":"web"}"#;
    for (what, text, variables) in [
        ("another owner", named, r#"{"owner":"beta","name":"web"}"#),
        ("another name", named, r#"{"owner":"acme","name":"other"}"#),
        (
            "a map that names another",
            named,
            r#"{"owner":"acme","name":"web","in":{"repo":"other"}}"#,
        ),
        (
            "a search of another",
            searching,
            r#"{"q":"repo:beta/web is:issue"}"#,
        ),
        ("a search of all", searching, r#"{"q":"is:issue"}"#),
        ("a mutation", "mutation Newer { x }", own),
    ] {
        // Under a name of no list, and under a released one the text is not of.
        for name in ["Newer", "Repository"] {
            let body = board_body(name, text, variables);
            let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
            refused_board(&got, &sup, what);
        }
    }
    // The same texts on the own project are the queries nobody knows.
    for (text, variables) in [
        (named, own),
        (searching, r#"{"q":"repo:acme/web is:issue"}"#),
    ] {
        for name in ["Newer", "Repository"] {
            let body = board_body(name, text, variables);
            let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
            refused_unknown(&got, &sup, "a query of another release");
        }
    }
    let text = format!("{named:?}");
    let more = raw_body(&[
        ("query", text.as_str()),
        ("operationName", "\"Newer\""),
        ("variables", own),
        ("extensions", "{}"),
    ]);
    let got = send_a(&run, &board_post(&persisted_target(), &more)).await;
    refused_board(&got, &sup, "a member beside the three");
    let twice = raw_body(&[
        ("query", text.as_str()),
        ("operationName", "\"Newer\""),
        (
            "variables",
            r#"{"owner":"acme","owner":"acme","name":"web"}"#,
        ),
    ]);
    let got = send_a(&run, &board_post(&persisted_target(), &twice)).await;
    refused_board(&got, &sup, "a key twice");
}

/// The refusal of an unknown query is the same bytes whatever was asked,
/// and nothing of the request stands in it, in a record or on the wire: not
/// the name, not the text, not a variable.
#[tokio::test]
async fn the_refusal_of_an_unknown_query_holds_nothing_of_the_request() {
    let (sup, run) = shipped_over(Goes::Minted).await;
    let marked = board_body(
        "MarkerName4f7a",
        "query MarkerName4f7a($m: String) { markerText4f7a(m: $m) }",
        r#"{"m":"markerValue4f7a"}"#,
    );
    let plain = board_body("Other", "query Other { x }", "{}");
    let mut heard = Vec::new();
    for body in [&marked, &plain] {
        let got = send_a(&run, &board_post(&persisted_target(), body)).await;
        refused_unknown(&got, &sup, "a query nobody knows");
        assert!(!got.contains("4f7a"), "{got}");
        heard.push(body_of(&got).to_owned());
    }
    assert_eq!(heard[0], heard[1], "one fixed answer");
    let kept = lines(&run.records, 2).await;
    assert!(kept.iter().all(|(line, _)| line.status == 403));
    assert!(
        !written(&run).contains("4f7a"),
        "a record holds a byte of it"
    );
    assert!(!seen_bytes(&sup).contains("4f7a"), "the wire saw it");
}

/// The adapter host reads the word for an unknown query as it reads the
/// board's: one cause, where it knows neither word.
#[test]
fn the_host_reads_both_refusals_as_one() {
    use tehas_adapter_api::words::Cause;
    let cause = |word: &str| Cause::named(&[(UPSTREAM_ERROR.to_owned(), word.to_owned())]);
    assert_eq!(cause("unknown-query"), cause("board"));
    assert_eq!(cause("unknown-query"), Some(Cause::Other));
}

/// The persisted address takes no query: a key on the target is not the
/// address the entry names, and the request is refused whole.
#[tokio::test]
async fn a_query_key_on_the_persisted_address_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let target = format!("{}?x=1", persisted_target());
    let body = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let got = send_a(&run, &board_post(&target, &body)).await;
    refused_board(&got, &sup, "a query key on the persisted address");
}

/// A refused body leaves nothing: first one good query walks the board,
/// and its record line is seen to stand — the recorder is proven to
/// record before any law says there is none. Then the refused body's
/// marker stands in no line of the records and in no byte the fake saw,
/// and nothing of it reached the wire: the body is read to be judged,
/// never to be kept.
#[tokio::test]
async fn a_refused_board_body_leaves_no_record_and_reaches_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let good = board_body(
        "Repository",
        &released_text("Repository"),
        r#"{"owner":"acme","name":"web"}"#,
    );
    let got = send_a(&run, &board_post(&persisted_target(), &good)).await;
    assert_eq!(status_of(&got), 200, "the good query first: {got}");
    let kept = lines(&run.records, 1).await;
    assert_eq!(
        kept[0].0.status, 200,
        "the record line of the good query stands"
    );
    // The good query legitimately minted and sent: what the fake holds
    // now is the floor, and the refusal below may add nothing to it.
    let seen_by_the_good_query = sup.got.lock().unwrap().len();
    let body = format!(
        "[{}]",
        raw_body(&[
            ("marker", "\"s3cr3t-board-marker-4f7a\""),
            ("query", "\"x\""),
        ])
    );
    let got = send_a(&run, &board_post(&persisted_target(), &body)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("board"));
    let kept = lines(&run.records, 2).await;
    assert_eq!(kept[1].0.status, 403, "the refusal's own line came");
    assert!(
        !written(&run).contains("s3cr3t-board-marker-4f7a"),
        "no record holds a byte of it"
    );
    assert!(
        !seen_bytes(&sup).contains("s3cr3t-board-marker-4f7a"),
        "the wire never saw it"
    );
    assert_eq!(
        sup.got.lock().unwrap().len(),
        seen_by_the_good_query,
        "the refusal minted nothing and sent nothing more"
    );
}
