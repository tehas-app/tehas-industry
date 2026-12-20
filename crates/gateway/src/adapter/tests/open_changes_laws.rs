//! The law of the board's reads of changes: the list walk that the review
//! loop and the stale check ask with `open_changes`, the read of one change
//! beside it, and the files page that the queue asker's start hold reads
//! (`workshop_sync::github::pull_files`, through `changed_files`),
//! put through the board gate with the shipped entry of the
//! pinned release. The four queries the reads compose must stand in the
//! entry by name and by hash, and each body must walk the persisted
//! address to the wire byte for byte. A pin whose entry carries no such
//! query, or holds another hash for one, stops this law at the entry,
//! before a byte of it is sent.

use super::mint_laws::{
    Goes, forwarded, github, request_v2, shipped_api, shipped_operations, shipped_persisted,
    start_shipped,
};
use super::*;
use sha2::{Digest, Sha256};

/// The text `name` releases, from the operations file of the release the
/// vendored pin names, checked against the shipped entry's own hash for
/// that name before any byte of it is sent. The entry is the authority:
/// a name it carries not is the law's red, on its own line.
fn released_text(name: &str) -> String {
    let released: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("board-operations.json"))
            .expect("the released operations stand"),
    )
    .expect("the released operations read");
    let found = released["operations"]
        .as_array()
        .expect("the operations list")
        .iter()
        .find(|op| op["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("{name}: the pinned release names no such operation"));
    let text = found["text"].as_str().expect("an operation text");
    let hex: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let ops = shipped_operations();
    let held = ops
        .get(name)
        .unwrap_or_else(|| panic!("{name}: the shipped entry carries no such operation"));
    assert_eq!(hex, *held, "{name}: the text is the entry's own");
    text.to_owned()
}

/// The body as the host of the factory composes it: the three fields,
/// the text under the name, and the variables whole.
fn open_changes_body(name: &str, text: &str, variables: &str) -> String {
    let vars: serde_json::Value = serde_json::from_str(variables).expect("the variables read");
    serde_json::json!({"query": text, "operationName": name, "variables": vars}).to_string()
}

/// A factory's `POST` of `body` to the persisted address of the entry.
fn open_changes_post(body: &str) -> String {
    let target = format!("{}{}", shipped_api(), shipped_persisted().path);
    request_v2(
        "POST",
        "adapter",
        &target,
        "Tehas-Scope: read\r\nContent-Type: application/json\r\n",
        body,
        FAR,
    )
}

/// Every query of those reads: one change and the files page of one, and
/// the walk's list with files and without, each with the variables as the
/// host makes them for the read. The review loop or the start hold stops the
/// day the entry loses one: the ask is refused with the board's word before
/// a byte of it reaches the wire.
#[tokio::test]
async fn the_open_changes_reads_of_the_queue_asker_walk_the_board_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let numbered = r#"{"owner":"acme","name":"web","number":"12"}"#;
    let walked = r#"{"owner":"acme","name":"web","first":100,"cursor":null}"#;
    let mut bodies = Vec::new();
    for (name, variables) in [
        ("BoardOnePull", numbered),
        ("BoardMoreFiles", numbered),
        ("BoardPullsFiles", walked),
        ("BoardPulls", walked),
    ] {
        let body = open_changes_body(name, &released_text(name), variables);
        let got = send_a(&run, &open_changes_post(&body)).await;
        assert_eq!(
            status_of(&got),
            200,
            "{name}: the entry of the pin must stand the read"
        );
        bodies.push(body);
    }
    let out = forwarded(&sup);
    assert_eq!(
        out.len(),
        bodies.len(),
        "one request of each read left for the wire"
    );
    for (got, body) in out.iter().zip(&bodies) {
        assert_eq!(&got.body, body.as_bytes(), "the bytes exactly as read");
    }
}
