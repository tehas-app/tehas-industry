//! Both roads against a factory that has both doors open: its read interface
//! and, beside it, an MCP server and a health page that would answer.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::Ordering;

use ::mcp::FactoryTool;
use chrono::TimeDelta;
use factory_api::mcp::StatusAnswer;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_mcp::{self, Fake, Script};

use super::*;
use crate::client::tests::server::{Pair, Say, Server};
use crate::client::tests::{answer, pin_text};
use crate::commands::{CertPin, KeyId};
use crate::pin::Pinned;
use crate::record::{HttpsRoad, Keys};
use crate::road::Features;
use crate::writing::Writing;

const NAME: &str = "acme-web";
const RUN: &str = "work-406-1700000002";

/// A made-up key with the id `id`.
fn key(id: &str) -> String {
    format!("tehasr_{id}_{}", "made-up_".repeat(5) + "key")
}

fn keys(first: u32) -> Keys {
    let id = |n: u32| KeyId::new(&format!("{:08x}", first + n)).unwrap();
    Keys {
        watch: id(0),
        console: id(1),
        session: id(2),
    }
}

/// The time now in whole seconds, as a record has it.
fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap()
}

fn pinned(pair: &Pair, days: i64) -> Pinned {
    let pin = CertPin::new(&pin_text(pair)).unwrap();
    Pinned::kept(pin, now() + TimeDelta::days(days), now()).unwrap()
}

/// The factory with its folder of records and of keys, and an MCP server that
/// answers all that is asked of it.
struct Bench {
    dir: TestDir,
    fake: Fake,
}

impl Bench {
    fn new() -> Bench {
        let mut script = Script::default();
        for (tool, sample) in [
            (FactoryTool::Status.name(), "status.full"),
            (FactoryTool::Events.name(), "events.full"),
            (FactoryTool::Decisions.name(), "decisions.full"),
            (FactoryTool::Sessions.name(), "runs.full"),
            (FactoryTool::Session.name(), "run.full"),
            (FactoryTool::Log.name(), "log.full"),
            (FactoryTool::Park.name(), "stop.full"),
        ] {
            script = script.tool(tool, sampled(sample, "mcp"));
        }
        script.health = Some((200, json!({"status": "pass"})));
        let dir = TestDir::new("factory-read-roads");
        for id in ["0a1b2c30", "0a1b2c31", "0a1b2c32"] {
            for reader in [Reader::Watch, Reader::Console, Reader::Session] {
                let file = reader.key_file(NAME, &KeyId::new(id).unwrap());
                files::write_atomic(&dir.join(file), (key(id) + "\n").as_bytes(), 0o600).unwrap();
            }
        }
        std::fs::set_permissions(&*dir, PermissionsExt::from_mode(0o755)).unwrap();
        let fake = fake_mcp::start(script);
        Bench { dir, fake }
    }

    fn hold(&self) -> Writing {
        Writing::take_now(self.folder(), NAME).unwrap()
    }

    fn folder(&self) -> &Path {
        self.dir.path()
    }

    fn record(&self, at: std::net::SocketAddr, pins: Vec<Pinned>, compared: DateTime<Utc>) {
        let mut pins = pins.into_iter();
        let road = HttpsRoad {
            at,
            pin: pins.next(),
            waiting: pins.next(),
            keys: keys(0x0a1b_2c30),
            compared,
        };
        let record = Record::https(NAME, road);
        record.write(&self.hold(), now()).unwrap();
    }

    /// The record says MCP from here on, whatever it said.
    fn goes_by_mcp(&self) {
        match Record::read(self.folder(), NAME, now()) {
            Err(RecordError::Missing) => {
                Record::first_mcp(&self.hold(), crate::Before::NoKey, now()).unwrap()
            }
            _ => Record::back_to_mcp(&self.hold(), Features::Without, now()).unwrap(),
        }
    }

    fn factory(&self) -> Factory {
        Factory::new(
            self.folder().to_owned(),
            NAME,
            Reader::Watch,
            self.folder().to_owned(),
            Some((self.fake.url.clone(), Secret::new(fake_mcp::KEY))),
        )
    }

