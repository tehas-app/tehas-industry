//! `scripts/factory` end to end: the script loads the settings and hands
//! over to `industry-millwright factory`, against stub `ssh`, `gh` and
//! `industry-mcp`, and a fake GitHub for what the binary itself reads. The ssh stub runs the factory's command in a scratch home
//! with a fake `tehas`, so the commands the adapter sends are the ones that
//! run. What each read means has its own tests in `factory_read.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;

use testing::fake_http::{Answer, Fake, Seen};
use testing::{TestDir, write_exe};

const SSH: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >>"$STUB/ssh.log"
if [ "$1" = gate ]; then
  [ ! -e "$STUB/gate-down" ] || exit 255
  case "$2" in
    "factory hold "*) cat "$STUB/gate.hold" 2>/dev/null ;;
    "factory disk "*) cat "$STUB/gate.disk" 2>/dev/null ;;
    "factory clean "*) echo "freed 5 bytes" ;;
    "factory api "*) cat "$STUB/gate.api" 2>/dev/null ;;
    "status --json") cat "$STUB/gate.status" 2>/dev/null ;;
  esac
  exit "${GATE_RC:-0}"
fi
[ ! -e "$STUB/host-down" ] || { echo 'ssh: no route to host' >&2; exit 255; }
cmd=${@: -1}
# follow tails the logs until killed; here it reads them once.
cmd=${cmd//tail -q -n0 -F/cat}
cd "$STUB/home" && HOME=$STUB/home exec bash -c "$cmd"
"#;

const TEHAS: &str = r#"#!/usr/bin/env bash
echo "$*" >>"$STUB/tehas.log"
case "$1 $2" in
  "status --json") cat "$STUB/status.json" 2>/dev/null; exit "${STATUS_RC:-$(cat "$STUB/status.rc" 2>/dev/null || echo 0)}" ;;
  "status ") echo "the factory, in short"; exit "$(cat "$STUB/status.rc" 2>/dev/null || echo 0)" ;;
  "history --json") cat "$STUB/history.json" 2>/dev/null || exit 1 ;;
  "api --json") cat "$STUB/api.json" 2>/dev/null || exit 1 ;;
  # One file system with 1 KiB free of 9 KiB, unless the case says it cannot
  # be read; --full adds a place and a daemon that did not answer.
  "disk --json"|"disk --full")
    [ ! -e "$STUB/df-down" ] || exit 1
    full=
    [ "$2" != --full ] || full=', "full": {"places": [{"path": "'$HOME'/tehas/work", "bytes": 4096}], "docker": {"state": "unreadable"}, "stoppedContainers": 0}'
    printf '{"api": 1, "time": "2026-11-13T10:00:00Z", "filesystems": [{"paths": ["%s/tehas"], "mount": "/", "freeBytes": 1024, "totalBytes": 9216}]%s}\n' "$HOME" "$full" ;;
esac
"#;

const TEHASBOT: &str = r#"#!/usr/bin/env bash
for i in $(seq 70); do echo "removed $i $*"; done
exit "${CLEAN_RC:-0}"
"#;

// `gh` gives the ambient token and nothing else: the binary reads GitHub
// itself, from the fake. A call that still went through `gh` is logged.
const GH: &str = r#"#!/usr/bin/env bash
[ "$*" = "auth token" ] && { echo gho_not_a_real_token; exit 0; }
printf 'gh %s\n' "$*" >>"$STUB/gh.log"
echo "gh stub: $*: not faked" >&2
exit 1
"#;

const MCP: &str = r#"#!/usr/bin/env bash
echo "$*" >>"$STUB/mcp.log"
echo "${MW_MCP_URL:-} ${MW_MCP_KEY_FILE:-}" >>"$STUB/mcp-env.log"
case "$1" in
  events) exit "${MCP_EVENTS_RC:-69}" ;;
  decisions|park-evidence) [ "${MCP_CALL_RC:-0}" -eq 0 ] || exit "$MCP_CALL_RC"; echo "mcp $*" ;;
  status-sweep)
    [ "${MCP_SWEEP_RC:-0}" -eq 0 ] || exit "$MCP_SWEEP_RC"
    echo "mcp $*" ;;
  refused)
    cat "$STUB/mcp.refused" 2>/dev/null
    exit "${MCP_REFUSED_RC:-0}" ;;
  *) echo "mcp $*" ;;
esac
"#;

const DOCKER: &str = r#"#!/usr/bin/env bash
case "$1" in
  images) cat "$STUB/docker.out" 2>/dev/null ;;
  *) exit 1 ;;
esac
"#;

/// What the binary reads of GitHub: each read answered from
/// `gh.<name>.json`, or refused with `gh.<name>.err` (`HTTP <status>`, then
/// GitHub's message after `: `). Each request is logged to `gh.log`: a
/// GraphQL query as `graphql` and its variables, any other as its line.
/// A `gh.events.json` is a list of pages, each served with a next link to
/// the one after.
fn github(stub: &Path, a: &Seen) -> Answer {
    let v: serde_json::Value = serde_json::from_str(&a.body).unwrap_or_default();
    let graphql = a.path == "/graphql";
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(stub.join("gh.log"))
            .unwrap();
        if graphql {
            writeln!(f, "graphql {}", v["variables"]).unwrap();
        } else {
            writeln!(f, "{}", a.line()).unwrap();
        }
    }
    let name = if graphql {
        let q = v["query"].as_str().unwrap_or_default();
        if q.contains("search(") {
            "stops"
        } else if q.contains("subIssues") {
            "epic"
        } else if q.contains("closedByPullRequestsReferences") {
            "parts"
        } else if q.contains("issueOrPullRequest") {
            "blockers"
        } else {
            "other"
        }
    } else if a.path.ends_with("/events") {
        "events"
    } else if a.path.ends_with("/comments") {
        "comments"
    } else if a.path.ends_with("/issues") {
        "ready"
    } else {
        "other"
    };
    if let Ok(err) = std::fs::read_to_string(stub.join(format!("gh.{name}.err"))) {
        let line = err.lines().next().unwrap_or_default();
        let rest = line.strip_prefix("HTTP ").unwrap_or(line);
        let (status, message) = rest.split_once(": ").unwrap_or((rest, ""));
        return Answer::new(
            status.parse().unwrap_or(500),
            serde_json::json!({"message": message}).to_string(),
        );
    }
    let Ok(text) = std::fs::read_to_string(stub.join(format!("gh.{name}.json"))) else {
        return if graphql {
            Answer::new(200, r#"{"errors":[{"message":"no answer"}]}"#)
        } else {
            Answer::new(404, r#"{"message":"Not Found"}"#)
        };
    };
    if name != "events" {
        return Answer::new(200, text);
    }
    let pages: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    let page: usize = a
        .query
        .split('&')
        .find_map(|p| p.strip_prefix("page="))
        .map_or(1, |p| p.parse().unwrap());
    let answer = Answer::new(200, pages[page - 1].to_string());
    if page == pages.len() {
        return answer;
    }
    let next = format!(
        "<http://{}{}?per_page=100&page={}>; rel=\"next\"",
        a.header("host").unwrap(),
        a.path,
        page + 1
    );
    answer.with_header("link", &next)
}

/// The disk line the stub tehas's disk gives, at the default floor of 30g.
const DISK: &str = "disk / 1024 9216 32212254720";

struct F {
    dir: TestDir,
    fake: Fake,
}

struct Out {
    code: i32,
    out: String,
    err: String,
}

impl Out {
    /// The lines, joined by `|`.
    fn lines(&self) -> String {
        self.out.trim_end_matches('\n').replace('\n', "|")
    }

    fn grep(&self, prefix: &str) -> String {
        self.out
            .lines()
            .filter(|l| l.starts_with(prefix))
            .collect::<Vec<_>>()
            .join("|")
    }
}

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/factory")
}

