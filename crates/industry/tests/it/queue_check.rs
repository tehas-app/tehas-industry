//! `industry queue check` (#1410): the report comes out of the workshop's
//! container, and one that cannot be trusted never says that the queue moves.

use std::collections::BTreeMap;
use std::io;
use std::process;

use industry::{queue_check as read, queue_check_json as json};
use queue::{Hard, Report, Why, code, text};
use serde_json::Value;

const SCHEMA: &str = include_str!("../../../../api/queue-check.schema.json");
const SAMPLE: &str = include_str!("../../../../api/queue-check.sample.json");
const NOW: i64 = 1_800_000_000;

/// The workshop's container: what `cat` of the report's file gives there.
struct Container(io::Result<(i32, String)>);

impl industry_loop::Probe for Container {
    fn state(&self) -> &str {
        "/state"
    }
    async fn exec(&self, args: &[String]) -> io::Result<provision::Output> {
        assert_eq!(args, ["cat", "/state/queue/shop.json"]);
        match &self.0 {
            Ok((status, out)) => Ok(output(*status, out)),
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        }
    }
}

fn output(status: i32, out: &str) -> provision::Output {
    provision::Output {
        status: Some(status),
        stdout: out.as_bytes().to_vec(),
        stderr: "cat: no such file".to_owned(),
        ..Default::default()
    }
}

/// A queue with one of each: #4 waits on a person, #1 and #2 wait on each
/// other by hand, and the app alone says that #6 waits on #5.
fn report() -> Report {
    let link = |from, on, by| Hard { from, on, by };
    let edges = [
        link(3, 4, queue::By::Marker),
        link(1, 2, queue::By::PersonLink),
        link(2, 1, queue::By::PersonLink),
        link(6, 5, queue::By::AppLink),
    ];
    let held = BTreeMap::from([(4, Why::Question)]);
    let plan = queue::plan(&edges, &held, &Default::default()).map_err(|e| e.to_string());
    let mut report = queue::report("shop", NOW - 60, &[9].into(), plan);
    report.stays = vec![queue::Pair { from: 8, on: 7 }];
    report.paused = Some(false);
    report.hold = Some(queue::Hold {
        why: "limit".to_owned(),
        text: "\"holding: the limit allows 0 cycles at once and 0 are running\"".to_owned(),
    });
    report.behind = vec![queue::Behind {
        issue: 10,
        at: queue::At::First,
        holds: vec![11, 12],
        paths: vec!["src/".to_owned()],
    }];
    report
}

async fn checked(got: io::Result<(i32, String)>) -> Report {
    read(&Container(got), "shop", NOW).await
}

