//! `factory disk` through the gate: the factory's own `tehas disk [--full]
//! --json`, asked only of a factory whose `tehas api` names `disk`, and
//! printed as the lines of `factory_api::disk` (#828).

use std::io;
use std::sync::Mutex;

use provision::backend::{Backend, Output, read_disk};

/// tehas's own sample: a factory that lists every feature industry needs.
const API: &str = include_str!("../../../../vendor/tehas/api/api.sample.json");
const NO_DISK: &str = r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit"]}"#;
const DISK: &str = r#"{"api": 1, "time": "2026-11-13T10:00:00Z", "dockerRoot": "/var/lib/docker",
  "filesystems": [{"paths": ["/home/tehas/tehas", "/var/lib/docker"], "mount": "/dev/sda1",
    "freeBytes": 1000, "totalBytes": 9000}]}"#;

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    }
}

/// Answers `tehas api --json` with `api`, and `tehas disk ...` with `disk`.
struct Fake {
    api: Output,
    disk: Output,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn new(api: Output, disk: Output) -> Fake {
        Fake {
            api,
            disk,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{factory} {}", args.join(" ")));
        Ok(if args[0] == "api" {
            self.api.clone()
        } else {
            self.disk.clone()
        })
    }
}

#[tokio::test]
async fn the_disk_is_the_factorys_own_answer_as_lines() {
    let f = Fake::new(out(0, API, ""), out(0, DISK, ""));
    let lines = read_disk(&f, "acme-web", false).await.unwrap();
    assert_eq!(
        lines,
        [
            "fs /home/tehas/tehas 1000 9000 /dev/sda1",
            "fs /var/lib/docker 1000 9000 /dev/sda1",
        ]
    );
    assert_eq!(f.calls(), ["acme-web api --json", "acme-web disk --json"]);

    let f = Fake::new(out(0, API, ""), out(0, DISK, ""));
    read_disk(&f, "acme-web", true).await.unwrap();
    assert_eq!(f.calls()[1], "acme-web disk --full --json");
}

#[tokio::test]
async fn a_factory_without_the_feature_is_not_asked() {
    let f = Fake::new(out(0, NO_DISK, ""), out(0, DISK, ""));
    let e = read_disk(&f, "acme-web", false).await.unwrap_err();
    assert!(e.contains("tehas api: the factory lacks"), "{e}");
    assert_eq!(f.calls(), ["acme-web api --json"]);
}

#[tokio::test]
async fn an_answer_that_does_not_read_is_a_failure_never_an_empty_disk() {
    for (api, disk, said) in [
        (
            out(1, "", "no tehas"),
            out(0, DISK, ""),
            "tehas api: exit 1: no tehas",
        ),
        (out(0, "{}", ""), out(0, DISK, ""), "tehas api: "),
        (
            out(0, API, ""),
            out(78, "", "settings"),
            "tehas disk --json: exit 78: settings",
        ),
        (
            out(0, API, ""),
            out(0, "not json", ""),
            "tehas disk --json: ",
        ),
        (
            out(0, API, ""),
            out(0, &DISK.replace("1000", "null"), ""),
            "a figure is null and says no why",
        ),
    ] {
        let f = Fake::new(api, disk);
        match read_disk(&f, "acme-web", false).await {
            Err(e) => assert!(e.contains(said), "{said}: {e}"),
            other => panic!("{said}: {other:?}"),
        }
    }
}