impl F {
    fn new() -> F {
        let dir = TestDir::new("industry-millwright-factory");
        let stub = dir.to_path_buf();
        let f = F {
            fake: testing::fake_http::start_with(move |a| github(&stub, a)),
            dir,
        };
        for d in ["home/tehas/logs", "local", "other"] {
            std::fs::create_dir_all(f.dir.join(d)).unwrap();
        }
        f.put("home/tehas/env.sh", "");
        write_exe(&f.dir.join("home/tehas/bin/tehas"), TEHAS);
        write_exe(&f.dir.join("home/tehas/bin/tehasbot"), TEHASBOT);
        for (name, body) in [
            ("ssh", SSH),
            ("gh", GH),
            ("industry-mcp", MCP),
            ("docker", DOCKER),
        ] {
            write_exe(&f.dir.join("bin").join(name), body);
        }
        // The binary alone on PATH: its folder holds the workspace's other
        // binaries too, an industry-mcp among them.
        std::fs::create_dir_all(f.dir.join("mw")).unwrap();
        std::os::unix::fs::symlink(
            env!("CARGO_BIN_EXE_industry-millwright"),
            f.dir.join("mw/industry-millwright"),
        )
        .unwrap();
        f.settings(&["MW_SSH_HOST=h", "MW_SSH_USER=u"]);
        f
    }

    /// The factory's local settings file, the common ones and `lines`.
    fn settings(&self, lines: &[&str]) {
        let mut text = "MW_INDUSTRY=i1\nMW_FACTORY=t1\nMW_REPO=o/r\nMW_ADAPTER=tehas\n".to_owned();
        for l in lines {
            text.push_str(l);
            text.push('\n');
        }
        self.put("other/t1.env", &text);
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn rm(&self, name: &str) {
        let _ = std::fs::remove_file(self.dir.join(name));
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn path(&self) -> String {
        format!(
            "{}:{}:/usr/bin:/bin",
            self.dir.join("bin").display(),
            self.dir.join("mw").display()
        )
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut c = Command::new(script());
        c.args(args)
            .env_clear()
            .env("HOME", self.dir.join("local"))
            .env("PATH", self.path())
            .env("STUB", &*self.dir)
            .env("MW_GITHUB_API", &self.fake.url)
            .env("MW_FACTORY", "")
            .env("MW_FACTORY_FILE", self.dir.join("other/t1.env"))
            .current_dir(&*self.dir);
        for (k, v) in env {
            c.env(k, v);
        }
        c
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        let o = self.command(args, env).output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_with(args, &[])
    }

    fn mcp(&self, extra: &[&str]) {
        self.put("mcp.key", "key\n");
        let key = format!("MW_MCP_KEY_FILE={}", self.dir.join("mcp.key").display());
        let mut lines = vec!["MW_REACH=mcp", "MW_MCP_URL=http://f"];
        lines.push(&key);
        lines.extend_from_slice(extra);
        self.settings(&lines);
    }

    /// A sweep's inputs: the status, the ready issues and the stops.
    /// `status` is the fields of `tehas status --json` that differ from a
    /// quiet factory's; empty is no answer at all.
    fn sweep_inputs(&self, status: &str, ready: &[u64], stops: &str) {
        self.put("status.json", &tehas_status(status));
        let ready: Vec<String> = ready
            .iter()
            .map(|n| format!(r#"{{"number":{n},"labels":[{{"name":"tehas:ready"}}]}}"#))
            .collect();
        self.put("gh.ready.json", &format!("[{}]", ready.join(",")));
        self.put("gh.stops.json", stops);
    }
}

/// `tehas status --json` as tehas prints it for a quiet factory, with the
/// fields of `changed` over it. Empty stays empty.
fn tehas_status(changed: &str) -> String {
    if changed.is_empty() {
        return String::new();
    }
    let mut status: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../vendor/tehas/api/status.quiet.json"
    ))
    .unwrap();
    let changed: serde_json::Value = serde_json::from_str(changed).unwrap();
    for (k, v) in changed.as_object().unwrap() {
        status[k] = v.clone();
    }
    status.to_string()
}

/// The dispatcher's log of the sweep cases: ready issues 7 and 8 held by
/// the last poll, 9 by an older one only.
const LOG: &str = "2026-01-01T09:00:00Z skip #9: a planning session is open on it
2026-01-01T10:00:00Z skip #7: a planning session is open on it
2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open
";

const STOPS: &str = r#"{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U","timelineItems":{"nodes":[
  {"createdAt":"T1","label":{"name":"needs-human-attention"}},{"createdAt":"T2","label":{"name":"other"}}]}},
  {"number":6,"updatedAt":"U6","timelineItems":{"nodes":[]}}]}}}"#;

const NO_STOPS: &str = r#"{"data":{"search":{"nodes":[]}}}"#;

fn sweep_fixture() -> F {
    let f = F::new();
    f.put("home/tehas/logs/dispatch.log", LOG);
    f
}

#[test]
fn the_sweep_says_health_the_tightest_room_demand_queue_stops_and_disk() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"warn","reasons":["a","b"],"demand":{"waiting":1},"room":{"cycles":3,"slice":2}}"#,
        &[7, 8, 9],
        STOPS,
    );
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.lines(),
        format!("health warn a; b|free 2|waiting 1|queued 1|stopped 5 T1|stopped 6 U6|{DISK}")
    );
}

