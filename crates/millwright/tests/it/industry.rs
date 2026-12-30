//! The industry sweep, `scripts/industry status`: the cases
//! `skills/millwright/scripts/test.sh` held, run as callers run it, against a
//! stub `scripts/factory` (`MW_FACTORY_CMD`) that answers from
//! `stub/<factory>.sweep` and `stub/<factory>.stale`, the memory in a scratch
//! file, and a fake GitHub for a person's hold.

use crate::github_reach;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use port_site::testing::Hosts;
use rusqlite::Connection;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Op, World};
use tehas_ports::{AccountKind, Item, Site, Standing, TicketKey};
use testing::fake_http::{Answer, Fake};
use testing::{TestDir, write_exe};

use crate::seam;

fn scripts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts")
}

/// An industry's folder and the fake GitHub its runs reach, whose address
/// is in the folder's `api`.
struct Industry {
    dir: TestDir,
    _fake: Fake,
}

impl std::ops::Deref for Industry {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

/// f1 and f2 of industry i1, f3 of i2, each with the tehas adapter.
fn industry() -> Industry {
    let dir = TestDir::new("mw-industry");
    let conf = dir.join(".config/millwright");
    std::fs::create_dir_all(&conf).unwrap();
    for (ind, fac) in [("i1", "f1"), ("i1", "f2"), ("i2", "f3")] {
        std::fs::write(
            conf.join(format!("{fac}.env")),
            format!("MW_INDUSTRY={ind}\nMW_FACTORY={fac}\nMW_REPO=o/r\nMW_ADAPTER=tehas\n"),
        )
        .unwrap();
    }
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_industry-millwright"),
        dir.join("bin/industry-millwright"),
    )
    .unwrap();
    let d = dir.display();
    // stale answers from <factory>.stale, nothing without one, and exits
    // $STALE_RC; status --sweep from <factory>.sweep, or fails with
    // $SWEEP_ERR on stderr.
    write_exe(
        &dir.join("stub/factory"),
        &format!(
            "#!/usr/bin/env bash\nn=$(basename \"$MW_FACTORY_FILE\" .env)\n\
             if [ \"$*\" = stale ]; then\n  [ -r '{d}/stub/'$n.stale ] && cat '{d}/stub/'$n.stale\n  exit \"${{STALE_RC:-0}}\"\nfi\n\
             [ \"$*\" = \"status --sweep\" ] && [ -r '{d}/stub/'$n.sweep ] || \
             {{ [ -z \"${{SWEEP_ERR:-}}\" ] || printf '%s\\n' \"$SWEEP_ERR\" >&2; exit 1; }}\n\
             cat '{d}/stub/'$n.sweep\n"
        ),
    );
    // A person's hold: the issue from held-<n>.json, else no comment; no
    // stopped issues; fails when `gh-fail` exists.
    github_reach::gh_on_path(&dir.join("bin"));
    let held = dir.to_path_buf();
    let fake = testing::fake_http::start_with(move |a| {
        if held.join("gh-fail").exists() {
            return github_reach::graphql(None);
        }
        let v: serde_json::Value = serde_json::from_str(&a.body).unwrap_or_default();
        let one = held.join(format!("held-{}.json", v["variables"]["number"]));
        let free = || {
            let n = v["variables"]["number"].as_u64().unwrap_or(1);
            Ok::<_, std::io::Error>(github_reach::work_item(n, &[]).to_string())
        };
        let text = std::fs::read_to_string(one).or_else(|_| free()).unwrap();
        // One answer for every question, so no route reads the question:
        // the issue asked, and no stopped issue for the board's list that
        // the sweep over MCP asks.
        let answer = github_reach::of_repo(&text, &v["variables"]);
        Answer::new(200, github_reach::no_list(answer).to_string())
    });
    std::fs::write(dir.join("api"), &fake.url).unwrap();
    Industry { dir, _fake: fake }
}

