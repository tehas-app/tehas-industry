//! `scripts/factory` end to end: the script loads the settings and hands
//! over to `industry-millwright factory`, against stub `ssh`, `gh` and
//! `industry-mcp`, and no GitHub at all (`unreached`): a verb that reads
//! GitHub shows here that it fails closed, after what it read of the host.
//! The ssh stub runs the factory's command in a scratch home with a fake
//! `tehas`, so the commands the adapter sends are the ones that run. What
//! each read means has its own tests: the host's in `factory_read.rs`,
//! GitHub's on tehas's fake site in `factory_board.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use port_site::testing::Hosts;
use serde_json::json;
use tehas_ports::Site;
use tehas_ports::fake::{BoardOp, Fault, Op, World};
use testing::{TestDir, write_exe};

use crate::seam;
use crate::unreached::NOWHERE;

const SSH: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >>"$STUB/ssh.log"
if [ "$1" = gate ]; then
  [ ! -e "$STUB/gate-down" ] || exit 255
  case "$2" in
    "factory hold "*) cat "$STUB/gate.hold" 2>/dev/null ;;
    "factory disk "*) cat "$STUB/gate.disk" 2>/dev/null ;;
    "factory clean "*) if [ -e "$STUB/gate.clean" ]; then cat "$STUB/gate.clean"; else echo "freed 5 bytes"; fi ;;
    "factory api "*) cat "$STUB/gate.api" 2>/dev/null ;;
    "status --json") cat "$STUB/gate.status" 2>/dev/null ;;
  esac
  exit "${GATE_RC:-0}"
fi
[ ! -e "$STUB/host-down" ] || { echo 'ssh: no route to host' >&2; exit 255; }
cmd=${@: -1}
if [ -e "$STUB/host.said" ]; then cat "$STUB/host.said"; cat "$STUB/host.said" >&2; exit "$(cat "$STUB/host.rc" 2>/dev/null || echo 0)"; fi
# follow tails the logs until killed; here it reads them once.
cmd=${cmd//tail -q -n0 -F/cat}
cd "$STUB/home" && HOME=$STUB/home PATH=$STUB/hostbin:$PATH exec bash -c "$cmd"
"#;

const TEHAS: &str = r#"#!/usr/bin/env bash
echo "$*" >>"$STUB/tehas.log"
[ ! -e "$STUB/tehas.err" ] || cat "$STUB/tehas.err" >&2
case "$1 $2" in
  "status --json") cat "$STUB/status.json" 2>/dev/null; exit "${STATUS_RC:-$(cat "$STUB/status.rc" 2>/dev/null || echo 0)}" ;;
  "status ")
    if [ -e "$STUB/status.txt" ]; then cat "$STUB/status.txt"; else echo "the factory, in short"; fi
    exit "$(cat "$STUB/status.rc" 2>/dev/null || echo 0)" ;;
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
// itself. A call that still went through `gh` is logged.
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
    echo "mcp $*"
    [ ! -e "$STUB/mcp.sweep" ] || cat "$STUB/mcp.sweep" ;;
  refused)
    cat "$STUB/mcp.refused" 2>/dev/null
    exit "${MCP_REFUSED_RC:-0}" ;;
  *) echo "mcp $*" ;;
esac
"#;

const WORKSHOP: &str = r#"#!/usr/bin/env bash
echo "$*" >>"$STUB/queue.log"
cat "$STUB/queue.json"
exit "$(cat "$STUB/queue.rc" 2>/dev/null || echo 0)"
"#;

const DOCKER: &str = r#"#!/usr/bin/env bash
case "$1" in
  images) cat "$STUB/docker.out" 2>/dev/null ;;
  *) exit 1 ;;
esac
"#;

/// What park-evidence says of the run's branch.
const NOT_READ: &str = "not read: take the branch out as the factory's manual says, under Troubleshooting, \"Taking work out of a kept workspace\"";