#[test]
fn the_sweep_reads_the_ready_issues_and_the_stops_from_github() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":0},"room":{"cycles":3,"slice":2}}"#,
        &[],
        STOPS,
    );
    // Issue 10 and a pull request with the ready label: only the issue counts.
    f.put(
        "gh.ready.json",
        r#"[{"number":10,"labels":[{"name":"tehas:ready"}]},
  {"number":11,"labels":[{"name":"tehas:ready"}],"pull_request":{"url":"u"}}]"#,
    );
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.grep("queued"), "queued 1", "{}", o.err);
    let log = f.read("gh.log");
    assert!(
        log.contains("GET /repos/o/r/issues?state=open&labels=tehas%3Aready&per_page=100\n"),
        "{log}"
    );
    assert!(
        log.contains(r#"graphql {"q":"repo:o/r is:issue is:open label:needs-human-attention"}"#),
        "{log}"
    );
    assert!(!log.contains("gh "), "nothing through gh: {log}");
    f.put("gh.stops.err", "HTTP 502\n");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1);
    assert!(
        o.err
            .contains("t1: the stops not read: GitHub answered 502 to POST /graphql"),
        "{}",
        o.err
    );
}

#[test]
fn a_stale_factory_with_no_room_has_no_free_slot() {
    let f = sweep_fixture();
    f.put("df-down", "");
    f.sweep_inputs(
        r#"{"api":1,"stale":true,"state":"pass","reasons":[],"demand":null,"room":null}"#,
        &[],
        NO_STOPS,
    );
    assert_eq!(
        f.run(&["status", "--sweep"]).lines(),
        "health stale|free 0|waiting 0|queued 0|disk unknown"
    );
}

#[test]
fn a_sweep_with_no_status_fails() {
    let f = sweep_fixture();
    f.sweep_inputs("", &[], NO_STOPS);
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1);
    assert!(
        o.err.contains("millwright: no status from the factory"),
        "{}",
        o.err
    );
    // tehas exits 1 on fail or stale and still prints the object.
    f.sweep_inputs(
        r#"{"api":1,"state":"fail","reasons":["down"]}"#,
        &[],
        NO_STOPS,
    );
    let o = f.run_with(&["status", "--sweep"], &[("STATUS_RC", "1")]);
    assert_eq!((o.code, o.grep("health")), (0, "health fail down".into()));
}

#[test]
fn the_refresh_slot_is_not_free_and_an_issue_in_review_is_not_stopped() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":1},"room":{"cycles":3,"slice":1,"refreshes":1}}"#,
        &[],
        r#"{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U","closedByPullRequestsReferences":{"totalCount":1},"timelineItems":{"nodes":[]}},
  {"number":6,"updatedAt":"U6","closedByPullRequestsReferences":{"totalCount":0},"timelineItems":{"nodes":[]}}]}}}"#,
    );
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.grep("free"), "free 0");
    assert_eq!(o.grep("stopped"), "stopped 6 U6");
}

#[test]
fn a_start_refused_before_any_step_says_refused() {
    let f = sweep_fixture();
    let stops = r#"{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U5","timelineItems":{"nodes":[]}},
  {"number":6,"updatedAt":"U6","timelineItems":{"nodes":[]}}]}}}"#;
    f.sweep_inputs(r#"{"api":1,"state":"pass","reasons":[]}"#, &[], stops);
    // Issue 5's newest run reached a step, and a refused planning turn is
    // not a work run, so neither says refused.
    f.put(
        "history.json",
        r#"{"api":1,"runs":[{"kind":"work","issue":6,"outcome":"parked","progress": {"step":"develop"}},
  {"kind":"work","issue":6,"status":78,"outcome":"refused"},{"kind":"plan","issue":5,"outcome":"refused"},
  {"kind":"work","issue":5,"outcome":"refused","progress": {"step":"review"}}]}"#,
    );
    assert_eq!(
        f.run(&["status", "--sweep"]).grep("stopped"),
        "stopped 5 U5|stopped 6 U6 refused"
    );
    f.put(
        "history.json",
        r#"{"api":1,"runs":[{"kind":"work","issue":6,"outcome":"refused"},{"kind":"work","issue":6,"outcome":"parked","progress": {"step":"develop"}}]}"#,
    );
    assert_eq!(
        f.run(&["status", "--sweep"]).grep("stopped"),
        "stopped 5 U5|stopped 6 U6",
        "a refusal before a later run is not the stop"
    );
    f.rm("history.json");
    assert_eq!(
        f.run(&["status", "--sweep"]).grep("stopped"),
        "stopped 5 U5|stopped 6 U6",
        "an unreadable history leaves the stops plain"
    );
}

/// A log with a non-text byte, as a factory's dispatcher left on
/// 2026-11-01: bytes in a line, and a line with no timestamp. Without grep's
/// -a the poll is missed and the issues it holds count as queued.
#[test]
fn the_sweep_counts_held_from_a_log_with_a_byte_in_it() {
    let f = F::new();
    f.put(
        "home/tehas/logs/dispatch.log",
        "2026-01-01T09:58:00Z skip #9: a planning session is open on it\n\
         a non-text line\0the dispatcher wrote\n\
         2026-01-01T10:00:00Z skip #7: a planning session is open on it\n\
         2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open\n",
    );
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":1},"room":{"cycles":3,"slice":2}}"#,
        &[7, 8, 11],
        NO_STOPS,
    );
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.grep("queued"), "queued 1");
}

#[test]
fn a_ready_list_that_is_not_read_is_no_count() {
    let f = sweep_fixture();
    f.sweep_inputs(r#"{"api":1,"state":"pass","reasons":[]}"#, &[], NO_STOPS);
    f.put("gh.ready.err", "HTTP 502\n");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1);
    assert_eq!(o.grep("queued"), "");
    assert!(o.err.contains("t1: the ready issues not read"), "{}", o.err);
}

#[test]
fn decisions_reads_past_a_byte_in_the_log() {
    let f = F::new();
    f.put(
        "home/tehas/logs/dispatch.log",
        "a non-text line\0the dispatcher wrote\n\
         2026-01-01T10:00:00Z skip #7: held by a planning session\n\
         2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open\n\
         2026-01-01T10:00:04Z done #9: the newest decision\n",
    );
    let o = f.run(&["decisions"]);
    assert_eq!(o.out.lines().count(), 3);
    assert_eq!(
        o.out.lines().last(),
        Some("2026-01-01T10:00:04Z done #9: the newest decision")
    );
    assert_eq!(
        f.run(&["decisions", "2"]).lines(),
        "2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open|2026-01-01T10:00:04Z done #9: the newest decision"
    );
    assert_eq!(f.run(&["decisions", "x"]).code, 64);
    f.put("host-down", "");
    assert_eq!(f.run(&["decisions"]).code, 1, "a host that does not answer");
}

