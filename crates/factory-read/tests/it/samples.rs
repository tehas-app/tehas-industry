//! The samples of the interface's answers read into our types, and an answer
//! over HTTPS equals the MCP server's for the same input.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use factory_api::mcp::{Decisions, Events, LogChunk, SessionAnswer, SessionLines, Sessions};
use factory_read::{Body, Kind, Refusal};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// More than any sample has.
pub const MOST: usize = 1 << 20;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The candidate samples, by their file's name without its ending: ours,
/// each with what it stands on, and the factory's own as they are.
pub fn candidates() -> BTreeMap<String, Value> {
    let folder = root().join("crates/testing/fixtures/read");
    let Ok(files) = std::fs::read_dir(folder) else {
        return BTreeMap::new();
    };
    let ours = files.map(|f| read(&f.unwrap().path()));
    ours.chain(factorys()).collect()
}

fn read(path: &Path) -> (String, Value) {
    let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
    let sample = serde_json::from_slice(&std::fs::read(path).unwrap());
    let sample = sample.unwrap_or_else(|e| panic!("{name}: {e}"));
    (name, sample)
}

/// The factory's own samples of its read interface, as its release has them.
fn factorys() -> Vec<(String, Value)> {
    let vendored = root().join("vendor/tehas");
    let manifest = std::fs::read_to_string(vendored.join("MANIFEST")).unwrap();
    let commit = manifest.lines().find_map(|l| l.strip_prefix("commit "));
    let commit = commit.expect("MANIFEST names the commit").to_owned();
    let paths = std::fs::read_dir(vendored.join("api"))
        .unwrap()
        .map(|f| f.unwrap().path());
    paths
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("read-")
        })
        .map(|p| read(&p))
        .filter(|(name, _)| !name.ends_with(".schema"))
        .map(|(name, answer)| {
            let sample = json!({
                "candidate": "the factory's own, byte for byte",
                "factoryCommit": commit,
                "specification": "docs/specs/2026-12-24-read-interface.md",
                "sentence": format!("api/{name}.json"),
                "answer": answer,
            });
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
        let (route, _) = name.split_once('.').unwrap();
        if route == "read-problem" {
            let status = u16::try_from(sample["answer"]["status"].as_u64().unwrap()).unwrap();
            let refusal = Refusal::read(status, &bytes, MOST);
            // The sample may be named for a case of its kind.
            let kind = sample["answer"]["type"].as_str().unwrap();
            assert_eq!(kind.rsplit(':').next(), Some(refusal.kind.word()), "{name}");
            assert!(Kind::KNOWN.contains(&refusal.kind), "{name}");
            continue;
        }
        // Two routes of tehas 2.4 that nothing of industry asks.
        if matches!(route, "read-endings" | "read-issues") {
            continue;
        }
        let body = Body::new(&bytes, MOST).unwrap_or_else(|e| panic!("{name}: {e}"));
        let read = match route {
            "status" | "read-status" => body.status().map(drop),
            "events" | "read-events" => body.events().map(drop),
            "decisions" | "read-decisions" => body.decisions().map(drop),
            "runs" | "read-runs" => body.runs().and(body.run_lines()).map(drop),
            "run" | "read-run" => body.run().map(drop),
            "stop" | "read-stop" => body.line().map(drop),
            "log" | "read-log" => body.log().map(drop),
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
        let name = format!("read-problem.{}", kind.word());
        assert!(all.contains_key(&name), "no sample {name}");
    }
}

/// They differ by the factory's own word in three things, so no sample here
/// has one. Cycles the factory could not read are left out over HTTPS and an
/// empty list at the tool (`status.unknown` has no answer of the tool). With
/// a time missing, `stale` is true over HTTPS and by the other times at the
/// tool. A run's log is one of seven words over HTTPS and any at the tool.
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
        assert_eq!(ours.answer(), Some(&over_mcp(&name)), "{name}");

        let (name, bytes) = read("events");
        let ours = Body::new(&bytes, MOST).unwrap().events().unwrap();
        assert!(ours.events.cursor().is_some(), "{name} has no marker");
        assert_eq!(ours.events, over_mcp::<Events>(&name), "{name}");

        let (name, bytes) = read("decisions");
        let ours = Body::new(&bytes, MOST).unwrap().decisions().unwrap();
        assert_eq!(ours, over_mcp::<Decisions>(&name), "{name}");

        let (name, bytes) = read("runs");
        let body = Body::new(&bytes, MOST).unwrap();
        let runs = body.runs().unwrap().runs;
        assert_eq!(runs, over_mcp::<Sessions>(&name), "{name}");
        assert_eq!(
            body.run_lines().unwrap().runs,
            over_mcp::<SessionLines>(&name),
            "{name}"
        );

        let (name, bytes) = read("run");
        let ours = Body::new(&bytes, MOST).unwrap().run().unwrap();
        assert_eq!(ours.run, over_mcp::<SessionAnswer>(&name).session, "{name}");

        let (name, bytes) = read("stop");
        let ours = Body::new(&bytes, MOST).unwrap().line().unwrap();
        // The outage of a model's provider has a second name over HTTPS alone.
        let mut ours: Value = serde_json::from_str(&ours).unwrap();
        let outage = ours.as_object_mut().unwrap().remove("providerOutage");
        assert_eq!(outage.as_ref(), ours.get("provider"), "{name}");
        assert_eq!(ours, over_mcp::<Value>(&name), "{name}");

        let (name, bytes) = read("log");
        let ours = Body::new(&bytes, MOST).unwrap().log().unwrap();
        assert_eq!(ours.part, over_mcp::<LogChunk>(&name), "{name}");
    }
}