/// The verbs of `factory`, as `factory/mod.rs` lists them.
const VERBS: [&str; 13] = [
    "status",
    "decisions",
    "history",
    "park-evidence",
    "follow",
    "eras",
    "chain",
    "overlap",
    "stuck",
    "titles",
    "stale",
    "disk",
    "clean",
];

/// Programs that no verb starts on the factory's host. Here each only writes
/// down that it was started.
const PLANTED: [&str; 11] = [
    "git", "make", "jq", "cargo", "npm", "npx", "node", "bun", "python3", "perl", "direnv",
];

/// The disk line the stub tehas's disk gives, at the default floor of 30g.
const DISK: &str = "disk / 1024 9216 32212254720";

struct F {
    dir: TestDir,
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
        let f = F {
            dir: TestDir::new("industry-millwright-factory"),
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
            .env("MW_GITHUB_API", NOWHERE)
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

    /// A sweep's status: the fields of `tehas status --json` that differ
    /// from a quiet factory's; empty is no answer at all.
    fn sweep_inputs(&self, status: &str) {
        self.put("status.json", &tehas_status(status));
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

fn sweep_fixture() -> F {
    let f = F::new();
    f.put("home/tehas/logs/dispatch.log", LOG);
    f
}

/// The sweep's lines from the factory's status come first; the queue and
/// the stops are GitHub's, and with GitHub not read the sweep fails there,
/// with no count, no stop and no disk line that would read as none.
#[test]
fn the_sweep_says_health_the_tightest_room_and_demand_and_fails_closed_on_github() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"warn","reasons":["a","b"],"demand":{"waiting":1},"room":{"cycles":3,"slice":2}}"#,
    );
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert_eq!(o.lines(), "health warn a; b|free 2|waiting 1");
    assert!(
        o.err
            .contains("millwright: t1: the ready issues not read: "),
        "{}",
        o.err
    );
    assert_eq!(f.read("gh.log"), "", "nothing through gh");
    // The held issues are read with grep's -a: one non-text byte in the log
    // would make grep report "binary file matches" and print no lines.
    assert!(
        f.read("ssh.log")
            .contains("grep -aE ' (wait|skip) #' ~/tehas/logs/dispatch.log | tail -n 200"),
        "{}",
        f.read("ssh.log")
    );
}

#[test]
fn a_stale_factory_with_no_room_has_no_free_slot() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":true,"state":"pass","reasons":[],"demand":null,"room":null}"#,
    );
    assert_eq!(
        f.run(&["status", "--sweep"]).lines(),
        "health stale|free 0|waiting 0"
    );
}