#[test]
fn status_is_the_factorys_own_words() {
    let f = F::new();
    assert_eq!(f.run(&["status"]).lines(), "the factory, in short");
    f.put("status.json", r#"{"api":1}"#);
    assert_eq!(f.run(&["status", "--json"]).lines(), r#"{"api":1}"#);
    assert_eq!(f.run(&["status", "--full"]).code, 64);
    // tehas's 3 (fail or stale) is an answer: the object and the 3, and for
    // the text its words and 1, as 1.x gave.
    f.put("status.rc", "3");
    let o = f.run(&["status", "--json"]);
    assert_eq!((o.code, o.lines()), (3, r#"{"api":1}"#.to_owned()));
    let o = f.run(&["status"]);
    assert_eq!((o.code, o.lines()), (1, "the factory, in short".to_owned()));
    // A command that failed gave no answer: nothing on stdout, a cut object
    // being no status, and 1.
    f.put("status.rc", "1");
    let o = f.run(&["status", "--json"]);
    assert_eq!((o.code, o.out.as_str()), (1, ""), "--json");
    let o = f.run(&["status"]);
    assert_eq!((o.code, o.out.as_str()), (1, ""), "the text");
    f.rm("status.rc");
    f.put("host-down", "");
    let o = f.run(&["status", "--json"]);
    assert_eq!((o.code, o.out.as_str()), (1, ""), "--json");
    assert!(o.err.contains("no route to host"), "{}", o.err);
    let o = f.run(&["status"]);
    assert_eq!((o.code, o.out.as_str()), (1, ""), "the text");
}

#[test]
fn bare_status_names_the_traits_with_no_file() {
    let f = F::new();
    f.settings(&[
        "MW_SSH_HOST=h",
        "MW_SSH_USER=u",
        "MW_TRAITS=\"lang=rust lang=go\"",
    ]);
    let o = f.run(&["status"]);
    assert_eq!(o.code, 0);
    assert!(
        o.err
            .contains("factory: no traits file for lang=go: nothing is read for them"),
        "{}",
        o.err
    );
    assert!(
        !f.run(&["status", "--json"]).err.contains("traits"),
        "once a pass, on bare status"
    );
}

/// The factory's commands go through factory-api's handle, which refuses an
/// issue number past `ISSUE_MAX` before anything runs; 1.x sent it on.
#[test]
fn an_issue_number_tehas_does_not_take_runs_nothing() {
    let f = F::new();
    for verb in ["history", "park-evidence"] {
        let o = f.run(&[verb, "1000000000"]);
        assert_eq!(o.code, 64, "{verb}");
        assert!(
            o.err
                .contains("not an issue number tehas takes: 1000000000"),
            "{verb}: {}",
            o.err
        );
        assert_eq!(o.out, "", "{verb}: nothing printed");
    }
    assert_eq!(f.read("ssh.log"), "", "nothing reached the host");
    f.run(&["history", "999999999"]);
    assert!(
        f.read("tehas.log")
            .contains("history --json --issue 999999999")
    );
}

#[test]
fn history_is_one_compact_object_a_line_in_the_factorys_order() {
    let f = F::new();
    f.put(
        "history.json",
        "{\"api\": 1, \"runs\": [\n  {\"kind\": \"work\", \"issue\": 6, \"outcome\": \"parked\"},\n  {\"issue\": 7, \"kind\": \"plan\"}\n]}\n",
    );
    let o = f.run(&["history"]);
    assert_eq!(
        o.lines(),
        r#"{"kind":"work","issue":6,"outcome":"parked"}|{"issue":7,"kind":"plan"}"#
    );
    f.run(&["history", "12"]);
    assert!(f.read("tehas.log").contains("history --json --issue 12"));
    assert_eq!(f.run(&["history", "x"]).code, 64);
    assert_eq!(f.run(&["history", "012"]).code, 64);
    f.rm("history.json");
    assert_eq!(f.run(&["history"]).code, 1);
}

#[test]
fn park_evidence_reads_the_disk_the_runs_the_labels_and_the_comment() {
    let f = F::new();
    f.put(
        "history.json",
        r#"{"api":1,"runs":[{"kind":"work","issue":12,"ended":"2026-01-01T00:00:00Z","outcome":"done","progress": {"step":"develop"},"provider":false},
  {"kind":"work","issue":12,"ended":"2026-01-02T00:00:00Z","outcome":"parked","progress": {"step":"review"},"cap":"verify-failed","failureKind":"test","provider":true}]}"#,
    );
    f.put(
        "gh.events.json",
        r#"[[{"event":"labeled","created_at":"2026-01-01T12:00:00Z","label":{"name":"tehas:ready"},"actor":{"login":"alice"}},
  {"event":"unlabeled","created_at":"2026-01-03T00:00:00Z","label":{"name":"tehas:ready"},"actor":{"login":"alice"}}],
 [{"event":"unlabeled","created_at":"2026-01-03T01:00:00Z","label":{"name":"x"},"actor":{"login":"f-bot[bot]"}},
  {"event":"commented","created_at":"2026-01-03T02:00:00Z"}]]"#,
    );
    f.put(
        "gh.comments.json",
        r#"[{"body":"cycle stopped: first"},{"body":"a person"},{"body":"cycle stopped: newest"}]"#,
    );
    let o = f.run(&["park-evidence", "12"]);
    assert_eq!(
        o.lines(),
        format!(
            "== disk now (bytes: mount, free, total, floor)|{DISK}|== last runs|\
             2026-01-01T00:00:00Z done step=develop cap=- kind=- provider=false|\
             2026-01-02T00:00:00Z parked step=review cap=verify-failed kind=test provider=true|\
             == label changes by a person since the last end|\
             2026-01-03T00:00:00Z unlabeled tehas:ready by alice|\
             tehas:ready was taken off by a person: leave the issue out of the queue|\
             == park comment|cycle stopped: newest|\
             == failing checks (gate lines from the newest run)|run none|\
             == the run's branch against main|\
             == uncommitted work in the kept worktree|none"
        )
    );
    let log = f.read("gh.log");
    assert!(
        log.contains("GET /repos/o/r/issues/12/events?per_page=100\n")
            && log.contains("GET /repos/o/r/issues/12/events?per_page=100&page=2\n")
            && log.contains("GET /repos/o/r/issues/12/comments?per_page=100\n"),
        "both pages of events and the comments: {log}"
    );
    assert!(!log.contains("gh "), "nothing through gh: {log}");
    assert_eq!(f.run(&["park-evidence"]).code, 64);
}