/// An open ask of f1's on issue `n`, as `mw-mem ask add` records one once
/// GitHub says the issue is open: the sweep reads the memory alone, so the
/// row is written here, the memory made by `mw-mem init` first. Its id.
fn ask_on(dir: &Path, n: i64) -> String {
    let o = script(dir, "mw-mem", &[], &["init"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let db = Connection::open(dir.join("m.db")).unwrap();
    db.execute(
        "INSERT INTO asks (at, industry, factory, issue, question) \
         VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'i1', 'f1', ?1, 'split it?')",
        [n],
    )
    .unwrap();
    db.last_insert_rowid().to_string()
}

fn sweep_file(dir: &Path, fac: &str, text: &str) {
    std::fs::write(dir.join(format!("stub/{fac}.sweep")), text).unwrap();
}

fn stale_file(dir: &Path, fac: &str, lines: &[&str]) {
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(dir.join(format!("stub/{fac}.stale")), text).unwrap();
}

/// Adds a line to a factory's settings file.
fn setting(dir: &Path, fac: &str, line: &str) {
    let p = dir.join(format!(".config/millwright/{fac}.env"));
    let mut text = std::fs::read_to_string(&p).unwrap();
    text.push_str(line);
    text.push('\n');
    std::fs::write(p, text).unwrap();
}

/// `scripts/<name>` with `args`, as factory f1's session runs it, with `env`
/// added (an empty value unsets the key).
fn script(dir: &Path, name: &str, env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut c = Command::new(scripts().join(name));
    c.args(args)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/local/bin:/usr/bin:/bin", dir.join("bin").display()),
        )
        .env("HOME", dir)
        .env("MW_MEMORY", dir.join("m.db"))
        .env("MW_FACTORY_CMD", dir.join("stub/factory"))
        .env("MW_FACTORY", "f1")
        .env("GIT_CEILING_DIRECTORIES", dir)
        .env(
            "MW_GITHUB_API",
            std::fs::read_to_string(dir.join("api")).unwrap_or_default(),
        );
    for (k, v) in env {
        if v.is_empty() {
            c.env_remove(k);
        } else {
            c.env(k, v);
        }
    }
    c.output().unwrap()
}

fn sweep_with(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    script(dir, "industry", env, args)
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).trim_end().to_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).trim_end().to_owned()
}