/// The full samples hold something, so two answers that read as nothing do
/// not pass for equal.
#[test]
fn the_full_samples_say_something() {
    let bytes = answer("status.full");
    let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
    let counts = status.queue.as_ref().unwrap();
    assert_eq!((counts.in_line, counts.building), (Some(2), Some(1)));
    assert_eq!(
        (status.health.as_deref(), status.planning),
        (Some("pass"), Some(1))
    );
    assert_eq!(status.repo.as_deref(), Some("example/demo"));
    assert!(status.stale && !status.is_fresh() && !status.nothing_stops_a_start());
    assert_eq!(status.paused, Some(false));
    assert!(status.time.is_some() && !status.limit.as_ref().unwrap().stops());
    assert_eq!(status.building(), Some(true));
    let bytes = answer("events.full");
    let page = Body::new(&bytes, MOST).unwrap().events().unwrap();
    assert_eq!(page.events.events.len(), 4);
    assert!(page.more);
    assert_eq!(page.gaps, ["refresh"]);
    let bytes = answer("decisions.full");
    let decisions = Body::new(&bytes, MOST).unwrap().decisions().unwrap();
    assert_eq!(decisions.newest().len(), 8);
    let bytes = answer("runs.full");
    let runs = Body::new(&bytes, MOST).unwrap().runs().unwrap();
    assert_eq!((runs.stale, runs.left_out), (true, 1));
    assert_eq!(runs.runs.next.as_deref(), Some("plan-3-1792485847"));
    assert_eq!(runs.runs.sessions.unwrap()[0].issue, Some(1));
    let bytes = answer("run.full");
    let found = Body::new(&bytes, MOST).unwrap().run().unwrap();
    assert_eq!(
        (found.id.as_str(), found.stale),
        ("work-7-1792485967", true)
    );
    let run = found.run;
    assert!(run.has_log("console"));
    assert_eq!((run.steps.len(), run.roles.len()), (1, 1));
    let bytes = answer("log.part");
    let log = Body::new(&bytes, MOST).unwrap().log().unwrap();
    assert_eq!(log.id, "work-406-1700000002");
    assert_eq!(log.file, "console");
}

/// What the factory leaves out it does not know. Such an answer never says
/// idle and does not go to a reader that would take it so.
#[test]
fn cycles_or_a_queue_left_out_are_not_known() {
    let bytes = answer("status.unknown");
    let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
    assert_eq!((&status.cycles, &status.queue), (&None, &None));
    assert_eq!((status.building(), status.answer()), (None, None));
    assert_eq!(status.health.as_deref(), Some("warn"));

    let good: Value = serde_json::from_slice(&answer("status.empty")).unwrap();
    let busy: Value = serde_json::from_slice(&answer("status.full")).unwrap();
    for (from, lacks, building) in [
        (&good, "", Some(false)),
        (&good, "cycles", None),
        (&good, "queue", None),
        (&busy, "", Some(true)),
        (&busy, "cycles", Some(true)),
        (&busy, "queue", Some(true)),
    ] {
        let mut answer = from.clone();
        answer.as_object_mut().unwrap().remove(lacks);
        let bytes = answer.to_string().into_bytes();
        let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
        assert_eq!(status.building(), building, "without {lacks:?}");
        assert_eq!(status.answer().is_some(), lacks.is_empty(), "{lacks:?}");
        assert_eq!(status.cycles.is_none(), lacks == "cycles");
        assert_eq!(status.queue.is_none(), lacks == "queue");
    }
}

/// The factory's own samples of the two. What is left out is not known, and no start is
/// free by it, whether the factory calls itself `warn`, as without cycles, or `pass`.
#[test]
fn the_factorys_own_samples_without_cycles_or_queue_free_no_start() {
    for (name, lacks, word) in [
        ("read-status.no-cycles", "cycles", "warn"),
        ("read-status.no-queue", "queue", "pass"),
    ] {
        let mut answer: Value = serde_json::from_slice(&answer(name)).unwrap();
        assert!(answer.get(lacks).is_none(), "{name}");
        assert_eq!(
            (&answer["status"], &answer["stale"]),
            (&json!(word), &json!(true))
        );
        // As it is, and fresh: then nothing but the fact that lacks holds a start back.
        for (health, is_stale) in [
            ("warn", true),
            ("pass", true),
            ("warn", false),
            ("pass", false),
        ] {
            let when = format!("{name}, {health}, stale: {is_stale}");
            (answer["status"], answer["stale"]) = (json!(health), json!(is_stale));
            let bytes = answer.to_string().into_bytes();
            let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
            assert_eq!(status.cycles.is_none(), lacks == "cycles", "{when}");
            assert_eq!(status.queue.is_none(), lacks == "queue", "{when}");
            // An answer that is not whole goes to no reader who takes it for one.
            assert_eq!((status.building(), status.answer()), (None, None), "{when}");
            assert!(!is_stale || !status.is_fresh(), "{when}");
            assert!(!status.nothing_stops_a_start(), "{when}");
        }
    }
}