#[test]
fn park_evidence_names_the_failing_lines_of_the_newest_run() {
    let f = F::new();
    f.put(
        "home/tehas/logs/work-12-1.jsonl",
        "{\"text\":\"FAILED: test/a_test.sh: one\\nmore\"}\n{\"text\":\"FAILED: test/a_test.sh: one\"}\n",
    );
    let o = f.run(&["park-evidence", "12"]);
    let at = o.out.find("== failing checks").unwrap();
    let section: Vec<&str> = o.out[at..].lines().take(3).collect();
    assert!(
        section[1].starts_with("run ") && section[1].ends_with("work-12-1.jsonl"),
        "{section:?}"
    );
    assert_eq!(section[2].trim(), "2 FAILED: test/a_test.sh: one");
}

#[test]
fn eras_groups_the_runs_by_the_image_in_use_and_keeps_the_images() {
    let f = F::new();
    f.put(
        "docker.out",
        "260102-1000 2026-01-02 10:00:00 +0000 UTC\nlatest 2026-01-03 10:00:00 +0000 UTC\n",
    );
    f.put(
        "local/.config/millwright/t1.eras",
        "2026-01-01T00:00:00Z 251231-0000\n",
    );
    f.put(
        "history.json",
        r#"{"api":1,"runs":[
  {"kind":"work","issue":1,"started":"2025-12-30T00:00:00Z","ended":"2025-12-30T00:10:00Z","cap":"x"},
  {"kind":"work","issue":2,"started":"2026-01-01T01:00:00Z","ended":"2026-01-01T01:30:00Z","pr":"u"},
  {"kind":"work","issue":3,"started":"2026-01-01T02:00:00Z","ended":"2026-01-01T02:10:00Z","cap":"verify-failed"},
  {"kind":"work","issue":4,"started":"2026-01-01T03:00:00Z","ended":"2026-01-01T03:01:00Z","outcome":"interrupted"},
  {"kind":"plan","issue":5,"started":"2026-01-02T11:00:00Z","ended":"2026-01-02T11:20:00Z"},
  {"kind":"work","issue":6,"started":"2026-01-02T11:00:00Z","ended":"2026-01-02T11:20:00Z","status":78}]}"#,
    );
    let o = f.run(&["eras"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.lines(),
        "== 251231-0000: 2 runs, 1 PRs, median 30 min|   caps: -=1 verify-failed=1|\
         == 260102-1000: 0 runs, 0 PRs, median - min|   caps: |\
         == before the first known image: 1 runs, 0 PRs, median 10 min|   caps: x=1"
    );
    assert_eq!(
        f.read("local/.config/millwright/t1.eras"),
        "2026-01-01T00:00:00Z 251231-0000\n2026-01-02T10:00:00Z 260102-1000\n"
    );
}

#[test]
fn follow_keeps_the_lines_a_person_acts_on_and_marks_the_last() {
    let f = F::new();
    // The mark is written where the settings live; a watch makes no folder.
    f.put("local/.config/millwright/t1.env.unused", "");
    f.put(
        "home/tehas/logs/dispatch.log",
        "2026-01-01T10:00:00Z start #7: develop\n\
         2026-01-01T10:00:00Z the refresh lane keeps a slot\n\
         2026-01-01T10:01:00Z poll: nothing to do\n\
         2026-01-01T10:02:00Z WARN 3 open pull requests\n\
         2026-01-01T10:03:00Z WARN 3 open pull requests\n\
         2026-01-01T10:04:00Z ERROR the build failed\n\
         2026-01-01T10:05:00Z ERROR the build failed\n",
    );
    let o = f.run(&["follow"]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("millwright: the event stream ended"));
    assert_eq!(
        o.lines(),
        "2026-01-01T10:00:00Z start #7: develop|2026-01-01T10:02:00Z WARN 3 open pull requests|\
         2026-01-01T10:04:00Z ERROR the build failed|2026-01-01T10:05:00Z ERROR the build failed"
    );
    assert_eq!(
        f.read("local/.config/millwright/t1.follow"),
        "2026-01-01T10:05:00Z\n"
    );
    // The next watch replays from the mark: what came after it, in order.
    let o = f.run(&["follow"]);
    assert!(
        o.out.starts_with("2026-01-01T10:00:00Z start #7"),
        "the stub's tail reads the whole log again: {}",
        o.out
    );
    assert!(
        f.read("ssh.log")
            .contains("awk -v t='2026-01-01T10:05:00Z'")
    );
}

#[test]
fn follow_in_the_chat_reads_nothing() {
    let f = F::new();
    let o = f.run_with(&["follow"], &[("MW_WATCHED", "1")]);
    assert_eq!(o.code, 69);
    assert!(o.err.contains("the chat watches"));
    assert_eq!(f.read("ssh.log"), "");
}

#[test]
fn disk_and_clean_run_on_the_machine() {
    let f = F::new();
    let o = f.run(&["disk"]);
    assert_eq!(o.code, 0);
    let home = f.dir.join("home");
    assert_eq!(
        o.out,
        format!("fs {}/tehas 1024 9216 /\n", home.display()),
        "the factory's own answer, as lines"
    );
    assert!(f.read("tehas.log").contains("disk --json\n"));
    let full = f.run(&["disk", "--full"]);
    assert_eq!(
        full.out.lines().skip(1).collect::<Vec<_>>(),
        [
            format!("place 4096 {}/tehas/work", home.display()),
            "cut docker system df".to_owned()
        ]
    );
    assert!(f.read("tehas.log").contains("disk --full --json\n"));
    assert_eq!(f.run(&["disk", "--deep"]).code, 64);
    f.put("df-down", "");
    assert_eq!(f.run(&["disk"]).code, 1);
    let o = f.run_with(&["clean", "--dry-run"], &[("CLEAN_RC", "3")]);
    assert_eq!(o.code, 3, "the cleaner's exit comes back");
    assert_eq!(o.out.lines().count(), 60, "its closing lines");
    assert_eq!(o.out.lines().last(), Some("removed 70 clean --dry-run"));
    assert_eq!(f.run(&["clean", "--force"]).code, 64);
}

#[test]
fn a_bad_setting_stops_every_verb_before_anything_runs() {
    let f = F::new();
    f.put("mcp.key", "key\n");
    let key = format!("MW_MCP_KEY_FILE={}", f.dir.join("mcp.key").display());
    let none = format!("MW_MCP_KEY_FILE={}", f.dir.join("no.key").display());
    for verb in ["status", "follow"] {
        for lines in [
            vec!["MW_REACH=mcp", key.as_str()],
            vec!["MW_REACH=mcp", "MW_MCP_URL=http://f"],
            vec!["MW_REACH=mcp", "MW_MCP_URL=http://f", none.as_str()],
        ] {
            f.settings(&lines);
            assert_eq!(f.run(&[verb]).code, 78, "{verb} with {lines:?}");
        }
    }
    assert_eq!(f.read("mcp.log"), "", "industry-mcp was not run");
    f.settings(&["MW_SSH_USER=u"]);
    let o = f.run(&["status"]);
    assert_eq!(o.code, 78);
    assert!(
        o.err.contains("the tehas adapter needs MW_SSH_HOST"),
        "{}",
        o.err
    );
    f.mcp(&[]);
    let o = f
        .command(&["status"], &[])
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", f.dir.join("mw").display()),
        )
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(78), "mcp reach without industry-mcp");
}

