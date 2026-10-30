//! `industry factory adopt`: which commands it runs, in what order, and what
//! it refuses before it runs any.

mod common;

use std::path::{Path, PathBuf};
use std::process;

use common::Host;
use industry::adopt::{adopt, adopt_steps, valid_source};
use industry::create::{Ids, Machine, Step};

fn machine() -> Machine<'static> {
    Machine {
        name: "acme-web",
        user: "tehas",
        image: "images:ubuntu/24.04",
        cpus: 4,
        memory_gib: 8,
    }
}

const IDS: Ids = Ids {
    uid: 1001,
    gid: 1001,
};

const API: &str =
    r#"{"api":1,"tehas":"v0.18.0","repo":"acme/web","features":["status","state-move"]}"#;
const API_OLD: &str = r#"{"api":1,"tehas":"v0.17.0","repo":"acme/web","features":["status"]}"#;

fn line(step: &Step) -> String {
    format!("{} {}", step.program, step.args.join(" "))
}

fn host(api: &str) -> Host {
    let h = Host::default();
    h.answer("incus exec acme-web -- id -u tehas", 0, "1001\n");
    h.answer("incus exec acme-web -- id -g tehas", 0, "1001\n");
    h.answer_containing("tehas api --json", 0, api);
    h
}

#[test]
fn bad_source_exits_78() {
    for bad in [
        "boss@host;rm",
        "boss@",
        "@host",
        "host",
        "-oProxyCommand=x@h",
        "-o@host",
        "boss@-host",
        "boss@-oProxyCommand=x",
        "boss@host name",
        "boss@$(id)",
        "",
    ] {
        assert!(!valid_source(bad), "{bad:?}");
    }
    for good in ["boss@192.0.2.8", "boss@tehas-tehas", "a_b.c@h-1.example"] {
        assert!(valid_source(good), "{good:?}");
    }

    let root = std::env::temp_dir().join(format!("industry-adopt-test-{}", process::id()));
    let repo = root.join("repo");
    let _ = std::fs::remove_dir_all(&root);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let run = |from: &str, factory: &str| {
        process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory", "adopt", factory, "--repo"])
            .arg(&repo)
            .args(["--from", from])
            .env("PATH", "")
            .output()
            .unwrap()
    };
    let out = run("boss@host;rm", "acme-web");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("boss@host;rm"), "{err}");
    let out = run("boss@192.0.2.7", "no-such-factory");
    assert_eq!(out.status.code(), Some(78), "a factory not in the settings");
    let _ = std::fs::remove_dir_all(&root);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target: PathBuf = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

#[test]
fn a_factory_without_state_move_is_refused() {
    let h = host(API_OLD);
    let err = adopt(&h, &machine(), "boss@192.0.2.7", false, &mut |_: &str| {}).unwrap_err();
    assert!(err.contains("state-move"), "{err}");
    assert!(!h.ran("bash"), "nothing is copied");
    assert!(!h.ran("ssh"));
    assert!(!h.calls.borrow().iter().any(|c| c.contains("systemctl")));
}

