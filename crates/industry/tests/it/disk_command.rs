//! `industry disk guard` from the command line.

use provision::disk;

/// The binary takes only `--once`, and refuses malformed settings with 78
/// before it reads anything.
#[test]
fn the_command_takes_once_and_fails_closed() {
    let bin = env!("CARGO_BIN_EXE_industry");
    let dir = testing::TestDir::new("industry-disk-cli");
    let d = dir.display().to_string();
    let run = |args: &[&str]| {
        std::process::Command::new(bin)
            .args(args)
            .env_clear()
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(
        run(&["disk", "guard", "--repo", &d, "--state", &d]),
        Some(64)
    );
    assert_eq!(
        run(&["disk", "guard", "--once", "--repo", &d, "--state", &d]),
        Some(78)
    );
    assert!(!dir.join(disk::FINDING).exists());
}

/// A stand-in `incus`: its pool is `/srv/pool`, acme-web answers all it is
/// asked, and the state of acme-api's machine is what the shell line `state`
/// answers.
fn stand_in(state: &str) -> String {
    let api = serde_json::json!({"api": 1, "tehas": "v2.0.0", "repo": "acme/web",
        "features": factory_api::NEEDED});
    format!(
        r#"#!/bin/sh
echo "$*" >> "$0.asked"
case "$*" in
*--project*query*) echo 'Error: --project cannot be used with the query command' >&2; exit 1 ;;
*"storage get"*) echo /srv/pool ;;
*instances/acme-api/state*) {state} ;;
*acme-api*) echo 'Error: asked of a machine that is not there' >&2; exit 1 ;;
*instances/acme-web/state*) echo '{{"status":"Running","disk":{{"root":{{"usage":1024}}}}}}' ;;
*"api --json"*) echo '{api}' ;;
*"--cycles --json"*) echo '{{"api":1,"time":"2026-11-12T09:14:07Z","filesystems":[],"cycles":{{"state":"read","list":[]}}}}' ;;
*"history --json"*) echo '{{"api":1,"runs":[],"next":null}}' ;;
*) echo "Error: not known here: $*" >&2; exit 1 ;;
esac
"#
    )
}

/// A host of the test's, with acme-web and acme-api in its settings.
struct Host {
    d: testing::TestDir,
    repo: std::path::PathBuf,
}

impl Host {
    /// With `project` as the settings' `[backend] project`, if any.
    fn new(project: Option<&str>) -> Host {
        let d = testing::TestDir::new("industry-disk-absent");
        let repo = crate::refused_command::two_factories(&d);
        if let Some(p) = project {
            let at = repo.join("industry.toml");
            let was = std::fs::read_to_string(&at).unwrap();
            let kind = "[backend]\n";
            assert!(was.contains(kind));
            let now = was.replacen(kind, &format!("{kind}project = \"{p}\"\n"), 1);
            std::fs::write(&at, now).unwrap();
        }
        Host { d, repo }
    }

    /// One turn of the guard, the state of acme-api's machine being what the
    /// shell line `state` answers.
    fn guard_of(&self, state: &str) -> (Option<i32>, String, String) {
        let (repo, at) = (self.repo.to_str().unwrap(), self.d.path().to_str().unwrap());
        let words = ["disk", "guard", "--once", "--repo", repo, "--state", at];
        self.run_of(state, &words)
    }

    /// [`Host::run_of`] with a state that fails with `state`.
    fn run(&self, state: &str, words: &[&str]) -> (Option<i32>, String, String) {
        self.run_of(&format!("echo '{state}' >&2; exit 1"), words)
    }

    /// `industry <words> --repo <repo>` with the stand-ins first on its PATH:
    /// its exit code, what it said and what `incus` was asked.
    fn run_of(&self, state: &str, words: &[&str]) -> (Option<i32>, String, String) {
        use std::os::unix::fs::PermissionsExt as _;
        let (bin, _) = crate::gate::fake_bin_with(&self.d, &stand_in(state));
        let df = bin.join("df");
        let text = "#!/bin/sh\necho head\necho '/dev/x 1000000000 500000000 500000000 50% /srv'\n";
        std::fs::write(&df, text).unwrap();
        std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(words)
            .env("PATH", crate::gate::on_path(&bin))
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        let asked = std::fs::read_to_string(bin.join("incus.asked")).unwrap_or_default();
        (
            out.status.code(),
            String::from_utf8_lossy(&said).into_owned(),
            asked,
        )
    }

