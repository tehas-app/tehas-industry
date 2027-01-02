//! `industry-mcp` in a session of the workshop's, by the road that the factory's record names,
//! with the session's own key.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use chrono::{TimeDelta, Utc};
use factory_read::{
    Before, Cert, CertPin, HttpsRoad, KeyId, Keys, Pinned, Reader, Record, Writing,
};
use serde_json::{Value, json};
use testing::fake_mcp::{self, Script};
use testing::{FakeRead, ReadScript, TestDir};

const NAME: &str = "acme-web";

/// The id of `reader`'s key, the `nth` that it was given.
fn id(reader: Reader, nth: u8) -> KeyId {
    let of = match reader {
        Reader::Watch => 1,
        Reader::Console => 2,
        Reader::Session => 3,
    };
    KeyId::new(&format!("0a1b2c{nth}{of}")).unwrap()
}

fn key(reader: Reader, nth: u8) -> String {
    format!(
        "tehasr_{}_{}key",
        id(reader, nth).as_str(),
        "made-up_".repeat(5)
    )
}

fn write(at: &Path, text: &str) {
    std::fs::write(at, text).unwrap();
    std::fs::set_permissions(at, PermissionsExt::from_mode(0o600)).unwrap();
}

/// A session of the factory: the folder of the records, that of its keys, the read interface
/// and the MCP server.
struct Session {
    dir: TestDir,
    read: FakeRead,
    mcp: fake_mcp::Fake,
}

impl Session {
    fn new(script: ReadScript) -> Session {
        let dir = TestDir::new("industry-mcp-session");
        for folder in ["records", "read-keys"] {
            std::fs::create_dir(dir.join(folder)).unwrap();
            std::fs::set_permissions(dir.join(folder), PermissionsExt::from_mode(0o755)).unwrap();
        }
        write(&dir.join("mcp-key"), fake_mcp::KEY);
        let session = Session {
            dir,
            read: FakeRead::start(script),
            mcp: fake_mcp::start(
                Script::default().tool("factory_status", json!({"status": "pass"})),
            ),
        };
        let held = Writing::take_now(&session.dir.join("records"), NAME).unwrap();
        Record::first_mcp(&held, Before::NoKey, Utc::now()).unwrap();
        drop(held);
        session
    }

    /// The record says HTTPS from here on, with the `nth` keys, and the session's lies in its
    /// folder alone.
    fn over_https(&self, nth: u8) {
        let folder = self.dir.join("read-keys");
        for old in std::fs::read_dir(&folder).unwrap() {
            std::fs::remove_file(old.unwrap().path()).unwrap();
        }
        let own = Reader::Session.key_file(NAME, &id(Reader::Session, nth));
        write(&folder.join(own), &key(Reader::Session, nth));
        let now = chrono::DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let cert = Cert {
            pin: CertPin::new(&self.read.pin).unwrap(),
            made: now,
            ends: now + TimeDelta::days(30),
            certificate: String::new(),
        };
        let road = HttpsRoad {
            at: self.read.at,
            pin: Some(Pinned::take(&cert, now).unwrap()),
            waiting: None,
            keys: Keys {
                watch: id(Reader::Watch, nth),
                console: id(Reader::Console, nth),
                session: id(Reader::Session, nth),
            },
            compared: now,
        };
        let held = Writing::take_now(&self.dir.join("records"), NAME).unwrap();
        Record::https(NAME, road).write(&held, now).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// `industry-mcp` with all that a session is given.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
        command
            .args(args)
            .env("MW_FACTORY", NAME)
            .env("MW_MCP_URL", &self.mcp.url)
            .env("MW_MCP_KEY_FILE", self.dir.join("mcp-key"))
            .env("MW_READ_RECORDS", self.dir.join("records"))
            .env("MW_READ_KEYS", self.dir.join("read-keys"));
        command
    }

    /// What it ended with, and its error output, which has no key in it.
    fn fails(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = self.run(args);
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(!said.contains("made-up_"), "a key was said: {said}");
        assert_eq!(String::from_utf8(out.stdout).unwrap(), "", "{args:?}");
        (out.status.code(), said)
    }
}

