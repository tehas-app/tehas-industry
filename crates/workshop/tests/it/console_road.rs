//! A ticket's console by the road that the factory's record names, with the console's own
//! key: over HTTPS a cycle at work is in the status and in no list of runs yet.

use factory_read::Reader;
use serde_json::{Value, json};
use testing::fake_mcp::{self, Script};
use testing::{FakeRead, ReadScript};
use workshop::{CHUNK, Consoles};

use crate::support::{Reads, read_key};

const NAME: &str = "acme-web";
/// 2026-10-20T08:46:07Z, as the factory's own sample of a run has both.
const START: &str = "2026-10-20T08:46:07Z";
const AT_WORK: &str = "work-12-1792485967";
/// The run that this cycle becomes: its start is the supervisor's, two seconds later.
const BECAME: (&str, &str) = ("work-12-1792485969", "2026-10-20T08:46:09Z");
/// A run that ended before the cycle began.
const BEFORE: (&str, &str) = ("work-12-1792400000", "2026-10-19T08:53:20Z");

fn just_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn status(cycles: Option<Value>) -> Value {
    let text = include_str!("../../../../vendor/tehas/api/read-status.sample.json");
    let mut status: Value = serde_json::from_str(text).unwrap();
    // The sample is of a status that is old.
    status["stale"] = json!(false);
    status["time"] = json!(just_now());
    match cycles {
        Some(cycles) => status["cycles"] = cycles,
        None => drop(status.as_object_mut().unwrap().remove("cycles")),
    }
    status
}

fn cycle(issue: u64, start: &str) -> Value {
    json!({"issue": issue, "running": true, "startedAt": start, "status": "running",
           "step": "develop", "time": start})
}

fn ended((id, start): (&str, &str)) -> Value {
    json!({"id": id, "issue": 12, "kind": "work", "started": start, "ended": start,
           "outcome": "pr", "seconds": 1, "how": "poll"})
}

fn runs(list: &[Value]) -> Value {
    json!({"api": 1, "runs": list, "stale": false, "leftOut": 0})
}

/// The factory over HTTPS, as the console reads it, and an MCP server that nobody asks.
struct Bench {
    fake: FakeRead,
    mcp: fake_mcp::Fake,
    factory: factory_read::Factory,
    reads: Reads,
}

fn bench(status: &Value, list: &[Value]) -> Bench {
    let log = json!({"api": 1, "id": AT_WORK, "file": "console", "size": 9, "offset": 0,
                     "text": "one\ntwo\nt"});
    let script = ReadScript::default()
        .answer("/v1/status", 200, status)
        .answer("/v1/runs", 200, runs(list))
        .answer(&format!("/v1/runs/{AT_WORK}/logs/console"), 200, log);
    let (fake, mcp) = (FakeRead::start(script), fake_mcp::start(Script::default()));
    let reads = Reads::over_mcp(NAME);
    reads.go_over_https(NAME, &fake);
    let factory = reads.factory_of(Reader::Console, NAME, &mcp.url);
    Bench {
        fake,
        mcp,
        factory,
        reads,
    }
}

impl Bench {
    /// The runs of the ticket as the console goes by them: each one's id, and whether it has
    /// ended.
    async fn runs(&self) -> Result<Vec<(String, bool)>, String> {
        let runs = Consoles::runs(&self.factory, 12).await?;
        let live = runs.last().map_err(|e| e.to_string())?;
        let live = live.and_then(|(last, _)| last.live.then_some(last.id));
        let (lines, doubts) = runs.list();
        if let Some(doubt) = doubts.first() {
            return Err(doubt.to_string());
        }
        let of = |run: &Value| {
            let id = run["id"].as_str().unwrap().to_owned();
            let ended = live.as_ref() != Some(&id);
            (id, ended)
        };
        Ok(lines.sessions.iter().map(of).collect())
    }

    /// Each read went to the read interface with the console's key alone.
    fn is_https_alone(&self) {
        let own = read_key(Reader::Console).1;
        let seen = self.fake.seen();
        assert!(!seen.is_empty() && seen.iter().all(|s| s.key == own));
        assert!(self.mcp.seen().is_empty(), "MCP was asked");
    }
}

/// The cycle at work is the ticket's run, whatever ended before it, and its console is read.
#[tokio::test]
async fn a_cycle_at_work_is_the_run_of_its_ticket() {
    let of_others = cycle(7, "2026-10-20T08:00:00Z");
    let b = bench(
        &status(Some(json!([of_others, cycle(12, START)]))),
        &[ended(BEFORE)],
    );
    let before = BEFORE.0.to_owned();
    let want = [(AT_WORK.to_owned(), false), (before, true)];
    assert_eq!(b.runs().await.unwrap(), want);
    // The newest runs of this ticket alone were asked for.
    let asked: Vec<_> = b.fake.seen().into_iter().map(|s| s.path).collect();
    assert_eq!(asked, ["/v1/status", "/v1/runs?issue=12&limit=10"]);
    // It names its console, so nobody asks for the run itself, which is none yet.
    let last = Consoles::runs(&b.factory, 12).await.unwrap().last();
    let (last, _) = last.unwrap().unwrap();
    assert!(last.live && last.id == AT_WORK);
    let logs: Vec<_> = last.logs.unwrap().into_iter().map(|l| l.file).collect();
    assert_eq!(logs, [Some("console".to_owned())]);
    let got = b.factory.log(AT_WORK, "console", 0, CHUNK).await.unwrap();
    assert_eq!(
        (got.text.as_deref(), got.size),
        (Some("one\ntwo\nt"), Some(9))
    );
    assert_eq!(b.factory.log_size(AT_WORK, "console").await, Ok(9));
    b.is_https_alone();
}