    /// One turn of the guard.
    fn guard(&self, state: &str) -> (Option<i32>, String, String) {
        self.guard_of(&format!("echo '{state}' >&2; exit 1"))
    }
}

/// A factory whose machine is not made yet is said and the guard exits 0;
/// any other failed read of its state exits 1 (#3393).
#[test]
fn a_machine_not_made_yet_is_said_and_exits_0() {
    let h = Host::new(None);
    let (code, said, _) = h.guard("Error: Instance not found");
    assert_eq!(code, Some(0), "{said}");
    let line = "industry disk: acme-api: no machine yet in the Incus project ";
    assert!(said.contains(line), "{said}");
    assert!(!said.contains("could not read"), "{said}");

    let (code, said, _) = h.guard("Error: Project not found");
    assert_eq!(code, Some(1), "{said}");
    let line = "could not read: acme-api: its machine's state: exit 1: it said \"Error: Project not found\"";
    assert!(said.contains(line), "{said}");
}

/// A factory whose machine is stopped is said and the guard exits 0, however
/// often it runs; a machine that runs and does not answer exits 1.
#[test]
fn a_stopped_machine_is_said_and_exits_0() {
    let stopped = r#"echo '{"status":"Stopped","disk":{"root":{"usage":1024}}}'; exit 0"#;
    let h = Host::new(None);
    for _ in 0..2 {
        let (code, said, asked) = h.guard_of(stopped);
        assert_eq!(code, Some(0), "{said}");
        let line = "industry disk: acme-api: its machine is stopped: it was asked nothing";
        assert!(said.contains(line), "{said}");
        assert!(!said.contains("could not read"), "{said}");
        assert!(!asked.contains("exec acme-api"), "{asked}");
    }
    let (code, said, _) = h.guard_of(&stopped.replace("Stopped", "Running"));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("could not read: acme-api: "), "{said}");
}

/// With `[backend] project` the state is asked with the project in the
/// address: Incus refuses its flag on `query` (#3394). The runs in the
/// machine keep the flag.
#[test]
fn the_guard_reads_a_host_whose_settings_name_a_project() {
    let h = Host::new(Some("tehas-lab"));
    let (code, said, asked) = h.guard("Error: Instance not found");
    assert_eq!(code, Some(0), "{said}");
    let line = "acme-api: no machine yet in the Incus project tehas-lab, or";
    assert!(said.contains(line), "{said}");
    let query = "query /1.0/instances/acme-web/state?project=tehas-lab";
    assert!(asked.lines().any(|l| l == query), "{asked}");
    assert!(
        asked.contains("--project=tehas-lab exec acme-web"),
        "{asked}"
    );

    let (code, said, _) = h.guard("Error: Project not found");
    assert_eq!(code, Some(1), "{said}");
    assert!(!said.contains("no machine yet"), "{said}");
}

/// The project's name goes into an address, so one with a character that
/// means something there is refused where it is read, from the settings and
/// from each command's `--project`, and Incus is asked nothing.
#[test]
fn a_project_that_would_change_the_address_runs_nothing() {
    for bad in ["lab&x=1", "lab#x", "lab?x", "lab%26", "lab/x"] {
        let h = Host::new(Some(bad));
        let (code, said, asked) = h.guard("Error: Instance not found");
        assert_eq!((code, asked.as_str()), (Some(78), ""), "{bad}: {said}");
        assert!(said.contains("backend project"), "{bad}: {said}");

        let h = Host::new(None);
        let repo = h.repo.to_str().unwrap();
        let create = [
            "factory",
            "create",
            "acme-api",
            "--repo",
            repo,
            "--secrets",
            repo,
            "--project",
            bad,
        ];
        let (doctor, upgrade) = (["doctor", "--project", bad], ["upgrade", "--project", bad]);
        let go_on = ["upgrade", "--continue", "v1.2.3", "--project", bad];
        for words in [&create[..], &doctor, &upgrade, &go_on] {
            let (code, said, asked) = h.run("Error: Instance not found", words);
            assert_eq!((code, asked.as_str()), (Some(64), ""), "{words:?}: {said}");
            assert!(said.contains("is not a name"), "{words:?}: {said}");
        }
    }
}