    /// Nothing went to the MCP server's port, its health page among it.
    fn asked_nothing(&self, what: &str) {
        let seen = self.fake.seen();
        assert!(seen.is_empty(), "{what}: MCP was asked: {seen:?}");
    }
}

/// The answer over `door`, `answer` or `mcp`, in the sample `name`.
fn sampled<T: DeserializeOwned>(name: &str, door: &str) -> T {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testing/fixtures/read");
    let text = std::fs::read(folder.join(format!("{name}.json"))).unwrap();
    let sample: Value = serde_json::from_slice(&text).unwrap();
    serde_json::from_value(sample[door].clone()).unwrap()
}

/// The factory's own sample of the refusal `kind`.
fn refusal(kind: &str) -> String {
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/tehas/api");
    std::fs::read_to_string(api.join(format!("read-problem.{kind}.json"))).unwrap()
}

/// The body of the interface's own answer in the sample `name`.
fn body(name: &str) -> String {
    sampled::<Value>(name, "answer").to_string()
}

fn says(status: &str, body: &str) -> Vec<Say> {
    vec![Say::Bytes(answer(status, body.as_bytes()))]
}

/// A factory whose interface says `body`, and the reads of it.
async fn over_https(bench: &Bench, status: &str, body: &str) -> (Arc<Reads>, Server) {
    let pair = Pair::make();
    let server = Server::start(pair.config(), says(status, body)).await;
    bench.record(server.at, vec![pinned(&pair, 30)], now());
    (bench.factory().reads().unwrap(), server)
}

/// Every read there is, all at once, by its name, and what became of it.
async fn all(reads: &Reads) -> Vec<(&'static str, Result<(), ReadError>)> {
    let (every, none) = (SessionsAsk::default(), ToolArgs::none());
    let got = tokio::join!(
        reads.status(),
        reads.events(None),
        reads.decisions(200),
        reads.decisions_line(200),
        reads.runs(&every),
        reads.run_lines(&every),
        reads.run(RUN),
        reads.log(RUN, "console", None, 9),
        reads.log_size(RUN, "console"),
        reads.stop_line(7),
        reads.health_line(),
        reads.call(FactoryTool::Status.name(), &none),
    );
    vec![
        ("status", got.0.map(drop)),
        ("events", got.1.map(drop)),
        ("decisions", got.2.map(drop)),
        ("decisions_line", got.3.map(drop)),
        ("runs", got.4.map(drop)),
        ("run_lines", got.5.map(drop)),
        ("run", got.6.map(drop)),
        ("log", got.7.map(drop)),
        ("log_size", got.8.map(drop)),
        ("stop_line", got.9.map(drop)),
        ("health_line", got.10.map(drop)),
        ("call", got.11.map(drop)),
    ]
}

/// Holds that no read of `reads` gives an answer and that each error is one
/// short plain line, and gives the errors.
async fn all_fail(bench: &Bench, reads: &Reads, what: &str) -> Vec<ReadError> {
    let mut errors = Vec::new();
    for (name, got) in all(reads).await {
        let e = got.expect_err(&format!("{what}: {name} gave an answer"));
        plain_line(&e);
        errors.push(e);
    }
    bench.asked_nothing(what);
    errors
}

fn plain_line(e: &ReadError) {
    let text = e.to_string();
    assert!(text.len() < 400, "{text}");
    assert!(text.bytes().all(|b| matches!(b, b' '..=b'~')), "{text:?}");
    let whole = format!("{text} {e:?}");
    assert!(!whole.contains("made-up_"), "the key is in {whole}");
}