/// `industry status` with `env`, which must read a factory.
fn status_with(dir: &Path, env: &[(&str, &str)]) -> String {
    let o = sweep_with(dir, env, &["status"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    out(&o)
}

/// The line of factory `fac` in a sweep's output.
fn line_of(out: &str, fac: &str) -> String {
    out.lines()
        .find(|l| l.split(' ').next() == Some(fac))
        .unwrap_or_default()
        .to_owned()
}

fn f1(dir: &Path) -> String {
    line_of(&status_with(dir, &[]), "f1")
}

fn one(dir: &Path, q: &str) -> String {
    Connection::open(dir.join("m.db"))
        .unwrap()
        .query_row(q, [], |r| r.get::<_, rusqlite::types::Value>(0))
        .map(|v| match v {
            rusqlite::types::Value::Integer(n) => n.to_string(),
            rusqlite::types::Value::Text(t) => t,
            other => format!("{other:?}"),
        })
        .unwrap()
}

fn swept(dir: &Path, fac: &str) -> String {
    one(
        dir,
        &format!("select count(*) from observations where key = 'sweep' and factory = '{fac}'"),
    )
}

/// f1 with a stop and a free slot, f2 warned, f3 in another industry.
fn three(dir: &Path) {
    sweep_file(
        dir,
        "f1",
        "health pass\nfree 2\nqueued 1\nstopped 12 2026-01-01T00:00:00Z\n",
    );
    sweep_file(
        dir,
        "f2",
        "health warn The factory is paused.\nfree 0\nqueued 3\n",
    );
    sweep_file(dir, "f3", "health pass\nfree 1\nqueued 2\n");
}

#[test]
fn a_sweep_reads_the_factories_of_this_industry() {
    let dir = industry();
    three(&dir);
    let out = status_with(&dir, &[]);
    let names: Vec<&str> = out.lines().filter_map(|l| l.split(' ').next()).collect();
    assert_eq!(names, ["f1", "f2"]);
    assert_eq!(
        line_of(&out, "f1"),
        "f1 park idle | free 2, queued 1; stopped #12",
        "a stop since the last sweep and a free slot"
    );
    assert_eq!(
        line_of(&out, "f2"),
        "f2 health | free 0, queued 3; warn The factory is paused."
    );
    assert_eq!(swept(&dir, "f2"), "1", "each factory's sweep is recorded");
    assert_eq!(
        f1(&dir),
        "f1 idle | free 2, queued 1",
        "a stop older than the last sweep is not a park"
    );
}

#[test]
fn the_industry_named_is_the_one_swept() {
    let dir = industry();
    three(&dir);
    let o = sweep_with(&dir, &[("MW_FACTORY", "")], &["status", "i2"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(out(&o), "f3 ok | free 1, queued 2");
}

#[test]
fn a_held_factory_says_only_held_and_is_not_recorded() {
    let dir = industry();
    three(&dir);
    status_with(&dir, &[]);
    sweep_file(
        &dir,
        "f2",
        "health warn The factory is paused.\nfree 0\nqueued 3\nstopped 9 2099-01-01T00:00:00Z\n\
         held drained since 2026-11-01T10:00:00Z by tehas: down for the move\n",
    );
    assert_eq!(
        line_of(&status_with(&dir, &[]), "f2"),
        "f2 held | drained since 2026-11-01T10:00:00Z by tehas: down for the move"
    );
    assert_eq!(swept(&dir, "f2"), "1");
}

#[test]
fn a_factory_that_gives_no_status_is_unreadable() {
    let dir = industry();
    three(&dir);
    std::fs::remove_file(dir.join("stub/f2.sweep")).unwrap();
    assert_eq!(
        line_of(&status_with(&dir, &[]), "f2"),
        "f2 unreadable | no status (exit 1)"
    );
    assert_eq!(
        line_of(
            &status_with(
                &dir,
                &[(
                    "SWEEP_ERR",
                    "millwright: no status from the factory\nsecond line"
                )]
            ),
            "f2"
        ),
        "f2 unreadable | no status (exit 1: no status from the factory)",
        "the first line it wrote, without the millwright prefix"
    );
    assert_eq!(swept(&dir, "f2"), "0", "not recorded as swept");
}

#[test]
fn an_mcp_refusal_after_another_line_is_still_a_refusal() {
    let dir = industry();
    three(&dir);
    std::fs::remove_file(dir.join("stub/f2.sweep")).unwrap();
    let refused = "industry-mcp: factory_status: the MCP server refused the request: 403";
    let out = status_with(&dir, &[("SWEEP_ERR", &format!("warning: x\n{refused}"))]);
    assert_eq!(
        line_of(&out, "f2"),
        format!("f2 unreadable | refused: {refused}")
    );
    assert_eq!(swept(&dir, "f2"), "0");
}

#[test]
fn a_sweep_that_reads_no_factory_exits_1() {
    let dir = industry();
    let o = sweep_with(&dir, &[], &["status"]);
    assert_eq!(code(&o), 1);
    let named: Vec<String> = out(&o)
        .lines()
        .map(|l| l.split(" | ").next().unwrap().to_owned())
        .collect();
    assert_eq!(named, ["f1 unreadable", "f2 unreadable"]);
    assert!(err(&o).contains("no factory of i1 was read"), "{}", err(&o));
}

#[test]
fn a_sweep_from_the_health_page_says_the_stops_were_not_read() {
    let dir = industry();
    three(&dir);
    sweep_file(
        &dir,
        "f2",
        "source health-page (mcp refused: 401)\nhealth pass Working on #7.\nfree 0\nwaiting 1\nqueued 3\n",
    );
    assert_eq!(
        line_of(&status_with(&dir, &[]), "f2"),
        "f2 ok | free 0, queued 3; stops not read, health-page (mcp refused: 401)"
    );
    assert_eq!(swept(&dir, "f2"), "0");
}

#[test]
fn a_settings_file_that_does_not_load_exits_78_and_the_rest_are_swept() {
    let dir = industry();
    three(&dir);
    setting(&dir, "f3", "MW_TRAITS=\"shape=blob\"");
    let o = sweep_with(&dir, &[], &["status"]);
    assert_eq!(code(&o), 78);
    assert_eq!(out(&o).lines().count(), 2);
    assert!(
        err(&o).contains("f3.env does not load; not swept"),
        "{}",
        err(&o)
    );
}

/// A sweep that read nothing because no settings file loaded never exits 0:
/// "nothing needs a pass" and "nothing was swept" must not read the same
/// (#1308, #1336).
#[test]
fn a_sweep_where_no_settings_file_loads_exits_78_and_prints_no_factory() {
    let dir = industry();
    three(&dir);
    for f in ["f1", "f2"] {
        setting(&dir, f, "MW_TRAITS=\"shape=blob\"");
    }
    let o = sweep_with(&dir, &[("MW_FACTORY", "")], &["status", "i1"]);
    assert_eq!(code(&o), 78, "{}", err(&o));
    assert_eq!(out(&o), "", "no factory line");
    for f in ["f1", "f2"] {
        assert!(
            err(&o).contains(&format!("{f}.env does not load; not swept")),
            "{}",
            err(&o)
        );
    }
}

#[test]
fn a_stop_that_is_not_a_pass_work_is_not_a_park() {
    let dir = industry();
    three(&dir);
    sweep_file(
        &dir,
        "f1",
        "health pass\nfree 0\nqueued 1\nstopped 12 2099-01-01T00:00:00Z\nstopped 14 2099-01-01T00:00:00Z\n",
    );
    setting(&dir, "f1", "MW_RESERVED=\"12\"");
    let plain = World::new()
        .named("o/r")
        .ticket(12, |t| t.title("t"))
        .ticket(14, |t| t.title("t"));
    let (text, marker) = queue::ticket::hold("alice", "wait for the design", &[]);
    let held = World::new()
        .named("o/r")
        .with_account("alice", AccountKind::Person, Standing::Read)
        .ticket(12, |t| t.title("t"))
        .ticket(14, |t| {
            t.title("t").comment_marked("alice", &text, vec![marker])
        });
    let bin = dir.join("bin");
    let up: Arc<dyn Site> = Arc::new(FakeSite::new(&plain));
    let _up = Hosts::of(&[("o/r", up)]);
    seam::point(&bin, &_up);
    assert_eq!(
        f1(&dir),
        "f1 park | free 0, queued 1; stopped #14",
        "a stop on a reserved issue is not a park"
    );
    let down = seam::faulty(
        &plain,
        &[(Op::Board(BoardOp::WorkItem), Fault::Unreachable)],
    );
    let _down = Hosts::of(&[("o/r", down.clone() as Arc<dyn Site>)]);
    seam::point(&bin, &_down);
    let o = sweep_with(&dir, &[], &["status"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(
        line_of(&out(&o), "f1"),
        "f1 park | free 0, queued 1; stopped #14",
        "a stop whose hold was not read is a park"
    );
    let hold14 = std::num::NonZeroU64::new(14).map(|n| Item::Ticket(TicketKey::Number(n)));
    assert!(
        down.asked()
            .iter()
            .any(|c| c.op == Op::Board(BoardOp::WorkItem) && c.item == hold14),
        "the sweep asked for the hold of #14 and was told nothing: the line alone passes with or without the fault: {:?}",
        down.asked()
    );
    let hheld: Arc<dyn Site> = Arc::new(FakeSite::new(&held));
    let _hheld = Hosts::of(&[("o/r", hheld)]);
    seam::point(&bin, &_hheld);
    assert_eq!(
        f1(&dir),
        "f1 ok | free 0, queued 1",
        "nor one a person holds on GitHub"
    );
    ask_on(&dir, 14);
    assert_eq!(
        f1(&dir),
        "f1 ok | free 0, queued 1",
        "a stop an open ask holds is not a park"
    );
}

#[test]
fn bad_usage_and_no_industry() {
    let dir = industry();
    let o = sweep_with(&dir, &[("MW_FACTORY", "")], &["status"]);
    assert_eq!(code(&o), 78, "no factory or industry");
    assert_eq!(code(&sweep_with(&dir, &[], &[])), 64, "no verb");
    assert_eq!(code(&sweep_with(&dir, &[], &["status", "i1", "x"])), 64);
    assert_eq!(code(&sweep_with(&dir, &[], &["sweep"])), 64);
}

#[test]
fn a_file_system_under_the_floor_is_disk_and_every_reading_is_recorded() {
    let dir = industry();
    sweep_file(
        &dir,
        "f1",
        "health pass\nfree 0\nqueued 1\ndisk / 1073741824 107374182400 32212254720\n",
    );
    sweep_file(
        &dir,
        "f2",
        "health pass\nfree 0\nqueued 1\ndisk /srv 53687091200 107374182400 32212254720\ndisk unknown\n",
    );
    let out = status_with(&dir, &[]);
    assert_eq!(
        line_of(&out, "f1"),
        "f1 disk | free 0, queued 1; disk / 1.0 GiB free, floor 30"
    );
    assert_eq!(
        line_of(&out, "f2"),
        "f2 ok | free 0, queued 1; disk unknown",
        "above the floor, and a reading missing: named, no reason"
    );
    let disk = |f: &str| {
        one(
            &dir,
            &format!(
                "select value from observations where key = 'disk' and factory = '{f}' order by rowid desc limit 1"
            ),
        )
    };
    assert_eq!(disk("f1"), "/=1073741824");
    assert_eq!(disk("f2"), "/srv=53687091200");
}

#[test]
fn abandoned_work_is_stale() {
    let dir = industry();
    sweep_file(&dir, "f1", "health pass\nfree 0\nqueued 1\n");
    sweep_file(&dir, "f2", "health pass\nfree 0\nqueued 1\n");
    stale_file(
        &dir,
        "f1",
        &[
            "stale issue #21 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- t",
            "stale pull #40 issue=22 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- draft=yes conflict=yes also=- takeover=yes t",
            "stale issue #14 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- held by an ask",
            "stale issue #23 last=2026-01-01T00:00:00Z by=o for=1d0h mw=2026-01-01T05:00:00Z acted on",
        ],
    );
    let aid = ask_on(&dir, 14);
    assert_eq!(
        f1(&dir),
        "f1 stale | free 0, queued 1; stale #21 #40",
        "less one the millwright acted on since, and one an ask holds"
    );
    setting(&dir, "f1", "MW_RESERVED=\"22\"");
    assert_eq!(
        f1(&dir),
        "f1 stale | free 0, queued 1; stale #21",
        "a pull request of a reserved issue is not stale work"
    );
    let p = dir.join(".config/millwright/f1.env");
    let text = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, text.replace("MW_RESERVED=\"22\"\n", "")).unwrap();
    Connection::open(dir.join("m.db"))
        .unwrap()
        .execute(
            "update asks set at = '2026-01-01T00:00:00Z' where issue = 14",
            [],
        )
        .unwrap();
    assert_eq!(
        f1(&dir),
        format!("f1 stale | free 0, queued 1; stale #21 #40 ask#{aid}"),
        "an ask older than the hours is stale too"
    );
    std::fs::remove_file(dir.join("stub/f1.stale")).unwrap();
    assert_eq!(
        f1(&dir),
        format!("f1 stale | free 0, queued 1; stale ask#{aid}")
    );
    assert!(
        line_of(&status_with(&dir, &[("STALE_RC", "2")]), "f1")
            .ends_with("; stale unknown (exit 2)")
    );
}

#[test]
fn a_sweep_through_the_adapter_says_why_it_read_nothing() {
    let dir = industry();
    // The sweep asks the board for the factory's stops: an empty world
    // answers none, so a factory that reads answers with its own lines.
    let w = World::new().named("o/r");
    let _hosts = Hosts::of(&[("o/r", Arc::new(FakeSite::new(&w)))]);
    seam::point(&dir.join("bin"), &_hosts);
    let conf = dir.join("mcp");
    std::fs::create_dir_all(dir.join("secrets")).unwrap();
    std::fs::write(dir.join("secrets/INDUSTRY_MCP_KEY_OTHER_F"), "key-other\n").unwrap();
    let w1 = |extra: &str| {
        std::fs::create_dir_all(&conf).unwrap();
        std::fs::write(
            conf.join("w1.env"),
            format!(
                "MW_INDUSTRY=i9\nMW_FACTORY=w1\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_REACH=mcp\n{extra}"
            ),
        )
        .unwrap();
    };
    // The refusal as industry-mcp writes it, or the factory's answer.
    write_exe(
        &dir.join("bin/industry-mcp"),
        "#!/usr/bin/env bash\n[ \"$1\" = status-sweep ] || exit 69\n\
         if [ -n \"${MCP_SAYS:-}\" ]; then echo \"$MCP_SAYS\" >&2; exit 78; fi\n\
         if [ -n \"${MCP_REFUSE:-}\" ]; then\n  echo \"industry-mcp: factory_status: the MCP server refused the request: $MCP_REFUSE (MW_MCP_URL $MW_MCP_URL, MW_MCP_KEY_FILE ${MW_MCP_KEY_FILE##*/})\" >&2\n  exit 1\nfi\n\
         printf '%s\\n' \"$MCP_SWEEP\"\n",
    );
    let other_key = dir.join("secrets/INDUSTRY_MCP_KEY_OTHER_F");
    let factory_cmd = scripts().join("factory");
    let run = |env: &[(&str, &str)]| {
        let mut all = vec![
            ("MW_FACTORY", ""),
            ("MW_CONFIG_DIR", conf.to_str().unwrap()),
            ("MW_FACTORY_CMD", factory_cmd.to_str().unwrap()),
            ("MW_MCP_URL", "http://other"),
            ("MW_MCP_KEY_FILE", other_key.to_str().unwrap()),
        ];
        all.extend_from_slice(env);
        let o = sweep_with(&dir, &all, &["status", "i9"]);
        (code(&o), out(&o))
    };
    w1("MW_MCP_URL=http://w1\n");
    assert_eq!(
        run(&[]).1,
        "w1 unreadable | no status (exit 78: MW_REACH=mcp needs MW_MCP_KEY_FILE)",
        "the adapter stops on a missing setting and the line says which"
    );
    let key = dir.join("secrets/INDUSTRY_MCP_KEY_W1");
    std::fs::write(&key, "key-w1\n").unwrap();
    w1(&format!(
        "MW_MCP_URL=http://w1\nMW_MCP_KEY_FILE={}\n",
        key.display()
    ));
    let (code, refused) = run(&[("MCP_REFUSE", "401")]);
    assert_eq!(code, 1);
    assert_eq!(
        refused,
        "w1 unreadable | refused: industry-mcp: factory_status: the MCP server refused the request: 401 (MW_MCP_URL http://w1, MW_MCP_KEY_FILE INDUSTRY_MCP_KEY_W1)"
    );
    assert_eq!(swept(&dir, "w1"), "0");
    // The note that this run has no gate is written first, and is not the reason.
    let why = "industry-mcp: factory_status: the record of w1 is missing";
    let (code, unread) = run(&[("MCP_SAYS", why)]);
    assert_eq!(code, 1);
    assert_eq!(
        unread,
        format!("w1 unreadable | no status (exit 78: {why})")
    );
    let (code, read) = run(&[("MCP_SWEEP", "health pass\nfree 1\nqueued 2")]);
    assert_eq!(code, 0, "{read}");
    assert_eq!(read.split(';').next().unwrap(), "w1 ok | free 1, queued 2");
    assert_eq!(swept(&dir, "w1"), "1");
    // Where the factory's record is named, nothing of MCP is asked for here.
    let no_key = "MW_MCP_URL=http://w1\nMW_MCP_KEY_FILE=/made-up/no-key\n";
    w1(no_key);
    let (_, unread) = run(&[]);
    assert!(
        unread.contains("MW_MCP_KEY_FILE is not readable"),
        "{unread}"
    );
    w1(&format!("{no_key}MW_READ_RECORDS=/made-up/records\n"));
    let (code, read) = run(&[("MCP_SWEEP", "health pass\nfree 1\nqueued 2")]);
    assert_eq!(code, 0, "the record says what is needed: {read}");
    assert_eq!(swept(&dir, "w1"), "2");
}