#[test]
fn the_binary_alone_reads_nothing_without_the_settings() {
    let o = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(["factory", "status"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&o.stderr).contains("run the verb through scripts/factory"));
}

#[test]
fn an_unknown_verb_prints_the_usage() {
    let f = F::new();
    let o = f.run(&["nope"]);
    assert_eq!(o.code, 64);
    assert!(o.err.contains("overlap <issue>"));
    assert_eq!(
        f.run(&["takeover", "12"]).code,
        64,
        "the factory finishes a stopped cycle itself"
    );
    for verb in ["stuck", "titles", "stale"] {
        assert!(
            o.err.lines().any(|l| l.starts_with(&format!("  {verb} "))),
            "{verb} is in the usage"
        );
    }
    assert_eq!(f.run(&[]).code, 64);
}

#[test]
fn over_mcp_the_reads_go_through_industry_mcp() {
    let f = F::new();
    f.mcp(&[]);
    f.put("gh.stops.json", NO_STOPS);
    assert_eq!(f.run(&["status"]).lines(), "mcp status");
    assert_eq!(f.run(&["status", "--json"]).lines(), "mcp status --json");
    assert_eq!(f.run(&["status", "--full"]).code, 64);
    assert_eq!(f.run(&["status", "--sweep"]).lines(), "mcp status-sweep");
    assert_eq!(f.run(&["history", "12"]).lines(), "mcp history --issue 12");
    assert_eq!(f.run(&["history"]).lines(), "mcp history");
    assert_eq!(f.run(&["history", "x"]).code, 64);
    assert_eq!(
        f.read("mcp.log"),
        "status\nstatus --json\nstatus-sweep\nhistory --issue 12\nhistory\n"
    );
    assert_eq!(f.read("ssh.log"), "", "and no ssh");
}

#[test]
fn over_mcp_decisions_and_park_evidence_ask_their_verbs() {
    let f = F::new();
    f.mcp(&[]);
    // industry-mcp owns the limit: its default when none is given, and
    // whatever is given, passed on for it to check.
    assert_eq!(f.run(&["decisions"]).lines(), "mcp decisions");
    assert_eq!(f.run(&["decisions", "40"]).lines(), "mcp decisions 40");
    assert_eq!(f.run(&["decisions", "201"]).lines(), "mcp decisions 201");
    assert_eq!(
        f.run(&["park-evidence", "12"]).lines(),
        "mcp park-evidence 12"
    );
    for args in [&["park-evidence"][..], &["park-evidence", "0"]] {
        assert_eq!(f.run(args).code, 64, "{args:?}");
    }
    assert_eq!(
        f.read("mcp.log").lines().count(),
        4,
        "nothing else was asked"
    );
    // A number industry-mcp refuses is its 64, passed on.
    let o = f.run_with(&["decisions", "x"], &[("MCP_CALL_RC", "64")]);
    assert_eq!(o.code, 64);
    for args in [&["decisions"][..], &["park-evidence", "12"]] {
        let o = f.run_with(args, &[("MCP_CALL_RC", "69")]);
        assert_eq!(o.code, 69);
        assert!(o.err.contains("not available over MCP until tehas has"));
    }
    assert_eq!(f.run_with(&["decisions"], &[("MCP_CALL_RC", "1")]).code, 1);
    let o = f.run(&["eras"]);
    assert_eq!(o.code, 69);
    assert!(o.err.contains("not available over MCP until tehas has"));
}

#[test]
fn over_mcp_follow_polls_events_and_tells_a_setting_from_an_outage() {
    let f = F::new();
    f.mcp(&[]);
    assert_eq!(
        f.run(&["follow"]).code,
        69,
        "until tehas has a tool of events"
    );
    assert!(f.read("mcp.log").trim_end().ends_with("t1.follow-mcp"));
    assert!(f.read("mcp.log").starts_with("events --mark "));
    assert_eq!(f.run_with(&["follow"], &[("MCP_EVENTS_RC", "78")]).code, 78);
    assert_eq!(f.run_with(&["follow"], &[("MCP_EVENTS_RC", "3")]).code, 1);
    for bad in ["abc", "0", "00", "1.5", "-3", ""] {
        let every = format!("MW_FOLLOW_EVERY={bad}");
        f.mcp(&[every.as_str()]);
        f.rm("mcp.log");
        assert_eq!(
            f.run_with(&["follow"], &[("MCP_EVENTS_RC", "0")]).code,
            78,
            "MW_FOLLOW_EVERY={bad}"
        );
        assert_eq!(f.read("mcp.log"), "", "no events asked for");
    }
}

#[test]
fn over_mcp_the_disk_and_the_hold_come_from_the_gate() {
    let f = F::new();
    f.mcp(&[]);
    f.put("gh.stops.json", NO_STOPS);
    for args in [&["disk"][..], &["clean", "--dry-run"]] {
        assert_eq!(f.run(args).code, 69, "{args:?} without a gate");
    }
    f.mcp(&["MW_GATE=gate"]);
    f.put(
        "gate.disk",
        "fs /home/u/tehas 1000 9000 /\nfs /var/lib/docker 1000 9000 /\nfs /srv 2000 9000 /srv\n",
    );
    assert_eq!(
        f.run(&["disk", "--full"]).out.lines().last(),
        Some("fs /srv 2000 9000 /srv")
    );
    assert_eq!(
        f.read("ssh.log"),
        "gate factory disk t1 --full\n",
        "no trailing space"
    );
    f.rm("ssh.log");
    assert_eq!(f.run(&["clean"]).lines(), "freed 5 bytes");
    assert_eq!(f.read("ssh.log"), "gate factory clean t1\n");
    assert_eq!(f.run_with(&["clean"], &[("GATE_RC", "3")]).code, 3);
    assert_eq!(f.run(&["clean", "--force"]).code, 64);
    assert_eq!(
        f.run(&["status", "--sweep"]).lines(),
        "mcp status-sweep|disk / 1000 9000 32212254720|disk /srv 2000 9000 32212254720"
    );
    f.put(
        "gate.hold",
        "held stopped since 2026-11-01T10:00:00Z by tehas: down for the move\n",
    );
    f.put("gate.disk", "fs /srv 2000 9000 /srv\n");
    f.rm("ssh.log");
    assert_eq!(
        f.run(&["status", "--sweep"]).lines(),
        "mcp status-sweep|held stopped since 2026-11-01T10:00:00Z by tehas: down for the move|disk /srv 2000 9000 32212254720"
    );
    assert_eq!(
        f.read("ssh.log").lines().next(),
        Some("gate factory hold t1")
    );
    let o = f.run_with(&["status", "--sweep"], &[("MCP_SWEEP_RC", "1")]);
    assert_eq!(
        (o.code, o.lines()),
        (
            0,
            "held stopped since 2026-11-01T10:00:00Z by tehas: down for the move".into()
        ),
        "a held factory that answers nothing else"
    );
    f.put("gate.hold", "not held\n");
    assert_eq!(
        f.run_with(&["status", "--sweep"], &[("MCP_SWEEP_RC", "1")])
            .code,
        1
    );
    assert_eq!(f.run(&["status", "--sweep"]).grep("held"), "");
    f.put("gate-down", "");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.out.lines().last(), Some("disk unknown"));
    assert_eq!(o.grep("held"), "");
}