#[tokio::test]
async fn a_refusal_or_a_broken_factory_leads_to_no_other_door() {
    for (status, kind) in [
        ("401 Unauthorized", Some("no-key")),
        ("401 Unauthorized", Some("key-ended")),
        ("403 Forbidden", Some("no-right")),
        ("404 Not Found", Some("no-route")),
        ("405 Method Not Allowed", Some("method")),
        ("500 Internal Server Error", None),
        ("502 Bad Gateway", None),
        ("503 Service Unavailable", Some("no-source")),
        (
            "301 Moved Permanently\nLocation: http://127.0.0.1/mcp",
            None,
        ),
        ("200 OK", None),
    ] {
        let bench = Bench::new();
        let body = kind.map_or("\u{1b}[2J\u{202e}nothing".to_owned(), refusal);
        let (reads, server) = over_https(&bench, status, &body).await;
        let errors = all_fail(&bench, &reads, status).await;
        assert_eq!(server.seen.connections(), 10, "{status}: one for each read");
        if let Some(kind) = kind {
            let ReadError::Refused(refusal) = &errors[0] else {
                panic!("{status}: {:?}", errors[0]);
            };
            assert_eq!(refusal.kind.word(), kind);
        }
    }
}

#[tokio::test]
async fn a_wrong_certificate_leads_to_no_other_door_and_is_named() {
    let bench = Bench::new();
    let (mine, other) = (Pair::make(), Pair::make());
    let server = Server::start(other.config(), says("200 OK", "{}")).await;
    bench.record(server.at, vec![pinned(&mine, 30)], now());
    let reads = bench.factory().reads().unwrap();
    let errors = all_fail(&bench, &reads, "a wrong pin").await;
    let text = errors[0].to_string();
    for pair in [&mine, &other] {
        assert!(text.contains(&pin_text(pair)), "{text}");
    }
    assert_eq!(server.seen.requests(), "", "a request was sent");
}

#[tokio::test]
async fn an_ended_certificate_leads_to_no_other_door() {
    let bench = Bench::new();
    let pair = Pair::make();
    let server = Server::start(pair.config(), says("200 OK", "{}")).await;
    bench.record(server.at, vec![pinned(&pair, -1)], now());
    let reads = bench.factory().reads().unwrap();
    let errors = all_fail(&bench, &reads, "an ended pin").await;
    let ended = matches!(errors[0], ReadError::Failed(Failure::Ended(Some(_))));
    assert!(ended, "{:?}", errors[0]);
    assert_eq!(server.seen.requests(), "", "a request was sent");
}

#[tokio::test]
async fn a_closed_port_leads_to_no_other_door() {
    let bench = Bench::new();
    // Held for this test, so no other listens there, and closed all the same.
    let closed = testing::Port::hold();
    bench.record(closed.at(), vec![pinned(&Pair::make(), 30)], now());
    let reads = bench.factory().reads().unwrap();
    let errors = all_fail(&bench, &reads, "a closed port").await;
    assert_eq!(errors[0], ReadError::Failed(Failure::NotReached));
}

#[tokio::test]
async fn a_factory_that_does_not_answer_leads_to_no_other_door() {
    let bench = Bench::new();
    // Its port takes the connection and says nothing.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = silent.local_addr().unwrap();
    bench.record(at, vec![pinned(&Pair::make(), 30)], now());
    let reads = bench.factory().reads().unwrap();
    let (status, log) = tokio::join!(reads.status(), reads.log(RUN, "console", None, 9));
    let slow = ReadError::Failed(Failure::TooSlow);
    assert_eq!(
        (status.unwrap_err(), log.unwrap_err()),
        (slow.clone(), slow)
    );
    bench.asked_nothing("no answer");
}

