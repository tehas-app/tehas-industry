//! `tehas disk [--full] --json` as industry reads it, checked against what
//! the vendored release says of it. v0.30.0 ships no sample of the plain
//! answer yet (tehas#1924 came after it), but `disk-cycles` carries the same
//! `filesystems` and `full`: its sample is read here, and its schema names
//! every field the reader knows. A later pull that adds `disk.sample.json`
//! and `disk.full.json` has them read by the same test, with no change here.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use factory_api::disk::{Disk, disk_args};
use factory_api::{DISK, OPTIONAL};
use serde_json::Value;

fn api_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/tehas/api")
}

/// The vendored answers of `tehas disk`, every form of it, schemas left out.
fn samples() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(api_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("disk") && n.ends_with(".json") && !n.ends_with(".schema.json"))
        .map(|n| {
            let text = fs::read_to_string(api_dir().join(&n)).unwrap();
            (n, text)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn disk_is_a_feature_industry_uses_when_there() {
    assert!(OPTIONAL.contains(&DISK));
    assert_eq!(DISK, "disk");
}

#[test]
fn the_arguments_never_publish() {
    assert_eq!(disk_args(false), ["disk", "--json"]);
    assert_eq!(disk_args(true), ["disk", "--full", "--json"]);
}

#[test]
fn every_vendored_disk_answer_reads() {
    let all = samples();
    assert!(
        all.iter().any(|(n, _)| n == "disk-cycles.sample.json"),
        "{all:?}"
    );
    for (name, text) in all {
        let d = Disk::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!d.filesystems.is_empty(), "{name}");
        // A field read through `#[serde(default)]` parses as none when tehas
        // renames it, so the ones every sample has are asserted.
        assert!(d.generated_at.is_some(), "{name}");
        for f in &d.filesystems {
            assert!(f.mount.is_some() || f.why.is_some(), "{name}: {f:?}");
        }
    }
}

#[test]
fn the_cycles_sample_reads_as_lines() {
    let text = fs::read_to_string(api_dir().join("disk-cycles.sample.json")).unwrap();
    let d = Disk::parse(&text).unwrap();
    assert_eq!(d.docker_root.as_deref(), Some("/var/lib/docker"));
    assert_eq!(
        d.lines(),
        [
            "fs /home/boss/tehas 22348619337728 30723834994688 overlay",
            "fs /var/lib/docker 22348619337728 30723834994688 overlay",
            "fs-other /tmp 5423874048 6442450944 tmpfs",
        ]
    );
}

/// The property names of one object in a schema.
fn names(schema: &Value) -> BTreeSet<String> {
    schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

fn set(words: &[&str]) -> BTreeSet<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The schema names each field the reader reads, and no more: a field tehas
/// renames, drops or adds fails here when the files are pulled again.
#[test]
fn the_reader_knows_every_field_the_schema_names() {
    for file in ["disk-cycles.schema.json", "disk.schema.json"] {
        let path = api_dir().join(file);
        let Ok(text) = fs::read_to_string(&path) else {
            assert_ne!(
                file,
                "disk-cycles.schema.json",
                "{} is vendored",
                path.display()
            );
            continue;
        };
        let s: Value = serde_json::from_str(&text).unwrap();
        let p = &s["properties"];
        let top = names(&s);
        for k in ["api", "time", "dockerRoot", "filesystems", "full"] {
            assert!(top.contains(k), "{file}: {k}");
        }
        assert_eq!(
            names(&p["filesystems"]["items"]),
            set(&["paths", "mount", "freeBytes", "totalBytes", "why"]),
            "{file}"
        );
        let full = &p["full"];
        assert_eq!(
            names(full),
            set(&["places", "docker", "stoppedContainers", "containers"]),
            "{file}"
        );
        let full = &full["properties"];
        assert_eq!(
            names(&full["places"]["items"]),
            set(&["path", "bytes", "cut"]),
            "{file}"
        );
        // From tehas 1.0, `tehas disk` leaves `cut` out of a place whose walk
        // finished instead of naming it `whole`, which the reader stands in.
        let mut cuts = full["places"]["items"]["properties"]["cut"]["enum"].clone();
        if cuts[0] != "whole" {
            cuts.as_array_mut().unwrap().insert(0, "whole".into());
        }
        assert_eq!(
            cuts,
            serde_json::json!(["whole", "entries", "depth", "time", "unreadable"]),
            "{file}"
        );
        assert_eq!(names(&full["docker"]), set(&["state", "lines"]), "{file}");
        assert_eq!(
            full["docker"]["properties"]["state"]["enum"],
            serde_json::json!(["read", "none", "unreadable"]),
            "{file}"
        );
        assert_eq!(
            names(&full["containers"]["items"]),
            set(&["id", "image", "command"]),
            "{file}"
        );
    }
}

/// host/docs/api.md's `--full` answer, every field present.
const FULL: &str = r#"{"api": 1, "generatedAt": "2026-10-31T23:09:32Z", "dockerRoot": "/srv/docker",
 "filesystems": [
   {"paths": ["/home/boss/tehas"], "mount": "/dev/sda1", "freeBytes": 100, "totalBytes": 900},
   {"paths": ["/srv/docker"], "freeBytes": null, "totalBytes": null, "why": "df did not answer in 20 seconds"},
   {"paths": ["/tmp", "/scratch"], "mount": "tmpfs", "freeBytes": 5, "totalBytes": 6}
 ],
 "full": {"places": [
     {"path": "/home/boss/tehas/dev/a.state/target", "bytes": 204800, "cut": "whole"},
     {"path": "/home/boss/.pi/agent", "bytes": 4096, "cut": "time"},
     {"path": "/home/boss/tehas/locked", "bytes": null, "cut": "unreadable"}
   ],
   "docker": {"state": "read", "lines": ["TYPE\tTOTAL\tACTIVE\tSIZE\tRECLAIMABLE", "Images\t3\t1\t2GB\t1GB (50%)"]},
   "stoppedContainers": 3,
   "containers": [{"id": "ab1", "image": "x", "command": "y z"}, {"id": "cd2", "image": "w"}]}}"#;

#[test]
fn a_full_answer_reads_as_lines() {
    let d = Disk::parse(FULL).unwrap();
    assert_eq!(
        d.lines(),
        [
            "fs /home/boss/tehas 100 900 /dev/sda1",
            "cut fs /srv/docker: df did not answer in 20 seconds",
            "fs-other /tmp 5 6 tmpfs",
            "fs-other /scratch 5 6 tmpfs",
            "place 204800 /home/boss/tehas/dev/a.state/target",
            "place 4096 /home/boss/.pi/agent",
            "cut place /home/boss/.pi/agent: time",
            "place - /home/boss/tehas/locked",
            "cut place /home/boss/tehas/locked: unreadable",
            "docker TYPE TOTAL ACTIVE SIZE RECLAIMABLE",
            "docker Images 3 1 2GB 1GB (50%)",
            "stopped ab1 x y z",
            "stopped cd2 w",
            "stopped 1 more",
        ]
    );
}

/// tehas writes `cut` only when a walk ran out of a bound, as host/docs/api.md's
/// `--full` example shows, though its schema lists `cut` as required.
#[test]
fn a_place_with_no_cut_was_walked_whole() {
    let text = FULL.replace(r#", "cut": "whole""#, "");
    assert!(!text.contains(r#""whole""#));
    let d = Disk::parse(&text).unwrap();
    let full = d.full.as_ref().unwrap();
    assert_eq!(full.places[0].cut, "whole");
    assert_eq!(d.lines(), Disk::parse(FULL).unwrap().lines());
}

#[test]
fn a_tehas_that_names_no_stopped_containers_says_so() {
    let text = FULL
        .replace(r#""stoppedContainers": 3,"#, "")
        .replace(r#""state": "read""#, r#""state": "unreadable""#);
    let lines = Disk::parse(&text).unwrap().lines();
    let tail: Vec<&str> = lines.iter().rev().take(2).map(String::as_str).collect();
    assert_eq!(
        tail,
        [
            "cut stopped: this tehas names the stopped containers only with --publish",
            "cut docker system df",
        ]
    );
}

#[test]
fn an_answer_that_is_not_whole_is_refused() {
    let plain = r#"{"api": 1, "filesystems": [{"paths": ["/h"], "mount": "/", "freeBytes": 1, "totalBytes": 2}]}"#;
    assert!(Disk::parse(plain).is_ok());
    for (bad, why) in [
        (
            plain.replace(r#""api": 1"#, r#""api": 2"#),
            "another version",
        ),
        (
            r#"{"api": 1, "filesystems": []}"#.to_owned(),
            "no file system",
        ),
        (
            plain.replace(r#"["/h"]"#, "[]"),
            "a file system with no path",
        ),
        (
            plain.replace(r#""freeBytes": 1"#, r#""freeBytes": null"#),
            "a null figure with no why",
        ),
        (
            plain
                .replace(r#""freeBytes": 1"#, r#""freeBytes": 0, "why": " ""#)
                .replace(r#""totalBytes": 2"#, r#""totalBytes": null"#),
            "a blank why",
        ),
        (
            FULL.replace(r#""cut": "time""#, r#""cut": "soon""#),
            "a cut tehas does not name",
        ),
        (
            FULL.replace(r#""state": "read""#, r#""state": "maybe""#),
            "a docker state tehas does not name",
        ),
        (FULL.replace(r#""state": "read", "#, ""), "no docker state"),
    ] {
        assert!(Disk::parse(&bad).is_err(), "{why}: {bad}");
    }
}

#[test]
fn the_work_is_the_home_and_the_docker_root() {
    let d = Disk::parse(FULL).unwrap();
    let work: Vec<bool> = d.filesystems.iter().map(|f| d.holds_work(f)).collect();
    assert_eq!(work, [true, true, false]);
}