#[test]
fn over_mcp_the_stops_come_from_github_and_the_factory_adds_refused() {
    let f = F::new();
    f.mcp(&[]);
    let stops = r#"{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U5","timelineItems":{"nodes":[]}},
  {"number":6,"updatedAt":"U6","timelineItems":{"nodes":[]}}]}}}"#;
    f.put("gh.stops.json", stops);
    f.put("mcp.refused", "refused 6\n");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.lines(),
        "mcp status-sweep|stopped 5 U5|stopped 6 U6 refused"
    );
    assert_eq!(f.read("mcp.log"), "status-sweep\nrefused 5 6\n");
    assert!(
        f.read("gh.log")
            .contains(r#"graphql {"q":"repo:o/r is:issue is:open label:needs-human-attention"}"#),
        "the same search as over SSH"
    );
    // An industry-mcp without the verb, or a factory that does not answer
    // it, leaves the stops plain.
    let o = f.run_with(&["status", "--sweep"], &[("MCP_REFUSED_RC", "64")]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.grep("stopped"), "stopped 5 U5|stopped 6 U6");
    f.rm("mcp.refused");
    assert_eq!(
        f.run(&["status", "--sweep"]).grep("stopped"),
        "stopped 5 U5|stopped 6 U6"
    );
    // No stops: the factory is not asked.
    f.put("gh.stops.json", NO_STOPS);
    f.rm("mcp.log");
    assert_eq!(f.run(&["status", "--sweep"]).lines(), "mcp status-sweep");
    assert_eq!(f.read("mcp.log"), "status-sweep\n");
    // Stops that cannot be read are not no stops.
    f.put("gh.stops.err", "HTTP 502\n");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("t1: the stops not read"), "{}", o.err);
}

const EPIC: &str = r#"{"data":{"repository":{"issue":{"title":"E","body":"- one #11\n- two #12\ntext #99","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}"#;