#[tokio::test]
async fn a_record_that_cannot_be_used_stops_the_reads() {
    let bench = Bench::new();
    let full = body("status.full");
    let pair = Pair::make();
    let server = Server::start(pair.config(), says("200 OK", &full)).await;
    bench.record(server.at, vec![pinned(&pair, 30)], now());
    let factory = bench.factory();
    factory.reads().unwrap().status().await.unwrap();
    assert_eq!(server.seen.connections(), 1);

    let file = bench.folder().join(NAME).join("record.json");
    let good = std::fs::read_to_string(&file).unwrap();
    for (bad, error) in [
        (
            Some(&good[..good.len() / 2]),
            RecordError::Damaged("it does not read"),
        ),
        (Some(""), RecordError::Damaged("it does not read")),
        (None, RecordError::Missing),
    ] {
        match bad {
            Some(text) => std::fs::write(&file, text).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        let e = factory.reads().unwrap_err();
        assert_eq!(e, ReadError::Record(error));
        plain_line(&e);
    }
    bench.asked_nothing("a damaged record");
    bench.record(server.at, vec![pinned(&pair, 30)], now());
    factory.reads().unwrap().status().await.unwrap();
    assert_eq!(server.seen.connections(), 2);
}

#[tokio::test]
async fn an_old_comparison_stops_the_reads_before_the_first_byte() {
    let full = body("status.full");
    let within = TimeDelta::days(3) - TimeDelta::minutes(1);
    for (age, reads_on) in [
        (TimeDelta::zero(), true),
        (within, true),
        (TimeDelta::days(3), false),
        (TimeDelta::days(400), false),
        (-TimeDelta::minutes(4), true),
        (-TimeDelta::minutes(6), false),
    ] {
        let bench = Bench::new();
        let pair = Pair::make();
        let server = Server::start(pair.config(), says("200 OK", &full)).await;
        let compared = now() - age;
        bench.record(server.at, vec![pinned(&pair, 30)], compared);
        let reads = bench.factory().reads().unwrap();
        if reads_on {
            reads.status().await.unwrap();
            continue;
        }
        let errors = all_fail(&bench, &reads, "an old comparison").await;
        assert_eq!(errors[0], ReadError::NotCompared(compared), "{age}");
        assert_eq!(server.seen.connections(), 0, "{age}");
    }
}

/// Another pin that waits in the record does not help, though the port shows it.
#[tokio::test]
async fn a_record_whose_pin_was_disowned_stops_the_reads_at_once() {
    let bench = Bench::new();
    let pair = Pair::make();
    let server = Server::start(pair.config(), says("200 OK", &body("status.full"))).await;
    bench.record(server.at, vec![pinned(&pair, 30)], now());
    let factory = bench.factory();
    factory.reads().unwrap().status().await.unwrap();
    for waiting in [None, Some(pinned(&pair, 30))] {
        let road = HttpsRoad {
            at: server.at,
            pin: None,
            waiting,
            keys: keys(0x0a1b_2c30),
            compared: now(),
        };
        let record = Record::https(NAME, road);
        record.write(&bench.hold(), now()).unwrap();
        let e = factory.reads().unwrap_err();
        assert_eq!(e, ReadError::NoPin);
        plain_line(&e);
    }
    assert_eq!(server.seen.connections(), 1);
    bench.asked_nothing("a record without a pin");
}

#[tokio::test]
async fn a_key_the_record_does_not_name_is_not_sent() {
    let bench = Bench::new();
    let (reads, server) = over_https(&bench, "200 OK", "{}").await;
    let file = bench
        .folder()
        .join(Reader::Watch.key_file(NAME, &keys(0x0a1b_2c30).watch));
    for (text, why) in [
        (Some(key("0a1b2c31")), "is not the one its record names"),
        (Some(key("0a1b2c30") + "x"), "is damaged"),
        (Some(String::new()), "is damaged"),
        (None, "cannot be read"),
    ] {
        match text {
            Some(text) => std::fs::write(&file, text).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        let errors = all_fail(&bench, &reads, why).await;
        assert_eq!(errors[0], ReadError::Key(why));
    }
    // The right key, in a file that others can read or write.
    std::fs::write(&file, key("0a1b2c30")).unwrap();
    for mode in [0o640, 0o604, 0o620] {
        std::fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
        let errors = all_fail(&bench, &reads, "an open key file").await;
        let why = "is not this program's own, mode 0600";
        assert_eq!(errors[0], ReadError::Key(why), "{mode:o}");
    }
    assert_eq!(server.seen.connections(), 0);
}

#[tokio::test]
async fn a_changed_record_makes_a_new_client_and_a_new_comparison_does_not() {
    let bench = Bench::new();
    let full = body("status.full");
    let (one, two) = (Pair::make(), Pair::make());
    let first = Server::start(one.config(), says("200 OK", &full)).await;
    let second = Server::start(two.config(), says("200 OK", &full)).await;
    let client = |reads: &Reads| match reads {
        Reads::Https(https) => https.client(),
        Reads::Mcp(_) => panic!("the road is MCP"),
    };
    // Each once: their ends count from the second they are made in.
    let (old, new) = (vec![pinned(&one, 30)], vec![pinned(&two, 30)]);
    let factory = bench.factory();
    bench.record(first.at, old.clone(), now() - TimeDelta::days(1));
    let before = factory.reads().unwrap();
    assert!(Arc::ptr_eq(&before, &factory.reads().unwrap()));
    before.status().await.unwrap();

    bench.record(first.at, old.clone(), now());
    let compared = factory.reads().unwrap();
    assert!(
        !Arc::ptr_eq(&before, &compared),
        "the comparison is the old one"
    );
    assert!(Arc::ptr_eq(&client(&before), &client(&compared)));

    // Another pin alone, and then another address.
    bench.record(first.at, new.clone(), now());
    let e = factory.reads().unwrap().status().await.unwrap_err();
    let wrong = matches!(e, ReadError::Failed(Failure::NotThisFactory { .. }));
    assert!(wrong, "the old pins are held: {e:?}");
    bench.record(second.at, new.clone(), now());
    factory.reads().unwrap().status().await.unwrap();
    assert_eq!(second.seen.connections(), 1);
    bench.asked_nothing("a changed record");

    bench.goes_by_mcp();
    let mcp = factory.reads().unwrap();
    assert!(matches!(&*mcp, Reads::Mcp(_)));
    assert!(Arc::ptr_eq(&mcp, &factory.reads().unwrap()));
}

/// The MCP server of the tests is one that answers, so a silent one proves
/// something in them; and that road opens no connection to the interface.
#[tokio::test]
async fn the_road_of_mcp_asks_the_mcp_server_alone() {
    let bench = Bench::new();
    let (_, server) = over_https(&bench, "200 OK", "{}").await;
    bench.goes_by_mcp();
    let reads = bench.factory().reads().unwrap();
    for (name, got) in all(&reads).await {
        // The samples of a run and of its log are of two runs.
        if name != "run" {
            got.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
    let methods = bench.fake.methods();
    assert_eq!(methods.iter().filter(|m| *m == "tools/call").count(), 11);
    let seen = bench.fake.seen();
    assert!(seen.iter().any(|s| s.body == json!({"get": "/health"})));
    assert_eq!(server.seen.connections(), 0);

    let mut without = bench.factory();
    without.mcp = None;
    assert_eq!(without.reads().unwrap_err(), ReadError::NoMcp);
}

/// The reads of one sample by both roads.
async fn both(sample: &str, tool: &str) -> (Arc<Reads>, Arc<Reads>, Bench, Server) {
    let bench = Bench::new();
    let (https, server) = over_https(&bench, "200 OK", &body(sample)).await;
    let script = Script::default().tool(tool, sampled(sample, "mcp"));
    bench.fake.set(script);
    bench.goes_by_mcp();
    let mcp = bench.factory().reads().unwrap();
    (https, mcp, bench, server)
}

#[tokio::test]
async fn both_roads_give_equal_values() {
    let ask = SessionsAsk::default();
    for form in ["full", "empty"] {
        let (https, mcp, _bench, _server) =
            both(&format!("status.{form}"), FactoryTool::Status.name()).await;
        let status = https.status().await.unwrap();
        assert!(status.answer().is_some() && status.planning.is_some());
        assert_eq!(status, mcp.status().await.unwrap(), "{form}");

        let (https, mcp, _bench, _server) =
            both(&format!("events.{form}"), FactoryTool::Events.name()).await;
        let events = https.events(None).await.unwrap();
        assert_eq!(events, mcp.events(None).await.unwrap(), "{form}");
        assert_eq!(events.more, form == "full");

        let (https, mcp, _bench, _server) =
            both(&format!("decisions.{form}"), FactoryTool::Decisions.name()).await;
        let got = https.decisions(9).await.unwrap();
        assert_eq!(got, mcp.decisions(9).await.unwrap(), "{form}");
        let got = https.decisions_line(9).await.unwrap();
        assert_eq!(got, mcp.decisions_line(9).await.unwrap(), "{form}");

        let (https, mcp, _bench, _server) =
            both(&format!("runs.{form}"), FactoryTool::Sessions.name()).await;
        let runs = https.runs(&ask).await.unwrap();
        assert_eq!(runs, mcp.runs(&ask).await.unwrap(), "{form}");
        assert_eq!(
            (runs.stale, runs.left_out > 0),
            (form == "full", form == "full")
        );
        let runs = https.run_lines(&ask).await.unwrap();
        assert_eq!(runs, mcp.run_lines(&ask).await.unwrap(), "{form}");

        let (https, mcp, _bench, _server) =
            both(&format!("run.{form}"), FactoryTool::Session.name()).await;
        let id = "work-7-1792485967";
        let run = https.run(id).await.unwrap();
        assert_eq!(run, mcp.run(id).await.unwrap(), "{form}");
        for road in [https, mcp] {
            let e = road.run("work-7-1792485968").await.unwrap_err();
            assert_eq!(e, ReadError::NotAsked("run"));
        }

        let (https, mcp, _bench, _server) =
            both(&format!("stop.{form}"), FactoryTool::Park.name()).await;
        let stop = https.stop_line(7).await.unwrap();
        // Over HTTPS the outage has a second name, with the same value.
        let mut stop: serde_json::Value = serde_json::from_str(&stop).unwrap();
        let outage = stop.as_object_mut().unwrap().remove("providerOutage");
        assert_eq!(outage.as_ref(), stop.get("provider"), "{form}");
        let by_mcp: serde_json::Value =
            serde_json::from_str(&mcp.stop_line(7).await.unwrap()).unwrap();
        assert_eq!(stop, by_mcp, "{form}");

        let (https, mcp, _bench, _server) =
            both(&format!("log.{form}"), FactoryTool::Log.name()).await;
        let from = (form == "empty").then_some(133);
        let log = https.log(RUN, "console", from, 999).await.unwrap();
        let same = mcp.log(RUN, "console", from, 999).await.unwrap();
        assert_eq!(log, same, "{form}");
        for road in [https, mcp] {
            let e = road.log(RUN, "result", from, 999).await.unwrap_err();
            assert_eq!(e, ReadError::NotAsked("log"));
        }
    }
    let (https, mcp, _bench, _server) = both("log.size", FactoryTool::Log.name()).await;
    let size = https.log_size(RUN, "console").await.unwrap();
    assert_eq!(size, 133);
    assert_eq!(size, mcp.log_size(RUN, "console").await.unwrap());
}

/// Where the roads differ: what was not read is not known over HTTPS, and
/// what the tool leaves out is not known either, though the answer for its
/// readers of today is there.
#[tokio::test]
async fn the_known_differences_stand() {
    let bench = Bench::new();
    let unknown = body("status.unknown");
    let (https, _server) = over_https(&bench, "200 OK", &unknown).await;
    let status = https.status().await.unwrap();
    assert_eq!((&status.cycles, status.building()), (&None, None));
    assert!(status.answer().is_none());

    let bare = json!({"status": "pass", "hold": 7, "planning": [{"issue": 5}, 6]});
    let script = Script::default()
        .tool(FactoryTool::Status.name(), bare.clone())
        .tool(FactoryTool::Sessions.name(), json!({"sessions": []}));
    bench.fake.set(script);
    bench.goes_by_mcp();
    let mcp = bench.factory().reads().unwrap();
    let status = mcp.status().await.unwrap();
    assert_eq!((&status.cycles, status.building()), (&None, None));
    assert_eq!((status.planning, status.time), (Some(2), None));
    assert!(status.hold.is_some() && !status.is_fresh());
    assert!(!status.nothing_stops_a_start());
    let today: StatusAnswer = serde_json::from_value(bare).unwrap();
    assert_eq!(status.answer(), Some(&today));
    let runs = mcp.runs(&SessionsAsk::default()).await.unwrap();
    assert_eq!((runs.stale, runs.left_out), (true, 0));
}

/// The tool's answer of a factory that is idle, fresh and free to start, with
/// each fact taken out in its turn: it is none of the three then, or not the
/// one that rests on that fact.
#[tokio::test]
async fn over_mcp_a_fact_left_out_frees_no_start_either() {
    let bench = Bench::new();
    bench.goes_by_mcp();
    let mcp = bench.factory().reads().unwrap();
    let good = sampled::<Value>("status.empty", "mcp");
    let told = async |answer: &Value| {
        let script = Script::default().tool(FactoryTool::Status.name(), answer.clone());
        bench.fake.set(script);
        mcp.status().await.unwrap()
    };
    let status = told(&good).await;
    assert!(status.is_fresh() && status.nothing_stops_a_start());
    assert_eq!(status.building(), Some(false));

    // The fact, and whether the answer is fresh and idle without it.
    for (parent, lacks, fresh, idle) in [
        ("", "status", true, None),
        ("", "time", false, None),
        ("", "stale", false, Some(false)),
        ("", "generatedAt", false, Some(false)),
        ("/queue", "time", false, Some(false)),
        ("", "paused", true, None),
        ("", "limit", true, None),
        ("/limit", "state", true, None),
        ("", "cycles", true, None),
        ("", "queue", false, None),
        ("/queue", "building", true, None),
        ("/queue", "inLine", true, None),
    ] {
        let mut answer = good.clone();
        let fields = answer.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        assert!(fields.remove(lacks).is_some(), "no {lacks}");
        let status = told(&answer).await;
        let what = format!("without {parent}/{lacks}");
        assert!(!status.nothing_stops_a_start(), "{what} a start is free");
        assert_eq!(status.is_fresh(), fresh, "{what}");
        assert_eq!(status.building(), idle, "{what}");
        assert!(status.answer().is_some(), "{what}: today's readers");
    }
    for cycle in [json!({"issue": 7}), json!({"running": false})] {
        let mut answer = good.clone();
        answer["cycles"] = json!([cycle]);
        let status = told(&answer).await;
        assert_eq!(status.building(), None, "{cycle}");
        assert!(!status.nothing_stops_a_start(), "{cycle}");
    }
}

/// A run or a list of the tool's that does not say how old it is can be old.
#[tokio::test]
async fn over_mcp_a_run_without_its_age_is_stale() {
    let bench = Bench::new();
    bench.goes_by_mcp();
    let mcp = bench.factory().reads().unwrap();
    let mut answer = sampled::<Value>("run.empty", "mcp");
    for (given, stale) in [(Some(false), false), (Some(true), true), (None, true)] {
        answer["stale"] = json!(given);
        if given.is_none() {
            answer.as_object_mut().unwrap().remove("stale");
        }
        let script = Script::default().tool(FactoryTool::Session.name(), answer.clone());
        bench.fake.set(script);
        let run = mcp.run("work-7-1792485967").await.unwrap();
        assert_eq!(run.stale, stale, "{given:?}");
    }
}

/// A part that starts elsewhere than asked, and why another issue stopped.
#[tokio::test]
async fn an_answer_of_another_place_or_issue_is_none() {
    let part = |offset: u64| {
        json!({"api": 1, "id": RUN, "file": "console", "size": 100, "offset": offset,
               "next": offset + 3, "text": "abc"})
    };
    for (asked, given, good) in [
        (None, 0, true),
        (None, 1, false),
        (Some(0), 3, false),
        (Some(6), 6, true),
        // The rest of a character of four bytes is passed over.
        (Some(6), 9, true),
        (Some(6), 10, false),
        (Some(6), 5, false),
        (Some(6), 0, false),
    ] {
        let bench = Bench::new();
        let (reads, _server) = over_https(&bench, "200 OK", &part(given).to_string()).await;
        let got = reads.log(RUN, "console", asked, 9).await;
        assert_eq!(got.is_ok(), good, "asked {asked:?}, given {given}");
        assert!(good || got == Err(ReadError::NotAsked("log")));
    }
    let bench = Bench::new();
    let (reads, _server) = over_https(&bench, "200 OK", &body("stop.full")).await;
    assert!(reads.stop_line(7).await.is_ok());
    let e = reads.stop_line(99).await.unwrap_err();
    assert_eq!(e, ReadError::NotAsked("issue"));
    let bench = Bench::new();
    let (reads, _server) = over_https(&bench, "200 OK", r#"{"api": 1, "sig": "a"}"#).await;
    let e = reads.stop_line(7).await.unwrap_err();
    assert!(matches!(e, ReadError::Unread(_)), "{e:?}");
}

#[tokio::test]
async fn each_read_asks_its_own_address() {
    let bench = Bench::new();
    let (reads, server) = over_https(&bench, "404 Not Found", "").await;
    let ask = SessionsAsk {
        issue: Some(7),
        work_only: true,
        outcome: Some("a b&c=\u{e9}".to_owned()),
        limit: Some(10),
        before: Some("work-7-1".to_owned()),
    };
    let _ = reads.events(Some("1.0.a")).await;
    let _ = reads.runs(&ask).await;
    let _ = reads.log(RUN, "console", Some(40), 5 << 20).await;
    let _ = all(&reads).await;
    let requests = server.seen.requests();
    let asked: Vec<_> = requests
        .lines()
        .filter_map(|l| l.strip_prefix("GET ")?.strip_suffix(" HTTP/1.1"))
        .collect();
    let log = format!("/v1/runs/{RUN}/logs/console");
    let mut asked = asked;
    // The last ten were asked at once.
    asked[3..].sort_unstable();
    assert_eq!(
        asked,
        [
            "/v1/events?after=1.0.a&limit=100",
            "/v1/runs?issue=7&kind=work&outcome=a%20b%26c%3D%C3%A9&limit=10&before=work-7-1",
            &format!("{log}?offset=40&bytes=1048576"),
            "/v1/decisions?limit=200",
            "/v1/decisions?limit=200",
            "/v1/events?limit=100",
            "/v1/issues/7/stop",
            "/v1/runs",
            "/v1/runs",
            &format!("/v1/runs/{RUN}"),
            &format!("{log}?bytes=0"),
            &format!("{log}?bytes=9"),
            "/v1/status",
        ]
    );
    let bearer = format!("Bearer {}", key("0a1b2c30"));
    assert_eq!(requests.matches(&bearer).count(), asked.len());
    assert_eq!(
        server.seen.names.lock().unwrap()[0].as_deref(),
        Some("acme-web.incus")
    );

    let before = server.seen.connections.load(Ordering::SeqCst);
    for bad in ["", "..", "a/b", "a?b", "a%2f", "a#", "a\r\nb", "\u{e9}"] {
        assert!(reads.run(bad).await.is_err(), "{bad:?}");
        assert!(reads.log(RUN, bad, None, 1).await.is_err(), "{bad:?}");
    }
    assert_eq!(server.seen.connections(), before, "a bad id was sent");
}

#[tokio::test]
async fn an_error_over_mcp_is_one_plain_line_too() {
    let bench = Bench::new();
    bench.goes_by_mcp();
    let reads = bench.factory().reads().unwrap();
    let evil = "\u{1b}[2J\u{202e}\u{9b}\nBearer abcdefghijklmnopqrstuvwxyz0123456789 ".repeat(99);
    let damaged = json!({"decisions": [{"time": evil}]});
    let script = Script::default()
        .tool(FactoryTool::Decisions.name(), damaged)
        .tool(
            FactoryTool::Status.name(),
            json!({"status": "pass", "queue": {"building": evil}}),
        );
    bench.fake.set(script);
    for e in [
        reads.decisions(9).await.unwrap_err(),
        reads.status().await.unwrap_err(),
        reads.call(&evil, &ToolArgs::none()).await.unwrap_err(),
    ] {
        plain_line(&e);
        assert!(!e.to_string().contains("ghijklmnop"), "{e}");
    }
    let refusing = Script {
        status: Some(401),
        ..Script::default()
    };
    bench.fake.set(refusing);
    let e = reads.status().await.unwrap_err();
    assert_eq!(e, ReadError::Mcp(McpError::Refused(401)));
}