/// It ends between the two reads: the run it became stands in the list, once, as one that
/// ended. A planning turn begun since is no such run.
#[tokio::test]
async fn a_cycle_that_ends_meanwhile_stands_once() {
    let at_work = status(Some(json!([cycle(12, START)])));
    let b = bench(&at_work, &[ended(BECAME), ended(BEFORE)]);
    let ids = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter()
            .map(|(id, end)| ((*id).to_owned(), *end))
            .collect()
    };
    let want = ids(&[(BECAME.0, true), (BEFORE.0, true)]);
    assert_eq!(b.runs().await.unwrap(), want);

    // The run can begin in the very second of its cycle.
    let b = bench(&at_work, &[ended((BECAME.0, START))]);
    assert_eq!(b.runs().await.unwrap(), ids(&[(BECAME.0, true)]));

    let mut plan = ended(("plan-12-1792485969", BECAME.1));
    plan["kind"] = json!("plan");
    let b = bench(&at_work, &[plan]);
    let want = ids(&[(AT_WORK, false), ("plan-12-1792485969", true)]);
    assert_eq!(b.runs().await.unwrap(), want);
}

/// The factory says that its status is old, or that it left runs out: over HTTPS both reach
/// the one place that decides.
#[tokio::test]
async fn an_old_status_and_runs_left_out_are_doubted() {
    let mut old = status(Some(json!([])));
    old["stale"] = json!(true);
    old["time"] = json!("2026-10-20T07:00:00Z");
    let b = bench(&old, &[ended(BEFORE)]);
    let why = b.runs().await.unwrap_err();
    assert!(why.contains("the factory last said at 2026-10-20T07:00:00Z which cycles run"));
    let last = Consoles::runs(&b.factory, 12).await.unwrap().last();
    assert!(last.unwrap_err().to_string().contains("is not known"));

    let mut page = runs(&[ended(BEFORE)]);
    page["leftOut"] = json!(1);
    let script = ReadScript::default().answer("/v1/status", 200, status(Some(json!([]))));
    b.fake.set(script.answer("/v1/runs", 200, page));
    let last = Consoles::runs(&b.factory, 12).await.unwrap().last();
    let (last, doubts) = last.unwrap().unwrap();
    assert_eq!((last.id.as_str(), last.live), (BEFORE.0, false));
    assert_eq!(doubts, [factory_read::Doubt::CutList(1)]);
}

/// Two cycles of the ticket begin within one minute. The run of the first is not taken for
/// the second one, which is at work; once that ends too, both are runs that ended.
#[tokio::test]
async fn two_runs_that_begin_in_one_minute_are_two() {
    let first = ("work-12-1792485937", "2026-10-20T08:45:37Z");
    let at_work = status(Some(json!([cycle(12, START)])));
    let live = [(AT_WORK.to_owned(), false), (first.0.to_owned(), true)];
    let over = [(BECAME.0.to_owned(), true), (first.0.to_owned(), true)];
    for (list, want) in [
        (vec![ended(first)], live),
        (vec![ended(BECAME), ended(first)], over),
    ] {
        assert_eq!(bench(&at_work, &list).runs().await.unwrap(), want);
    }
}

/// A cycle that has written nothing yet has an empty console, no failed read. From
/// further on the refusal stands, and so does any other.
#[tokio::test]
async fn a_console_that_is_not_begun_is_empty() {
    let no = |kind: &str| json!({"type": format!("urn:tehas:factory:{kind}"), "status": 404, "title": "No."});
    let at = format!("/v1/runs/{AT_WORK}/logs/console");
    for (kind, empty) in [("no-log", true), ("no-run", false)] {
        let b = bench(&status(Some(json!([cycle(12, START)]))), &[]);
        b.fake.set(ReadScript::default().answer(&at, 404, no(kind)));
        let got = b.factory.log(AT_WORK, "console", 0, CHUNK).await;
        match got {
            Ok(got) if empty => {
                assert_eq!(
                    (got.text.as_deref(), got.offset, got.size, got.next),
                    (Some(""), Some(0), Some(0), None)
                );
            }
            Err(why) if !empty => assert!(why.starts_with("factory_log: "), "{why}"),
            got => panic!("{kind}: {got:?}"),
        }
        assert!(b.factory.log(AT_WORK, "console", 9, CHUNK).await.is_err());
    }
}