const PARTS: &str = r#"{"data":{"repository":{
  "p11":{"number":11,"state":"CLOSED","title":"a","labels":{"nodes":[]},"comments":{"nodes":[]},"blockedBy":{"totalCount":0,"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]}},
  "p12":{"number":12,"state":"OPEN","title":"b","labels":{"nodes":[{"name":"tehas:ready"},{"name":"tehas:blocked"}]},
    "comments":{"nodes":[{"body":"x <!-- tehas:blocked by=11,30 -->"}]},"blockedBy":{"totalCount":0,"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]}}}}}"#;

#[test]
fn chain_lists_the_parts_where_they_are_and_the_head() {
    let f = F::new();
    f.put("gh.epic.json", EPIC);
    f.put("gh.parts.json", PARTS);
    f.put(
        "gh.blockers.json",
        r#"{"data":{"repository":{"b11":{"number":11,"state":"CLOSED"},"b30":{"number":30,"state":"MERGED"}}}}"#,
    );
    let o = f.run(&["chain", "10"]);
    assert_eq!(o.code, 0, "{}", o.err);
    // The head line ends with a blank, as the adapter always printed it.
    assert_eq!(
        o.out,
        "#10 epic: E\nparts: the issues its body's list names; it has no sub-issues\n#11 done  a\n#12 can start  b\nhead: #12 \n"
    );
    let log = f.read("gh.log");
    assert!(
        log.contains(r#"graphql {"o":"o","r":"r","n":10}"#)
            && log.contains(r#"graphql {"o":"o","r":"r"}"#),
        "the epic by number, then the parts: {log}"
    );
    f.put(
        "gh.blockers.json",
        r#"{"data":{"repository":{"b11":{"number":11,"state":"CLOSED"},"b30":{"number":30,"state":"OPEN"}}}}"#,
    );
    assert_eq!(
        f.run(&["chain", "10"]).grep("#12"),
        "#12 waits #30 (open)  b"
    );
    f.put(
        "gh.epic.json",
        r#"{"data":{"repository":{"issue":{"title":"E","body":"","subIssues":{"nodes":[{"number":12}]},"comments":{"nodes":[]}}}}}"#,
    );
    assert_eq!(
        f.run(&["chain", "10"]).grep("#1"),
        "#10 epic: E|#12 waits #30 (open)  b",
        "sub-issues come before the body's list"
    );
    assert_eq!(f.run(&["chain", "x"]).code, 64);
    f.put(
        "gh.epic.json",
        r#"{"data":{"repository":{"issue":{"title":"E","body":"","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}"#,
    );
    let o = f.run(&["chain", "10"]);
    assert_eq!(
        (o.code, o.out.lines().last()),
        (
            0,
            Some("no parts found: no sub-issues, no blocked marker, and no list in the body")
        )
    );
}

/// An epic whose list cites a pull request, another repository's issue, a
/// number that is gone and a colour still lists its parts and its head
/// (issues #1248, #1250): GitHub's "could not resolve" on one number is
/// that number's line, not the chain's end.
#[test]
fn chain_reads_past_a_reference_that_is_not_a_part() {
    let f = F::new();
    f.put(
        "gh.epic.json",
        r#"{"data":{"repository":{"issue":{"title":"E","body":"- part #11\n- landed in #791\n- upstream trail/pi#1896\n- gone #2457\n- `--accent: #2457c5` and --b: #3a3a3a","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}"#,
    );
    f.put(
        "gh.parts.json",
        r#"{"data":{"repository":{
  "p11":{"__typename":"Issue","number":11,"state":"OPEN","title":"a","labels":{"nodes":[{"name":"tehas:ready"}]},"comments":{"nodes":[]},"blockedBy":{"totalCount":0,"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]}},
  "p791":{"__typename":"PullRequest","number":791,"state":"MERGED","title":"braces"},
  "p2457":null},
  "x747261696c2f7069":{"p1896":{"__typename":"Issue","number":1896,"state":"OPEN","title":"ask"}}},
  "errors":[{"type":"NOT_FOUND","path":["repository","p2457"],"message":"Could not resolve to an issue or pull request with the number of 2457."}]}"#,
    );
    let o = f.run(&["chain", "10"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.out,
        "#10 epic: E\nparts: the issues its body's list names; it has no sub-issues\n\
         #11 can start  a\n\
         #791 cited: a pull request (merged), not a part  braces\n\
         trail/pi#1896 elsewhere: open in another repository, not this factory's to start  ask\n\
         #2457 not found: no issue or pull request has this number\n\
         head: #11 \n"
    );
    assert!(
        f.read("gh.log").contains(
            r#"graphql {"o":"o","r":"r","ox747261696c2f7069":"trail","rx747261696c2f7069":"pi"}"#
        ),
        "{}",
        f.read("gh.log")
    );
    // Any other error still fails the read, as before.
    f.put(
        "gh.parts.json",
        r#"{"data":{"repository":{"p11":null}},"errors":[{"type":"RATE_LIMITED","message":"slow down"}]}"#,
    );
    let o = f.run(&["chain", "10"]);
    assert_eq!((o.code, o.out.lines().count()), (2, 2));
    assert!(
        o.err
            .contains("GitHub not read (parts): GraphQL: slow down"),
        "{}",
        o.err
    );
}

#[test]
fn chain_says_which_read_github_refused() {
    let f = F::new();
    f.put("gh.epic.err", "HTTP 401: Bad credentials\nsecond line\n");
    let o = f.run(&["chain", "10"]);
    assert_eq!((o.code, o.out.as_str()), (2, ""));
    assert_eq!(
        o.err,
        "millwright: t1: chain #10: GitHub not read (epic): GitHub answered 401 to POST /graphql: Bad credentials\n"
    );
    f.rm("gh.epic.err");
    f.put("gh.epic.json", EPIC);
    f.put("gh.parts.err", "HTTP 502\n");
    let o = f.run(&["chain", "10"]);
    assert_eq!(o.code, 2);
    assert!(
        o.err
            .contains("GitHub not read (parts): GitHub answered 502 to POST /graphql"),
        "{}",
        o.err
    );
    f.put("gh.epic.json", r#"{"data":{"repository":{"issue":null}}}"#);
    let o = f.run(&["chain", "10"]);
    assert_eq!(o.code, 2);
    assert!(
        o.err.contains("(epic): the answer has no issue"),
        "{}",
        o.err
    );
}

#[test]
fn the_github_verbs_get_the_repository_and_keep_their_exits() {
    let f = F::new();
    let o = f.run(&["overlap", "12"]);
    assert_eq!(o.code, 2, "GitHub not read");
    assert!(
        o.err
            .contains("industry-millwright: o/r: overlap: GitHub not read"),
        "{}",
        o.err
    );
    assert_eq!(f.run(&["overlap", "x"]).code, 64);
    assert_eq!(f.run(&["overlap"]).code, 64);
    for verb in ["stuck", "titles", "stale"] {
        let o = f.run(&[verb]);
        assert_eq!(o.code, 78, "{verb} without MW_FACTORY_LOGIN");
        assert!(o.err.contains("needs MW_FACTORY_LOGIN"));
    }
    f.settings(&[
        "MW_SSH_HOST=h",
        "MW_SSH_USER=u",
        "MW_FACTORY_LOGIN=f-bot[bot]",
    ]);
    for verb in ["stuck", "stale"] {
        assert_eq!(
            f.run(&[verb]).code,
            2,
            "{verb} keeps the not-read exit, never 0"
        );
    }
    // Over MCP they read GitHub the same way.
    f.mcp(&[]);
    assert_eq!(f.run(&["overlap", "12"]).code, 2);
}

/// The takeover reads industry's refresh asks from `industry status --json`
/// through the gate (#1042). With no gate, or no answer, it reads none, says
/// so, and takes nothing over.
#[test]
fn stale_reads_the_refresh_asks_through_the_gate() {
    let f = F::new();
    f.settings(&[
        "MW_SSH_HOST=h",
        "MW_SSH_USER=u",
        "MW_FACTORY_LOGIN=f-bot[bot]",
    ]);
    let o = f.run(&["stale"]);
    assert!(
        o.err
            .contains("refresh asks not read: no --industry-stdin; takeover=no"),
        "{}",
        o.err
    );

    f.mcp(&["MW_GATE=gate", "MW_FACTORY_LOGIN=f-bot[bot]"]);
    f.rm("ssh.log");
    let o = f.run(&["stale"]);
    assert_eq!(f.read("ssh.log"), "gate status --json\n");
    assert!(
        o.err
            .contains("refresh asks not read: industry status --json"),
        "{}",
        o.err
    );

    f.put(
        "gate.status",
        r#"{"api": 2, "at": 1, "pools": [{"name": "main", "ceiling": 1, "max_wait": 0, "factories": [{
            "name": "t1", "priority": "normal", "tag": "v0.29.0", "installed": null,
            "running": 0, "cycles": null, "plan": null, "why": null, "held": 0,
            "problem": null, "limit_at": null}]}]}"#,
    );
    let o = f.run(&["stale"]);
    assert!(!o.err.contains("refresh asks not read"), "{}", o.err);
    assert_eq!(o.code, 2, "GitHub is still read, and its exit kept");
}

#[test]
fn titles_hands_over_what_tehas_api_printed() {
    let f = F::new();
    f.settings(&[
        "MW_SSH_HOST=h",
        "MW_SSH_USER=u",
        "MW_FACTORY_LOGIN=f-bot[bot]",
    ]);
    f.put("api.json", r#"{"api":1,"repo":"x/y","features":[]}"#);
    let o = f.run(&["titles"]);
    assert_eq!(o.code, 3);
    assert!(o.err.contains("tehas api is of x/y, not o/r"), "{}", o.err);
    assert!(f.read("tehas.log").contains("api --json"));
    f.rm("api.json");
    assert_eq!(
        f.run(&["titles"]).code,
        3,
        "tehas api unread: no title written"
    );
    f.mcp(&["MW_GATE=gate", "MW_FACTORY_LOGIN=f-bot[bot]"]);
    f.put("gate.api", r#"{"api":1,"repo":"x/z","features":[]}"#);
    f.rm("ssh.log");
    let o = f.run(&["titles"]);
    assert!(o.err.contains("tehas api is of x/z"), "{}", o.err);
    assert_eq!(f.read("ssh.log"), "gate factory api t1\n");
    f.mcp(&["MW_FACTORY_LOGIN=f-bot[bot]"]);
    assert_eq!(f.run(&["titles"]).code, 3, "without a gate, no title");
}
