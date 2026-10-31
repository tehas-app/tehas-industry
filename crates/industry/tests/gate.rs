//! `industry millwright-gate`: the forced command the chat reaches the host
//! through. It allows status, drain, undrain, and the disk's read and clean of
//! the chat's factories, and refuses everything else, before anything touches
//! a machine.

use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use industry::backend::Incus;
use industry::gate::{Gated, parse};

fn chat() -> settings::Chat {
    settings::Chat {
        listen: "0.0.0.0:8490".parse().unwrap(),
        factories: vec!["acme-web".to_owned()],
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        app_id: 123456,
        installation: 7890123,
        login: "acme-millwright[bot]".to_owned(),
        model: "qwen3.8-flash-next".to_owned(),
        pool: "main".to_owned(),
    }
}

#[test]
fn gate_allows_three_commands() {
    let c = chat();
    assert_eq!(parse("status --json", &c), Ok(Gated::Status));
    assert_eq!(
        parse("factory drain acme-web", &c),
        Ok(Gated::Drain("acme-web".to_owned()))
    );
    assert_eq!(
        parse("factory undrain acme-web", &c),
        Ok(Gated::Undrain("acme-web".to_owned()))
    );
}

#[test]
fn gate_allows_a_read_of_the_factory_api() {
    assert_eq!(
        parse("factory api acme-web", &chat()),
        Ok(Gated::Api("acme-web".to_owned()))
    );
}

#[test]
fn gate_allows_the_disk_read_and_the_cleaner() {
    let c = chat();
    let name = "acme-web".to_owned();
    assert_eq!(
        parse("factory disk acme-web", &c),
        Ok(Gated::Disk {
            name: name.clone(),
            full: false
        })
    );
    assert_eq!(
        parse("factory disk acme-web --full", &c),
        Ok(Gated::Disk {
            name: name.clone(),
            full: true
        })
    );
    assert_eq!(
        parse("factory clean acme-web", &c),
        Ok(Gated::Clean {
            name: name.clone(),
            dry_run: false
        })
    );
    assert_eq!(
        parse("factory clean acme-web --dry-run", &c),
        Ok(Gated::Clean {
            name,
            dry_run: true
        })
    );
}

#[test]
fn gate_refuses_other_factory() {
    for command in [
        "factory drain other",
        "factory api other",
        "factory disk other",
        "factory disk other --full",
        "factory clean other",
        "factory clean other --dry-run",
    ] {
        let e = parse(command, &chat()).unwrap_err();
        assert!(e.contains("other"), "{e}");
    }
}

#[test]
fn gate_refuses_other_commands() {
    for command in [
        "factory stop acme-web",
        "factory upgrade acme-web",
        "factory destroy acme-web --delete-disk",
        "factory drain acme-web --repo /tmp",
        "factory drain",
        "factory api",
        "factory api acme-web --json",
        "factory disk",
        "factory clean",
        "factory disk acme-web --dry-run",
        "factory clean acme-web --full",
        "factory clean acme-web --dry-run --force",
        "factory clean acme-web /home",
        "status",
        "status --json; rm -rf /",
        "status  --json",
        " status --json",
        "status --json\n",
        "status\t--json",
        "factory  drain acme-web",
        "loop --repo x --state y",
        "",
    ] {
        assert!(parse(command, &chat()).is_err(), "{command:?} was allowed");
    }
}