#[test]
fn a_sweep_with_no_status_fails() {
    let f = sweep_fixture();
    f.sweep_inputs("");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(o.code, 1);
    assert!(
        o.err.contains("millwright: no status from the factory"),
        "{}",
        o.err
    );
    assert!(
        !o.err.contains("not read"),
        "GitHub is not asked: {}",
        o.err
    );
    // tehas exits 1 on fail or stale and still prints the object.
    f.sweep_inputs(r#"{"api":1,"state":"fail","reasons":["down"]}"#);
    let o = f.run_with(&["status", "--sweep"], &[("STATUS_RC", "1")]);
    assert_eq!(o.grep("health"), "health fail down");
}

#[test]
fn the_refresh_slot_is_not_free() {
    let f = sweep_fixture();
    f.sweep_inputs(
        r#"{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":1},"room":{"cycles":3,"slice":1,"refreshes":1}}"#,
    );
    assert_eq!(f.run(&["status", "--sweep"]).grep("free"), "free 0");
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

/// What the factory's command says on stderr comes on to ours, where a
/// pass's transcript keeps it, with every shape of secret hidden and plain
/// lines as they were (IND-G10 N8-5).
#[test]
fn the_factory_s_stderr_comes_on_with_no_secret() {
    let f = F::new();
    f.put("status.json", r#"{"api":1}"#);
    for s in redact::secret_samples() {
        f.put("tehas.err", &s.text);
        let o = f.run(&["status", "--json"]);
        assert_eq!((o.code, o.lines()), (0, r#"{"api":1}"#.to_owned()));
        assert!(!s.shows_in(&o.err), "{:?}: {}", s.shape, o.err);
        assert!(o.err.contains(redact::HIDDEN), "{:?}: {}", s.shape, o.err);
    }
    let plain = format!("{}\n", redact::plain_lines().join("\n"));
    f.put("tehas.err", &plain);
    let o = f.run(&["status", "--json"]);
    assert!(o.err.contains(&plain), "{}", o.err);
}

/// What the factory's status prints comes on to our stdout, which a pass's
/// transcript keeps too, with every shape of secret hidden and plain lines
/// as they were (IND-G10 A8): the object, the text and over MCP the sweep
/// and the hold note.
#[test]
fn the_factory_s_status_comes_on_with_no_secret() {
    let f = F::new();
    let hidden = |o: &Out, s: &redact::Sample, what: &str| {
        assert!(!s.shows_in(&o.out), "{what} {:?}: {}", s.shape, o.out);
        assert!(
            o.out.contains(redact::HIDDEN),
            "{what} {:?}: {}",
            s.shape,
            o.out
        );
    };
    for s in redact::secret_samples() {
        f.put("status.json", &s.text);
        let o = f.run(&["status", "--json"]);
        assert_eq!(o.code, 0, "{:?}", s.shape);
        hidden(&o, &s, "--json");
        f.put("status.txt", &s.text);
        let o = f.run(&["status"]);
        assert_eq!(o.code, 0, "{:?}", s.shape);
        hidden(&o, &s, "the text");
    }
    let plain = format!("{}\n", redact::plain_lines().join("\n"));
    f.put("status.json", &plain);
    assert_eq!(f.run(&["status", "--json"]).out, plain);
    f.put("status.txt", &plain);
    assert_eq!(f.run(&["status"]).out, plain);

    f.mcp(&["MW_GATE=gate"]);
    for s in redact::secret_samples() {
        f.put("mcp.sweep", &s.text);
        hidden(&f.run(&["status", "--sweep"]), &s, "the sweep");
        f.rm("mcp.sweep");
        // The hold note is one line: a sample of more is not one.
        if !s.text.trim_end().contains('\n') {
            f.put("gate.hold", &format!("held stopped by tehas: {}", s.text));
            hidden(&f.run(&["status", "--sweep"]), &s, "the hold");
            f.rm("gate.hold");
        }
    }
    f.put("mcp.sweep", &plain);
    let o = f.run(&["status", "--sweep"]);
    assert!(
        o.out.starts_with(&format!("mcp status-sweep\n{plain}")),
        "{}",
        o.out
    );
}

/// What a read of the host brings is shown with every shape of secret hidden,
/// on both ends, and plain lines as they were: a key block of several lines
/// from its first line on, a line that does not end, and the token at the end
/// of a very long one.
#[test]
fn the_host_s_lines_come_on_with_no_secret() {
    let f = F::new();
    let hidden = |text: &str, s: &redact::Sample| {
        assert!(!s.shows_in(text), "{:?}: {text}", s.shape);
        assert!(text.contains(redact::HIDDEN), "{:?}: {text}", s.shape);
    };
    for s in redact::secret_samples() {
        f.put("host.said", &s.text);
        let o = f.run(&["decisions"]);
        assert_eq!(o.code, 0, "{:?}", s.shape);
        hidden(&o.out, &s);
        hidden(&o.err, &s);
    }
    let plain = format!("{}\n", redact::plain_lines().join("\n"));
    f.put("host.said", &plain);
    let o = f.run(&["decisions"]);
    assert_eq!((o.out, o.err), (plain.clone(), plain));

    let block = redact::secret_samples()
        .into_iter()
        .find(|s| s.shape == redact::Shape::PrivateKey)
        .unwrap();
    f.put(
        "host.said",
        &format!("{}\n{}", "word ".repeat(9000), block.text),
    );
    let o = f.run(&["park-evidence", "12"]);
    let at = o.out.find("== failing checks").unwrap();
    hidden(&o.out[at..], &block);
    assert_eq!(o.out[at..].matches("BEGIN").count(), 0);
    assert_eq!(o.out[at..].matches(redact::HIDDEN).count(), 1);
}

/// A read that broke off, by ssh's loss of the host or a signal that ended
/// the host's command, shows what had come, masked, but for a line that did
/// not end: that may be the first half of a secret, which no mask knows. It
/// is never a section with nothing under it.
#[test]
fn what_came_before_a_read_broke_off_is_shown_with_no_half_of_a_secret() {
    let f = F::new();
    let whole = redact::secret_samples().swap_remove(0);
    f.put("host.said", &format!("one\n{}\ntoken ghp_hal", whole.text));
    for (rc, why) in [
        (
            "255",
            "ssh ended with 255: the host was not reached, or was lost",
        ),
        ("137", "signal 9 ended it"),
    ] {
        f.put("host.rc", rc);
        let o = f.run(&["decisions"]);
        assert_eq!(o.code, 1, "{rc}");
        let shown = format!("one\nfound {} in the log\n", redact::HIDDEN);
        let left_out = "(a line that did not end is left out)\n";
        assert_eq!(o.out, format!("{shown}{left_out}"), "{rc}");
        assert!(
            o.err.starts_with(&format!("{shown}{left_out}")),
            "{}",
            o.err
        );
        assert!(o.err.contains(why), "{}", o.err);
        let o = f.run(&["park-evidence", "12"]);
        assert_eq!(o.code, 2, "{rc}");
        let under = format!("{shown}{left_out}NOT READ TO THE END: {why}\n");
        assert_eq!(o.out.matches(&under).count(), 1, "{}", o.out);
    }
}

/// The gate's last lines, `disk` and `clean` over MCP, and `clean`'s over
/// ssh: hidden before they are cut to the last 60, so a block whose first
/// line is cut off is hidden too.
#[test]
fn the_last_lines_of_disk_and_clean_come_on_with_no_secret() {
    let f = F::new();
    f.mcp(&["MW_GATE=gate"]);
    for s in redact::secret_samples() {
        for (file, args) in [("gate.disk", ["disk"]), ("gate.clean", ["clean"])] {
            f.put(file, &s.text);
            let o = f.run(&args);
            assert_eq!(o.code, 0, "{}", o.err);
            assert!(!s.shows_in(&o.out), "{args:?} {:?}: {}", s.shape, o.out);
            assert!(o.out.contains(redact::HIDDEN), "{args:?} {:?}", s.shape);
        }
    }
    let line = "TWFkZVVwS2V5Qm9keU5vdEFSZWFsS2V5QXRBbGwwMDAw\n";
    let begin = "-----BEGIN RSA PRIVATE KEY-----\n";
    f.put("gate.disk", &format!("{begin}{}freed 1\n", line.repeat(70)));
    let o = f.run(&["disk"]);
    assert!(!o.out.contains(line.trim_end()), "{}", o.out);
    assert_eq!(o.out.lines().last(), Some("freed 1"));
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

/// The host's sections are printed whatever GitHub says; the label changes
/// and the park comment, which are GitHub's, are never printed as none
/// when they were not read, and the verb exits 2.
#[test]
fn park_evidence_reads_the_disk_and_the_runs_and_fails_closed_on_github() {
    let f = F::new();
    f.put(
        "history.json",
        r#"{"api":1,"runs":[{"kind":"work","issue":12,"ended":"2026-01-01T00:00:00Z","outcome":"done","progress": {"step":"develop"},"provider":false},
  {"kind":"work","issue":12,"ended":"2026-01-02T00:00:00Z","outcome":"parked","progress": {"step":"review"},"cap":"verify-failed","failureKind":"test","provider":true}]}"#,
    );
    let o = f.run(&["park-evidence", "12"]);
    assert_eq!(o.code, 2, "{}", o.err);
    assert_eq!(
        o.lines(),
        format!(
            "== disk now (bytes: mount, free, total, floor)|{DISK}|== last runs|\
             2026-01-01T00:00:00Z done step=develop cap=- kind=- provider=false|\
             2026-01-02T00:00:00Z parked step=review cap=verify-failed kind=test provider=true|\
             == label changes by a person since the last end|\
             == park comment|\
             == failing checks (gate lines from the newest run)|run none|\
             == the run's branch and its uncommitted work|{NOT_READ}"
        )
    );
    assert!(
        o.err.contains("millwright: t1: #12 not read: "),
        "{}",
        o.err
    );
    assert_eq!(f.read("gh.log"), "", "nothing through gh");
    assert_eq!(f.run(&["park-evidence"]).code, 64);
    // A disk that cannot be read is said, never left out.
    f.put("df-down", "");
    let o = f.run(&["park-evidence", "12"]);
    assert_eq!(o.out.lines().nth(1), Some("disk unknown"));
}

/// A host that ssh does not reach gives no checks, and says so: it does not
/// read as a run with nothing to show.
#[test]
fn park_evidence_says_of_the_failing_checks_that_the_host_was_not_reached() {
    let f = F::new();
    f.put("host-down", "");
    let o = f.run(&["park-evidence", "12"]);
    assert_eq!(o.code, 2, "{}", o.err);
    let not = "NOT READ TO THE END: ssh ended with 255: the host was not reached, or was lost";
    let at = o.out.find("== failing checks").unwrap();
    let sections: Vec<&str> = o.out[at..].lines().collect();
    assert_eq!(sections.len(), 4, "{sections:?}");
    assert_eq!([sections[1], sections[3]], [not, NOT_READ]);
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

/// A workspace of issue 12 as a cycle keeps it: a commit on `branch`, one file more that is
/// not committed in the worktree `tree`, and git links that name the container's path.
fn kept_work(f: &F, branch: &str, tree: &str) {
    let script = format!(
        r#"set -e; w=$1/home/tehas/work/acme-web-12; mkdir -p "$w"; cd "$w"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
git init -q -b main; git config user.name a; git config user.email a@example.org
echo a >a; git add a; git commit -qm a
git worktree add -q -b '{branch}' '.worktrees/{tree}'
cd '.worktrees/{tree}'; echo b >done.txt; git add done.txt; git commit -qm b; echo c >>a
echo "gitdir: /work/.git/worktrees/{tree}" >.git"#
    );
    let made = std::process::Command::new("bash")
        .args(["-c", &script, "kept"])
        .arg(f.dir.path())
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

/// The lines of `park-evidence 12` from the failing checks on.
fn evidence(f: &F) -> Vec<String> {
    let o = f.run(&["park-evidence", "12"]);
    let at = o.out.find("== failing checks").unwrap();
    o.out[at..].lines().map(|l| l.trim().to_owned()).collect()
}

/// No verb starts a program in a workspace that a cycle left. Every verb is
/// run, over a host that has such a workspace of each driver.
#[test]
fn no_verb_starts_a_program_in_a_kept_workspace() {
    for (branch, tree) in [
        ("lean/issue-12", "lean-12"),
        ("feature/issue-12-a-thing", "issue-12-default"),
    ] {
        let f = F::new();
        kept_work(&f, branch, tree);
        f.put("home/tehas/logs/work-12-1.jsonl", "{}\n");
        f.put(
            "home/tehas/logs/dispatch.log",
            "2026-01-01T00:00:00Z start #12\n",
        );
        f.put("history.json", r#"{"api":1,"runs":[]}"#);
        for name in PLANTED {
            write_exe(
                &f.dir.join("hostbin").join(name),
                "#!/usr/bin/env bash\necho \"${0##*/} $* in $PWD\" >>\"$STUB/started.log\"\n",
            );
        }
        let usage = f.run(&["help"]);
        for verb in VERBS {
            assert!(
                usage.out.contains(verb) || usage.err.contains(verb),
                "{verb} is no verb"
            );
            f.run(&[verb, "12"]);
            f.run(&[verb]);
        }
        let sent = f.read("ssh.log");
        assert!(sent.contains("tehas/work/*-12"), "{sent}");
        assert_eq!(f.read("started.log"), "", "{sent}");
    }
}

#[test]
fn park_evidence_names_the_failing_lines_of_the_lean_drivers_record() {
    let f = F::new();
    f.put("home/tehas/logs/work-12-1.jsonl", "{}\n");
    f.put(
        "home/tehas/work/acme-web-12/.pi/lean-state/12.json",
        r#"{"schema":1,"issue":12,"steps":[{"state":"ci","outcome":{"kind":"red","reason":"full tier\nFAILED: test/a_test.sh: one\nmore"}}]}"#,
    );
    assert_eq!(evidence(&f)[2], "1 FAILED: test/a_test.sh: one");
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
    f.put(
        "gate.hold",
        "held stopped since 2026-11-01T10:00:00Z by tehas: down for the move\n",
    );
    f.rm("ssh.log");
    // The hold is asked first and printed after the factory's own lines;
    // the stops are GitHub's, and not read they fail the sweep.
    let o = f.run(&["status", "--sweep"]);
    assert_eq!(
        (o.code, o.lines()),
        (
            1,
            "mcp status-sweep|held stopped since 2026-11-01T10:00:00Z by tehas: down for the move"
                .into()
        )
    );
    assert!(o.err.contains("t1: the stops not read"), "{}", o.err);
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
    assert_eq!(f.run(&["status", "--sweep"]).grep("held"), "");
}

/// Over MCP the stops are read from GitHub as over SSH, and stops that
/// cannot be read are not no stops: the factory is not asked which were
/// refused, and the sweep fails.
#[test]
fn over_mcp_stops_not_read_fail_the_sweep() {
    let f = F::new();
    f.mcp(&[]);
    f.put("mcp.refused", "refused 6\n");
    let o = f.run(&["status", "--sweep"]);
    assert_eq!((o.code, o.lines()), (1, "mcp status-sweep".into()));
    assert!(
        o.err.contains("millwright: t1: the stops not read: "),
        "{}",
        o.err
    );
    assert_eq!(f.read("mcp.log"), "status-sweep\n");
}

/// The chain is all the code host's: its epic read refused by the port,
/// it prints nothing and exits 2, naming the read.
#[test]
fn chain_says_which_read_github_refused() {
    let f = F::new();
    let w = World::new().named("o/r");
    let site: Arc<dyn Site> =
        seam::faulty(&w, &[(Op::Board(BoardOp::WorkItem), Fault::Unreachable)]);
    let _hosts = Hosts::of(&[("o/r", site)]);
    seam::point(&f.dir.join("mw"), &_hosts);
    let o = f.run(&["chain", "10"]);
    assert_eq!((o.code, o.out.as_str()), (2, ""));
    assert!(
        o.err
            .contains("millwright: t1: chain #10: the adapter was not read (epic): #10: "),
        "{}",
        o.err
    );
    assert_eq!(f.run(&["chain", "x"]).code, 64);
    assert_eq!(f.run(&["chain"]).code, 64);
    // Over MCP it reads the code host the same way.
    f.mcp(&[]);
    assert_eq!(f.run(&["chain", "10"]).code, 2);
}

/// The workshop's answer, or its refusal, is told with an exit of its own, and
/// one that leaves the queue unknown never reads as a queue that moves. The
/// factory is not asked: its host is not set here.
#[test]
fn blockers_asks_the_workshop_what_stands_in_the_queue() {
    let f = F::new();
    f.settings(&[]);
    let o = f.run(&["blockers"]);
    assert_eq!((o.code, o.out.as_str()), (2, ""), "no workshop: {}", o.err);
    let said = "millwright: t1: blockers: the queue was not read";
    assert!(o.err.contains(said), "{}", o.err);
    assert!(o.err.contains("is not on PATH"), "{}", o.err);
    write_exe(&f.dir.join("bin/industry-workshop"), WORKSHOP);
    let now = net::now();
    let edge = queue::Hard {
        from: 6,
        on: 5,
        by: queue::By::Marker,
    };
    let of = |factory: &str, read_at: i64, held: &[(u64, queue::Why)]| {
        let held = held.iter().copied().collect();
        let plan = queue::plan(&[edge], &held, &Default::default()).unwrap();
        let report = queue::report(factory, read_at, &Default::default(), Ok(plan));
        json!({"paused": null, "report": report}).to_string()
    };
    let approval = [(5, queue::Why::Approval)];
    let old = now - i64::try_from(queue::OLDEST_REPORT).unwrap() - 60;
    for (answer, code, says) in [
        (of("t1", now, &[]), 0, ": no dead ends\n"),
        (
            of("t1", now, &approval),
            1,
            ": dead ends\n- #5 needs approval. 1 issue waits on it: #6\n",
        ),
        (of("t1", old, &[]), 2, ": not read: "),
        (of("t2", now, &[]), 2, ": not read: "),
        (json!({"paused": null}).to_string(), 2, ": not read: "),
    ] {
        f.put("queue.json", &answer);
        let o = f.run(&["blockers"]);
        assert_eq!(o.code, code, "{answer}: {} {}", o.out, o.err);
        assert!(o.out.contains(says), "{answer}: {}", o.out);
        assert_eq!(o.err.contains(said), code == 2, "{answer}: {}", o.err);
    }
    // A workshop that refuses is no answer, whatever it printed.
    f.put("queue.json", &of("t1", now, &[]));
    f.put("queue.rc", "1");
    let o = f.run(&["blockers"]);
    assert_eq!((o.code, o.out.as_str()), (2, ""), "{}", o.err);
    assert_eq!(f.run(&["blockers", "5"]).code, 64);
    let asked = f.read("queue.log");
    assert!(asked.lines().all(|l| l == "queue t1"), "{asked}");
    assert_eq!(asked.lines().count(), 6, "{asked}");
    assert_eq!(f.read("ssh.log"), "");
}

#[test]
fn the_github_verbs_get_the_repository_and_keep_their_exits() {
    let f = F::new();
    let o = f.run(&["overlap", "12"]);
    assert_eq!(o.code, 2, "GitHub not read");
    assert!(
        o.err
            .contains("industry-millwright: o/r: overlap: the adapter was not read"),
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

/// Without industry's gate, as in an agent session of the workshop, which
/// holds none, every verb that would go through it says so plainly, and
/// what it then leaves undone: no verb asks the gate, and none passes it
/// over in silence.
#[test]
fn without_a_gate_each_gate_verb_says_the_session_holds_none() {
    let f = F::new();
    f.mcp(&["MW_FACTORY_LOGIN=f-bot[bot]"]);
    let said = |args: &[&str]| {
        let o = f.run(args);
        let line = format!("{}: no gate to industry's host", args[0]);
        assert!(o.err.contains(&line), "{args:?}: {}", o.err);
        assert!(o.err.contains("MW_GATE is unset"), "{args:?}: {}", o.err);
        o
    };
    assert_eq!(said(&["disk"]).code, 69);
    assert_eq!(said(&["clean", "--dry-run"]).code, 69);
    let sweep = said(&["status", "--sweep"]);
    assert!(sweep.err.contains("drained or stopped"), "{}", sweep.err);
    let stale = said(&["stale"]);
    assert!(stale.err.contains("nothing is taken over"), "{}", stale.err);
    let titles = said(&["titles"]);
    assert_eq!(titles.code, 3, "no title is written");
    assert!(titles.err.contains("no title is written"), "{}", titles.err);
    assert!(
        !f.read("ssh.log").lines().any(|l| l.starts_with("gate ")),
        "{}",
        f.read("ssh.log")
    );
}