#[tokio::test]
async fn the_report_of_the_last_sync_is_printed_as_it_was_kept() {
    let kept = serde_json::to_string(&report()).unwrap();
    let got = checked(Ok((0, kept))).await;
    assert_eq!((&got, code(&got)), (&report(), 1));
    let said = text(&got);
    for line in [
        "dead ends",
        "#4",
        "A later sync takes back the link that says #6 waits on #5",
        "1 open issue did not read: #9",
        "#10 goes first and has not started. 2 issues wait behind it",
        "It says \"holding: the limit allows 0 cycles at once and 0 are running\"",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
}

/// None of them says that the queue moves.
#[tokio::test]
async fn a_report_that_cannot_be_trusted_is_a_queue_that_was_not_read() {
    let with = |change: fn(&mut Report)| {
        let mut r = queue::report(
            "shop",
            NOW - 60,
            &Default::default(),
            Ok(Default::default()),
        );
        assert_eq!(code(&r), 0, "it moves, before the change");
        change(&mut r);
        Ok((0, serde_json::to_string(&r).unwrap()))
    };
    for (got, why) in [
        (Ok((1, String::new())), "no sync has ended yet"),
        (
            Err(io::Error::other("no incus")),
            "it does not run (no incus)",
        ),
        (Ok((0, "{".to_owned())), "does not read"),
        (
            with(|r| r.factory = "other".into()),
            "the report is on other",
        ),
        (with(|r| r.read_at -= 3600), "seconds old"),
        (with(|r| r.read_at += 3600), "ahead of the clock"),
    ] {
        let report = checked(got).await;
        assert_eq!(code(&report), 2, "{why}");
        assert!(text(&report).contains(why), "{why}: {}", text(&report));
    }
}

#[test]
fn the_json_is_the_sample_and_holds_to_the_schema() {
    let printed: Value = serde_json::from_str(&json(&report()).unwrap()).unwrap();
    let sample: Value = serde_json::from_str(SAMPLE).unwrap();
    let whole = serde_json::to_string_pretty(&printed).unwrap();
    assert_eq!(printed, sample, "the command prints:\n{whole}");
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let not_read = queue::report("shop", NOW, &Default::default(), Err("why".into()));
    let not_read = serde_json::from_str(&json(&not_read).unwrap()).unwrap();
    for value in [&printed, &not_read] {
        assert_eq!(testing::check(&schema, value), [""; 0]);
    }
    // Every word of why and by, and a graph over its limit, beside what is said
    // of a queue that was not read.
    let mut words = report();
    let (root, circle) = (words.roots[0].clone(), words.cycles[0].clone());
    let whys = [
        Why::Question,
        Why::Person,
        Why::Elsewhere,
        Why::Unreadable,
        Why::Approval,
        Why::Stopped,
    ];
    words.roots = whys
        .map(|why| queue::Root {
            why,
            ..root.clone()
        })
        .into();
    let bys = [
        queue::By::Marker,
        queue::By::PersonLink,
        queue::By::AppLink,
        queue::By::UnknownLink,
        queue::By::Part,
        queue::By::AppLinkStays,
    ];
    words.cycles[0] = circle;
    words.cycles[0].ask.by = bys.into();
    let many = queue::TooMany {
        found: 300,
        most: 256,
    };
    words.limit.plan = Some(many);
    words.limit.places = Some(many);
    words.not_read = Some(many.to_string());
    let words = serde_json::from_str(&json(&words).unwrap()).unwrap();
    assert_eq!(testing::check(&schema, &words), [""; 0]);
    let mut more = printed;
    more["more"] = 1.into();
    assert_ne!(
        testing::check(&schema, &more),
        [""; 0],
        "the schema is closed"
    );
}

/// Before any machine is asked: words that are none, and a factory that the
/// workshop does not have.
#[test]
fn the_command_takes_a_factory_of_the_workshop_and_nothing_else() {
    let d = testing::TestDir::new("industry-queue-check");
    let repo = crate::refused_command::two_factories(&d);
    let ends = |words: &[&str], more: &[&str]| {
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(words)
            .arg("--repo")
            .arg(&repo)
            .args(more)
            // No program is found: a machine that is asked would be the host's.
            .env("PATH", "")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code().unwrap(), said)
    };
    let (code, said) = ends(&["queue", "check", "acme-web"], &["--json"]);
    assert_eq!(code, 78, "{said}");
    assert!(
        said.contains("acme-web is no factory of [workshop]"),
        "{said}"
    );
    for words in [
        &["queue"][..],
        &["queue", "unblock", "acme-web"],
        &["queue", "check"],
    ] {
        assert_eq!(ends(words, &[]).0, 64, "{words:?}");
    }
    assert_eq!(ends(&["queue", "check", "../x"], &[]).0, 64);
    assert_eq!(ends(&["queue", "check", "acme-web"], &["--apply"]).0, 64);
}

/// A factory that the workshop has is asked for, and another of the industry is
/// not. The container program here has no report to give.
#[test]
fn the_command_asks_for_a_factory_that_the_workshop_has() {
    let d = testing::TestDir::new("industry-queue-check-of-workshop");
    let repo = crate::refused_command::two_factories(&d);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let chat = "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
                model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    std::fs::write(&toml, text + chat).unwrap();
    std::fs::write(
        repo.join("factories/acme-web/millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    testing::write_exe(
        &bin.join(crate::lifecycle_command::MACHINES),
        "#!/bin/sh\nexit 1\n",
    );
    for (factory, code) in [("acme-web", 2), ("acme-api", 78)] {
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["queue", "check", factory, "--repo"])
            .arg(&repo)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(code), "{factory}: {said} {out:?}");
        assert_eq!(
            said.contains(": not read: "),
            code == 2,
            "{factory}: {said}"
        );
    }
}