#[test]
fn the_disk_and_the_cleaner_run_as_the_factorys_user() {
    let i = Incus {
        user: "tehas".to_owned(),
    };
    let prefix = [
        "exec",
        "acme-web",
        "--cwd",
        "/home/tehas",
        "--",
        "runuser",
        "-u",
        "tehas",
        "--",
    ];
    let clean = i.clean_args("acme-web", true);
    assert_eq!(clean[..9], prefix);
    assert_eq!(
        clean[9..],
        [
            "env",
            "HOME=/home/tehas",
            "/home/tehas/tehas/bin/tehasbot",
            "clean",
            "--dry-run"
        ]
    );
    assert_eq!(i.clean_args("acme-web", false).last().unwrap(), "clean");
    let disk = i.disk_args("acme-web", false);
    assert_eq!(disk[..9], prefix);
    assert_eq!(disk[9..11], ["bash", "-c"]);
    assert_eq!(disk[12..], ["disk-probe", "/home/tehas", "brief"]);
    assert_eq!(i.disk_args("acme-web", true).last().unwrap(), "full");
}

// --- The command ---------------------------------------------------------------

/// A directory of its own, removed when the test is done.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-gate-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

/// The example settings, in `d/repo`, with `[chat]` for acme-web when
/// `with_chat`.
fn settings_repo(d: &Dir, with_chat: bool) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.0.join("repo");
    copy_tree(&example, &repo);
    if with_chat {
        append(
            &repo.join("industry.toml"),
            "\n[chat]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
             app_id = 123456\ninstallation = 7890123\nlogin = \"acme-millwright[bot]\"\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
        );
        let factory = repo.join("factories/acme-web");
        append(
            &factory.join("instance.env"),
            "TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n",
        );
        std::fs::write(
            factory.join("millwright.env"),
            "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
        )
        .unwrap();
    }
    repo
}

/// Run the gate with `command` as `SSH_ORIGINAL_COMMAND`: its exit code, its
/// output and its error.
fn gate(command: Option<&str>, args: &[&Path]) -> (i32, String, String) {
    let mut cmd = process::Command::new(env!("CARGO_BIN_EXE_industry"));
    cmd.arg("millwright-gate")
        .args(args)
        .env_remove("SSH_ORIGINAL_COMMAND")
        .env("GATE_TEST_SECRET", "s3cr3t-value");
    if let Some(c) = command {
        cmd.env("SSH_ORIGINAL_COMMAND", c);
    }
    let out = cmd.output().expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn gate_exits_77_on_refusal() {
    let d = dir();
    let repo = settings_repo(&d, true);
    for command in [Some("factory stop acme-web"), Some(""), None] {
        let (code, out, err) = gate(command, &[Path::new("--repo"), &repo]);
        assert_eq!(code, 77, "{command:?}: {err}");
        assert!(out.is_empty(), "{out}");
        assert_eq!(err.lines().count(), 1, "one line per request: {err}");
        assert!(err.contains("refused"), "{err}");
        assert!(
            !err.contains("s3cr3t-value"),
            "never the environment: {err}"
        );
    }
    let (_, _, err) = gate(Some("factory stop acme-web"), &[Path::new("--repo"), &repo]);
    assert!(
        err.contains("factory stop acme-web"),
        "names the command: {err}"
    );
}

#[test]
fn gate_exits_78_without_chat() {
    let d = dir();
    let repo = settings_repo(&d, false);
    let (code, out, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("[chat]"), "{err}");
}

#[test]
fn gate_exits_78_on_malformed_settings() {
    let d = dir();
    let repo = settings_repo(&d, true);
    std::fs::remove_file(repo.join("factories/acme-web/millwright.env")).unwrap();
    let (code, _, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("millwright.env"), "{err}");
}

#[test]
fn gate_status_prints_the_snapshot() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.0.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("status.json"), r#"{"at":1763000000,"pools":[]}"#).unwrap();
    let (code, out, err) = gate(
        Some("status --json"),
        &[Path::new("--repo"), &repo, Path::new("--state"), &state],
    );
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(v["at"], 1763000000);
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains("status --json"), "{err}");
}

#[test]
fn gate_status_without_state_exits_78() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let (code, out, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("--state"), "{err}");
}

#[test]
fn gate_needs_repo() {
    let (code, _, _) = gate(Some("status --json"), &[]);
    assert_eq!(code, 64);
}