#[test]
fn adopt_runs_the_steps_when_the_machine_has_state_move() {
    let h = host(API);
    let mut said = Vec::new();
    adopt(&h, &machine(), "boss@192.0.2.7", false, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .unwrap();
    let calls = h.calls.borrow();
    let stop = calls.iter().position(|c| c.contains("systemctl")).unwrap();
    let pipe = calls.iter().position(|c| c.starts_with("bash -c")).unwrap();
    assert!(stop < pipe);
}

#[test]
fn a_failed_pipe_fails_the_adopt() {
    let h = host(API);
    h.answer("bash -c", 3, "");
    let err = adopt(&h, &machine(), "boss@192.0.2.7", false, &mut |_: &str| {}).unwrap_err();
    assert!(err.contains("192.0.2.7"), "{err}");
}

#[test]
fn steps_stop_the_units_then_pipe() {
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    assert_eq!(steps.len(), 2);
    let stop = line(&steps[0]);
    assert!(stop.starts_with("incus exec acme-web"), "{stop}");
    assert!(
        stop.ends_with(
            "runuser -u tehas -- systemctl --user stop tehas-*.timer tehas-*.path \
             tehas-energy.service tehas-mcp.service"
        ),
        "{stop}"
    );
    assert_eq!(steps[1].program, "bash");
    assert_eq!(steps[1].args[0], "-c");
    let script = &steps[1].args[1];
    let (pack, unpack) = script.split_once(" | ").expect("one pipe");
    assert!(
        pack.contains("ssh -o BatchMode=yes -- 'boss@192.0.2.7' '. ~/tehas/env.sh && ~/tehas/bin/tehas state pack -'"),
        "{pack}"
    );
    assert!(unpack.starts_with("incus 'exec' 'acme-web'"), "{unpack}");
    assert!(
        unpack.contains("'runuser' '-u' 'tehas' '--' 'tehas' 'state' 'unpack' '-'"),
        "{unpack}"
    );
}

#[test]
fn the_pipe_fails_when_pack_fails() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("industry-adopt-pipe-{}", process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let script = &adopt_steps(&machine(), IDS, "boss@192.0.2.7", false)[1].args[1];
    let run = |ssh: i32, incus: i32| {
        for (name, code) in [("ssh", ssh), ("incus", incus)] {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\ncat >/dev/null\nexit {code}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        process::Command::new("/bin/bash")
            .args(["-c", script])
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .stdin(process::Stdio::null())
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(run(1, 0), Some(1), "pack fails");
    assert_eq!(run(0, 1), Some(1), "unpack fails");
    assert_eq!(run(0, 0), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rehearse_passes_the_flag() {
    let plain = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    let rehearsal = adopt_steps(&machine(), IDS, "boss@192.0.2.7", true);
    assert_eq!(rehearsal[0], plain[0]);
    let (a, b) = (&plain[1].args[1], &rehearsal[1].args[1]);
    assert!(b.contains("state pack --rehearse -'"), "{b}");
    assert!(b.contains("'unpack' '--rehearse' '-'"), "{b}");
    assert!(!a.contains("--rehearse"), "{a}");
    assert_eq!(
        a.replace("state pack -", "state pack --rehearse -")
            .replace("'unpack' '-'", "'unpack' '--rehearse' '-'"),
        *b,
        "nothing else changes"
    );
}

#[test]
fn no_step_starts_a_unit() {
    for rehearse in [false, true] {
        for step in adopt_steps(&machine(), IDS, "boss@192.0.2.7", rehearse) {
            let l = line(&step);
            for word in ["start", "enable", "restart", "reload", "--now"] {
                assert!(
                    !l.split_whitespace().any(|w| w.trim_matches('\'') == word),
                    "{word} in {l}"
                );
            }
        }
    }
}

#[test]
fn the_source_is_quoted_in_the_script() {
    let steps = adopt_steps(&machine(), IDS, "o'brien@host", false);
    assert!(steps[1].args[1].contains(r"'o'\''brien@host'"));
}

#[test]
fn the_stop_step_names_no_glob_that_matches_a_cycle() {
    let steps = adopt_steps(&machine(), IDS, "boss@192.0.2.7", false);
    let stop = line(&steps[0]);
    assert!(
        !stop
            .split_whitespace()
            .any(|w| w == "tehas-*" || w == "'tehas-*'")
    );
    for unit in industry::adopt::STOPPED {
        assert!(!unit.contains('*') || unit.ends_with(".timer") || unit.ends_with(".path"));
        assert!(stop.contains(unit), "{unit} in {stop}");
    }
    assert!(!stop.contains("tehas-cycle"));
}

#[test]
fn the_host_form_parses_and_reaches_adopt() {
    let root = std::env::temp_dir().join(format!("industry-adopt-form-{}", process::id()));
    let repo = root.join("repo");
    let _ = std::fs::remove_dir_all(&root);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // Root's form: explicit --repo, no --secrets. A bad source exits 78 from
    // adopt's own check, which a parse failure (usage) would not.
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "adopt", "acme-web", "--repo"])
        .arg(&repo)
        .args(["--from", "no-at-sign"])
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("no-at-sign"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}