/// No cycle of the ticket runs: its last run, or none.
#[tokio::test]
async fn without_a_cycle_the_last_run_counts() {
    let last = BEFORE.0.to_owned();
    // One of another ticket runs, and one of this ticket is over and still in the status.
    let mut over = cycle(12, START);
    over["running"] = json!(false);
    for (list, want) in [(vec![ended(BEFORE)], vec![(last, true)]), (vec![], vec![])] {
        let b = bench(&status(Some(json!([cycle(7, START), over]))), &list);
        assert_eq!(b.runs().await.unwrap(), want);
    }
}

/// The factory does not say which cycles run, or since when: an older run would pass for
/// the one at work, so there is no answer.
#[tokio::test]
async fn what_is_not_known_of_the_cycles_is_no_older_run() {
    let mut unstarted = cycle(12, START);
    unstarted.as_object_mut().unwrap().remove("startedAt");
    for (cycles, says) in [
        (None, "did not say which cycles run"),
        (Some(json!([unstarted])), "the start of a cycle at work"),
    ] {
        let b = bench(&status(cycles), &[ended(BEFORE)]);
        let why = b.runs().await.unwrap_err();
        assert!(why.contains(says), "{why}");
        b.is_https_alone();
    }
}

/// A status that is stale though its time is fresh. Over HTTPS that is the queue's count
/// alone, for cycles that could not be read are left out there: no doubt. Over MCP the list
/// is empty then too, so a newer run may be missing.
#[tokio::test]
async fn what_a_stale_status_says_goes_by_the_road() {
    let mut stale = status(Some(json!([])));
    stale["stale"] = json!(true);
    let b = bench(&stale, &[ended(BEFORE)]);
    let last = async || {
        let runs = Consoles::runs(&b.factory, 12).await.unwrap();
        runs.last().unwrap().unwrap()
    };
    let (over_https, doubts) = last().await;
    assert_eq!((over_https.id.as_str(), doubts), (BEFORE.0, vec![]));
    b.reads.go_back_to_mcp(NAME);
    let mut script = server(Some(json!([])), &[ended(BEFORE)]);
    script.tools.get_mut("factory_status").unwrap()["stale"] = json!(true);
    b.mcp.set(script);
    let (over_mcp, doubts) = last().await;
    let want = vec![factory_read::Doubt::MaybeUnread];
    assert_eq!((over_mcp.id.as_str(), doubts), (BEFORE.0, want));
}

/// The MCP server of a factory whose status has `cycles` and whose list has `list`.
fn server(cycles: Option<Value>, list: &[Value]) -> Script {
    let now = just_now();
    let mut status = json!({"status": "pass", "time": now, "generatedAt": now, "stale": false,
                            "queue": {"inLine": 0, "building": 0, "time": now}});
    if let Some(cycles) = cycles {
        status["cycles"] = cycles;
    }
    let log = json!({"id": AT_WORK, "file": "console", "size": 4, "offset": 0, "text": "one\n"});
    Script::default()
        .tool("factory_status", status)
        .tool(
            "factory_sessions",
            json!({"api": 1, "sessions": list, "stale": false}),
        )
        .tool("factory_log", log)
}

/// The record goes back to MCP: the next read is over MCP, by the same console. There too
/// the list has the runs that ended alone, and the cycle at work comes from the status.
#[tokio::test]
async fn the_console_follows_the_record() {
    let cycles = || Some(json!([cycle(12, START)]));
    let b = bench(&status(cycles()), &[ended(BEFORE)]);
    let want = [(AT_WORK.to_owned(), false), (BEFORE.0.to_owned(), true)];
    assert_eq!(b.runs().await.unwrap(), want);
    let asked = b.fake.seen().len();
    b.reads.go_back_to_mcp(NAME);
    b.mcp.set(server(cycles(), &[ended(BEFORE)]));
    assert_eq!(b.runs().await.unwrap(), want);
    let got = b.factory.log(AT_WORK, "console", 0, CHUNK).await.unwrap();
    assert_eq!(got.text.as_deref(), Some("one\n"));
    // It ends: the run it became stands once. Without a cycle the last run counts.
    b.mcp.set(server(cycles(), &[ended(BECAME), ended(BEFORE)]));
    let want = [(BECAME.0.to_owned(), true), (BEFORE.0.to_owned(), true)];
    assert_eq!(b.runs().await.unwrap(), want);
    b.mcp.set(server(Some(json!([])), &[ended(BEFORE)]));
    assert_eq!(b.runs().await.unwrap(), want[1..]);
    // A status that leaves the cycles out is no older run.
    b.mcp.set(server(None, &[ended(BEFORE)]));
    let why = b.runs().await.unwrap_err();
    assert!(why.contains("did not say which cycles run"), "{why}");
    assert_eq!(b.fake.seen().len(), asked, "HTTPS was asked again");
}
