//! The samples of the interface's answers read into our types, and an answer
//! over HTTPS equals the MCP server's for the same input.

use std::collections::BTreeMap;
use std::path::PathBuf;

use factory_api::mcp::{
    Decisions, Events, LogChunk, SessionAnswer, SessionLines, Sessions, StatusAnswer,
};
use factory_read::{Body, Kind, Refusal};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// More than any sample has.
pub const MOST: usize = 1 << 20;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The candidate samples, by their file's name without its ending.
pub fn candidates() -> BTreeMap<String, Value> {
    let folder = root().join("crates/testing/fixtures/read");
    let Ok(files) = std::fs::read_dir(folder) else {
        return BTreeMap::new();
    };
    files
        .map(|f| {
            let path = f.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read(&path).unwrap();
            let sample = serde_json::from_slice(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, sample)
        })
        .collect()
}

/// The bytes of a candidate's `answer`.
pub fn answer(name: &str) -> Vec<u8> {
    let all = candidates();
    let sample = all.get(name).unwrap_or_else(|| panic!("no sample {name}"));
    sample["answer"].to_string().into_bytes()
}

/// The same input's MCP answer, read as `mcp::Client` reads it.
fn over_mcp<T: DeserializeOwned>(name: &str) -> T {
    let mcp = candidates()[name]["mcp"].clone();
    assert!(mcp.is_object(), "{name} has no MCP answer");
    serde_json::from_value(mcp).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn each_candidate_names_what_it_stands_on() {
    for (name, sample) in candidates() {
        for field in ["candidate", "factoryCommit", "specification", "sentence"] {
            let text = sample[field].as_str().unwrap_or_default();
            assert!(!text.is_empty(), "{name} names no {field}");
        }
        let commit = sample["factoryCommit"].as_str().unwrap();
        assert!(
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
            "{name}: {commit} is no whole commit"
        );
        assert_eq!(
            sample["mcp"].is_null(),
            sample["mcpFrom"].is_null(),
            "{name} does not say where its MCP answer is from"
        );
    }
}

#[test]
fn every_sample_reads_into_our_type() {
    for (name, sample) in candidates() {
        let bytes = sample["answer"].to_string().into_bytes();
        let (route, form) = name.split_once('.').unwrap();
        if route == "refusal" {
            let status = u16::try_from(sample["answer"]["status"].as_u64().unwrap()).unwrap();
            let refusal = Refusal::read(status, &bytes, MOST);
            assert_eq!(refusal.kind.word(), form, "{name}");
            continue;
        }
        let body = Body::new(&bytes, MOST).unwrap_or_else(|e| panic!("{name}: {e}"));
        let read = match route {
            "status" => body.status().map(|s| {
                s.status().unwrap_or_else(|e| panic!("{name}: {e}"));
                s.lines().unwrap_or_else(|e| panic!("{name}: {e}"));
            }),
            "events" => body.events().map(drop),
            "decisions" => body.decisions().map(drop),
            "runs" => body.runs().and(body.run_lines()).map(drop),
            "run" => body.run().map(drop),
            "stop" => body.line().map(drop),
            "log" => body.log().map(drop),
            "read-cert-show" => body.cert_show().map(drop),
            "read-cert-make" => body.cert_made().map(drop),
            "read-cert-switch" => body.cert_switched().map(drop),
            "read-key-make" => body.key_made().map(drop),
            "read-key-list" => body.key_list().map(drop),
            "read-key-remove" => body.keys_removed().map(drop),
            _ => panic!("{name}: no type of ours reads this"),
        };
        read.unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn each_route_and_each_refusal_has_its_samples() {
    let all = candidates();
    for route in [
        "status",
        "events",
        "decisions",
        "runs",
        "run",
        "stop",
        "log",
    ] {
        for form in ["full", "empty"] {
            let name = format!("{route}.{form}");
            assert!(all.contains_key(&name), "no sample {name}");
        }
    }
    for kind in Kind::KNOWN {
        let name = format!("refusal.{}", kind.word());
        assert!(all.contains_key(&name), "no sample {name}");
    }
}

#[test]
fn both_doors_give_equal_values() {
    for form in ["full", "empty"] {
        let read = |route: &str| {
            (
                format!("{route}.{form}"),
                answer(&format!("{route}.{form}")),
            )
        };

        let (name, bytes) = read("status");
        let ours = Body::new(&bytes, MOST).unwrap().status().unwrap();
        assert_eq!(ours, over_mcp::<StatusAnswer>(&name), "{name}");

        let (name, bytes) = read("events");
        let ours = Body::new(&bytes, MOST).unwrap().events().unwrap();
        assert!(ours.cursor().is_some(), "{name} has no marker");
        assert_eq!(ours, over_mcp::<Events>(&name), "{name}");

        let (name, bytes) = read("decisions");
        let ours = Body::new(&bytes, MOST).unwrap().decisions().unwrap();
        assert_eq!(ours, over_mcp::<Decisions>(&name), "{name}");

        let (name, bytes) = read("runs");
        let body = Body::new(&bytes, MOST).unwrap();
        assert_eq!(body.runs().unwrap(), over_mcp::<Sessions>(&name), "{name}");
        assert_eq!(
            body.run_lines().unwrap(),
            over_mcp::<SessionLines>(&name),
            "{name}"
        );

        let (name, bytes) = read("run");
        let ours = Body::new(&bytes, MOST).unwrap().run().unwrap();
        assert_eq!(ours, over_mcp::<SessionAnswer>(&name).session, "{name}");

        let (name, bytes) = read("stop");
        let ours = Body::new(&bytes, MOST).unwrap().line().unwrap();
        assert_eq!(ours, over_mcp::<Value>(&name).to_string(), "{name}");

        let (name, bytes) = read("log");
        let ours = Body::new(&bytes, MOST).unwrap().log().unwrap();
        assert_eq!(ours, over_mcp::<LogChunk>(&name), "{name}");
    }
}

/// The full samples hold something, so two answers that read as nothing do
/// not pass for equal.
#[test]
fn the_full_samples_say_something() {
    let bytes = answer("status.full");
    let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
    assert_eq!(status.status().unwrap().queue.building, Some(1));
    let bytes = answer("events.full");
    assert_eq!(
        Body::new(&bytes, MOST)
            .unwrap()
            .events()
            .unwrap()
            .events
            .len(),
        4
    );
    let bytes = answer("decisions.full");
    let decisions = Body::new(&bytes, MOST).unwrap().decisions().unwrap();
    assert_eq!(decisions.newest().len(), 8);
    let bytes = answer("runs.full");
    let runs = Body::new(&bytes, MOST).unwrap().runs().unwrap();
    assert_eq!(runs.next.as_deref(), Some("plan-3-1792485847"));
    assert_eq!(runs.sessions.unwrap()[0].issue, Some(1));
    let bytes = answer("run.full");
    let run = Body::new(&bytes, MOST).unwrap().run().unwrap();
    assert!(run.has_log("console"));
    assert_eq!((run.steps.len(), run.roles.len()), (1, 1));
}

/// Two answers of the log route have no equal at the tool: a part before the
/// end has its size, and `bytes=0` gives the size alone.
#[test]
fn a_part_and_the_size_alone_agree_with_the_tool_as_far_as_it_goes() {
    let bytes = answer("log.part");
    let mut part = Body::new(&bytes, MOST).unwrap().log().unwrap();
    assert_eq!(part.size.take(), Some(133));
    assert_eq!(part, over_mcp::<LogChunk>("log.part"));

    let bytes = answer("log.size");
    let size = Body::new(&bytes, MOST).unwrap().log().unwrap();
    assert_eq!((size.next, size.text.as_deref()), (None, Some("")));
    assert_eq!(size.size, over_mcp::<LogChunk>("log.size").size);
}