fn sample(name: &str) -> Value {
    let at = format!(
        "{}/../../vendor/tehas/api/{name}.sample.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap()
}

/// The read interface with the factory's own samples.
fn samples() -> ReadScript {
    let stop = sample("read-stop");
    let issue = stop["issue"].as_u64().unwrap();
    ReadScript::default()
        .answer("/v1/status", 200, sample("read-status"))
        .answer("/v1/runs", 200, sample("read-runs"))
        .answer("/v1/events", 200, sample("read-events"))
        .answer("/v1/decisions", 200, sample("read-decisions"))
        .answer(&format!("/v1/issues/{issue}/stop"), 200, stop)
}

/// Each verb of a session is read over HTTPS with the session's key alone, once the record
/// says so, and MCP is asked nothing any more.
#[test]
fn each_verb_goes_by_the_record_with_the_session_s_key() {
    let s = Session::new(samples());
    assert!(s.run(&["status"]).status.success());
    assert!(
        !s.mcp.seen().is_empty() && s.read.seen().is_empty(),
        "by MCP first"
    );
    let asked = s.mcp.seen().len();
    s.over_https(0);
    let issue = sample("read-stop")["issue"].to_string();
    for verb in [
        "status",
        "status --json",
        "status-sweep",
        "refused 12",
        "history",
        "decisions",
        &format!("park-evidence {issue}"),
        "events",
    ] {
        let args: Vec<&str> = verb.split(' ').collect();
        let before = s.read.seen().len();
        let out = s.run(&args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(!out.stdout.is_empty(), "{args:?} printed nothing");
        assert!(
            s.read.seen().len() > before,
            "{args:?} was not read over HTTPS"
        );
    }
    assert!(
        s.read
            .seen()
            .iter()
            .all(|r| r.key == key(Reader::Session, 0))
    );
    assert_eq!(s.mcp.seen().len(), asked, "MCP was asked");
}

/// What the read interface does not have ends 69, as a tool that is not there does, and in one
/// line that says why: a session that meets it knows that asking again changes nothing.
#[test]
fn what_has_no_road_over_https_is_69_and_says_so() {
    let s = Session::new(samples());
    s.over_https(0);
    let (code, said) = s.fails(&["call", "factory_issue", r#"{"issue": 12}"#]);
    assert_eq!(code, Some(69), "{said}");
    assert!(
        said.contains("is read over HTTPS, which has no tools to call by name"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    assert!(s.mcp.seen().is_empty() && s.read.seen().is_empty());
}

/// Each failure has the status that its callers go by: a key that is turned away 77, what the
/// host keeps for the reads 78, and no other road is taken in any of them.
#[test]
fn a_failure_over_https_takes_no_other_road() {
    let problem = |kind: &str, status: u16| json!({"type": format!("urn:tehas:factory:{kind}"), "status": status, "title": "No."});
    for (kind, status, ends) in [("no-right", 403, 77), ("no-key", 401, 77), ("busy", 503, 1)] {
        let s =
            Session::new(ReadScript::default().answer("/v1/status", status, problem(kind, status)));
        s.over_https(0);
        for args in [&["status"][..], &["status-sweep"]] {
            let (code, said) = s.fails(args);
            assert_eq!(code, Some(ends), "{kind}: {said}");
            assert!(
                !said.contains("health") && s.mcp.seen().is_empty(),
                "{kind}: {said}"
            );
            // The words by which a sweep over all factories knows a refusal.
            assert!(said.contains("the factory refused the read"), "{said}");
        }
    }
    let s = Session::new(samples());
    s.over_https(0);
    let own = Reader::Session.key_file(NAME, &id(Reader::Session, 0));
    std::fs::remove_file(s.dir.join("read-keys").join(own)).unwrap();
    assert_eq!(s.fails(&["status"]).0, Some(78), "without its key");
    std::fs::remove_file(s.dir.join("records").join(NAME).join("record.json")).unwrap();
    assert_eq!(s.fails(&["status"]).0, Some(78), "without a record");
    assert!(s.read.seen().is_empty() && s.mcp.seen().is_empty());
}

/// The key is renewed while the session runs: the next verb reads with the new one.
#[test]
fn a_renewed_key_is_taken_by_the_next_verb() {
    let s = Session::new(samples());
    for nth in [0, 1] {
        s.over_https(nth);
        assert!(s.run(&["status"]).status.success(), "{nth}");
        assert_eq!(s.read.seen().last().unwrap().key, key(Reader::Session, nth));
    }
}

/// A list that is old or has gaps does not pass for a whole one: a stop's word is not known
/// then, and the history says so beside what it prints.
#[test]
fn a_list_that_is_not_whole_says_so() {
    for (field, value, words) in [
        ("stale", json!(true), "the factory's list is old"),
        ("leftOut", json!(2), "left 2 damaged run(s) out"),
    ] {
        let mut runs = sample("read-runs");
        (runs["stale"], runs["leftOut"]) = (json!(false), json!(0));
        runs.as_object_mut().unwrap().remove("next");
        let s = Session::new(ReadScript::default().answer("/v1/runs", 200, &runs));
        s.over_https(0);
        let whole = s.run(&["history"]);
        assert_eq!(String::from_utf8(whole.stderr).unwrap(), "");
        runs[field] = value;
        s.read
            .set(ReadScript::default().answer("/v1/runs", 200, &runs));
        let out = s.run(&["history"]);
        assert_eq!(out.stdout, whole.stdout);
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(said.contains(words) && said.lines().count() == 1, "{said}");
        let out = s.run(&["refused", "12"]);
        assert_eq!(String::from_utf8(out.stdout).unwrap(), "not read 12\n");
    }
}

/// Events that may be missing, and those still to be read, are said beside what is printed.
/// Of a page that is whole nothing is said.
#[test]
fn events_that_are_not_all_there_are_said() {
    let s = Session::new(ReadScript::default());
    s.over_https(0);
    for (gaps, more, says) in [
        (json!([]), false, ""),
        (json!(["refresh"]), false, "some may be missing: refresh\n"),
        (json!([]), true, "there are more; read again for them\n"),
    ] {
        let mut page = sample("read-events");
        (page["gaps"], page["more"]) = (gaps, json!(more));
        s.read
            .set(ReadScript::default().answer("/v1/events", 200, &page));
        let out = s.run(&["events"]);
        assert!(out.status.success() && !out.stdout.is_empty(), "{out:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(
            said.ends_with(says) && said.lines().count() == says.lines().count(),
            "{said}"
        );
    }
}

/// Half of what a session is given to read by the record is 78 on either road, and nobody is
/// asked: the other half is no reason to go over MCP.
#[test]
fn half_of_a_session_s_settings_is_78_and_nobody_is_asked() {
    use std::os::unix::ffi::OsStrExt;
    let s = Session::new(samples());
    let no_text = std::ffi::OsStr::from_bytes(b"/made-up/\xff");
    for https in [false, true] {
        if https {
            s.over_https(0);
        }
        for name in ["MW_READ_RECORDS", "MW_READ_KEYS", "MW_FACTORY"] {
            for value in [None, Some("".as_ref()), Some(no_text)] {
                let mut command = s.command(&["status"]);
                match value {
                    None => command.env_remove(name),
                    Some(value) => command.env(name, value),
                };
                let out = command.output().unwrap();
                let said = String::from_utf8(out.stderr).unwrap();
                assert_eq!(out.status.code(), Some(78), "{name} {value:?}: {said}");
                assert!(said.contains(name), "{name} {value:?}: {said}");
                assert!(out.stdout.is_empty(), "{name} {value:?}");
                let is_said = said.contains(&format!("{name} is not text"));
                assert_eq!(is_said, value == Some(no_text), "{said}");
            }
        }
        // Both of them unread are not both missing, which would be MCP.
        let mut command = s.command(&["status"]);
        for name in ["MW_READ_RECORDS", "MW_READ_KEYS"] {
            command.env(name, no_text);
        }
        assert_eq!(command.output().unwrap().status.code(), Some(78));
    }
    assert!(s.read.seen().is_empty() && s.mcp.seen().is_empty());
}

/// Over HTTPS nothing of MCP is needed. Where the record says MCP, what is missing is named.
#[test]
fn what_mcp_needs_is_asked_for_by_a_record_that_says_mcp() {
    let s = Session::new(samples());
    let without = |name: &str| s.command(&["status"]).env_remove(name).output().unwrap();
    for name in ["MW_MCP_URL", "MW_MCP_KEY_FILE"] {
        let out = without(name);
        let said = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(78), "{said}");
        assert!(said.contains(&format!("{name} is not set")), "{said}");
    }
    assert!(s.mcp.seen().is_empty());
    s.over_https(0);
    for name in ["MW_MCP_URL", "MW_MCP_KEY_FILE"] {
        let out = without(name);
        assert!(out.status.success(), "{name}: {out:?}");
        assert!(!out.stdout.is_empty(), "{name}");
    }
    assert!(s.mcp.seen().is_empty() && !s.read.seen().is_empty());
}