/// Each fact left out of an answer that is idle, fresh and free to start: it
/// is one that is not known, and the answer is no longer any of the three.
#[test]
fn a_fact_left_out_is_not_known_and_frees_no_start() {
    let good: Value = serde_json::from_slice(&answer("status.empty")).unwrap();
    let read = |answer: &Value| {
        let bytes = answer.to_string().into_bytes();
        Body::new(&bytes, MOST).unwrap().status().unwrap()
    };
    let status = read(&good);
    assert!(status.is_fresh() && status.nothing_stops_a_start());
    assert_eq!(status.building(), Some(false));

    for (parent, lacks) in [
        ("", "status"),
        ("", "time"),
        ("", "paused"),
        ("", "limit"),
        ("/limit", "state"),
        ("", "cycles"),
        ("", "queue"),
    ] {
        let mut answer = good.clone();
        let fields = answer.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        assert!(fields.remove(lacks).is_some(), "no {lacks}");
        let status = read(&answer);
        assert!(
            !status.nothing_stops_a_start(),
            "a start is free without {lacks}"
        );
        assert_eq!(status.building(), None, "idle without {lacks}");
        assert!(status.answer().is_none(), "whole without {lacks}");
        assert_eq!(status.is_fresh(), lacks != "time", "{lacks}");
        assert_eq!(status.health.is_none(), lacks == "status");
        assert_eq!(status.time.is_none(), lacks == "time");
        assert_eq!(status.paused.is_none(), lacks == "paused");
        assert_eq!(status.limit.is_none(), ["limit", "state"].contains(&lacks));
    }

    for (field, value) in [
        ("stale", json!(true)),
        ("paused", json!(true)),
        ("limit", json!({"state": "expired"})),
        ("limit", json!({"state": "later"})),
        ("status", json!("fail")),
        ("status", json!("later")),
        ("hold", json!({"why": "disk"})),
        ("hold", json!({"text": "holding: the disk is full"})),
        ("hold", json!({})),
    ] {
        let mut answer = good.clone();
        answer[field] = value;
        assert!(!read(&answer).nothing_stops_a_start(), "{field}");
    }
}

/// A warning alone holds no start, and why a factory holds is read.
#[test]
fn a_hold_is_read_and_a_warning_is_none() {
    let mut answer: Value = serde_json::from_slice(&answer("status.empty")).unwrap();
    answer["status"] = json!("warn");
    let read = |answer: &Value| {
        let bytes = answer.to_string().into_bytes();
        Body::new(&bytes, MOST).unwrap().status()
    };
    assert!(read(&answer).unwrap().nothing_stops_a_start());
    answer["hold"] = json!({"why": "disk", "text": "holding: the disk is full"});
    let hold = read(&answer).unwrap().hold.unwrap();
    assert_eq!(hold.why.as_deref(), Some("disk"));
    assert_eq!(hold.text.as_deref(), Some("holding: the disk is full"));
    for damaged in [json!(null), json!("disk"), json!([]), json!({"why": 1})] {
        answer["hold"] = damaged;
        assert!(read(&answer).is_err(), "{}", answer["hold"]);
    }
}

/// The view that prints says the planning as not read, and not as none.
#[test]
fn planning_left_out_is_said_as_not_read() {
    let mut answer: Value = serde_json::from_slice(&answer("status.empty")).unwrap();
    assert!(answer.as_object_mut().unwrap().remove("planning").is_some());
    let bytes = answer.to_string().into_bytes();
    let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
    assert_eq!(status.planning, None);
    let lines = status.answer().unwrap().lines().unwrap();
    assert_eq!(lines.planning, None, "an empty list says that none is");
    let said = mcp::verbs::status_lines(&lines).unwrap();
    assert!(said.iter().any(|l| l == "planning not read"), "{said:?}");
}

/// Two answers of the log route have no equal at the tool: a part before the
/// end has its size, and `bytes=0` gives the size alone.
#[test]
fn a_part_and_the_size_alone_agree_with_the_tool_as_far_as_it_goes() {
    let bytes = answer("log.part");
    let mut part = Body::new(&bytes, MOST).unwrap().log().unwrap();
    assert_eq!(part.part.size.take(), Some(133));
    assert_eq!(part.part, over_mcp::<LogChunk>("log.part"));

    let bytes = answer("log.size");
    let size = Body::new(&bytes, MOST).unwrap().log().unwrap().part;
    assert_eq!((size.next, size.text.as_deref()), (None, Some("")));
    assert_eq!(size.size, over_mcp::<LogChunk>("log.size").size);
}
