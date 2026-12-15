//! The host's commands as the binary keeps them (`host::cli`): who is root,
//! and the factory commands a host runs, which must be the one list of
//! `ops`. The commands themselves have tests of their own, and the two
//! gates in front of `industry upgrade` run here on a fake machine.

use std::io;
use std::path::Path;
use std::process::{self, ExitCode};

use industry::check_project;
use industry::host::cli::{
    check_carries, check_scratch, check_settings_on, factory_ops, host_secrets_refused_on, is_root,
    upgrade_gated, want_project,
};
use industry_host::Op;
use provision::Output;
use provision::create::Runner;
use provision::layout::Answers;
use provision::layout::Layout;
use provision::{FakeMachines, Machines, Presence, Target};
use testing::TestDir;
use testing::fake_host::{self, Reply};

/// The three `--project` flags parse, and a value that is not a name stops
/// each command before it loads the settings or asks the host anything
/// (usage, 64). A good value gets past the check: the run goes on to its
/// next door, not to the usage.
#[test]
fn the_project_flag_parses_on_all_three_commands() {
    let run = |args: &[&str]| {
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(args)
            .env("PATH", "")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for (args, what) in [
        (
            vec![
                "factory",
                "create",
                "acme-web",
                "--repo",
                "/nonexistent",
                "--secrets",
                "/nonexistent",
                "--project",
                "Tehas",
            ],
            "factory create",
        ),
        (vec!["doctor", "--project", "lab/x"], "doctor"),
        (vec!["upgrade", "--project", "-lab"], "upgrade"),
    ] {
        let (code, err) = run(&args);
        assert_eq!(code, Some(64), "{what} with a name that is not one: {err}");
        assert!(err.contains("not a name"), "{what}: {err}");
    }
    // A good name passes the check. Create fails later, on the missing
    // settings (78); the host's two ask for root first, which is past the
    // check, not the usage.
    let (code, err) = run(&[
        "factory",
        "create",
        "acme-web",
        "--repo",
        "/nonexistent",
        "--secrets",
        "/nonexistent",
        "--project",
        "tehas-lab",
    ]);
    assert_eq!(code, Some(78), "past the check, at the settings: {err}");
    let (code, err) = run(&["doctor", "--project", "tehas-lab"]);
    assert_eq!(code, Some(77), "past the check, at root: {err}");
    assert!(err.contains("sudo"), "{err}");
    let (code, err) = run(&["upgrade", "--project", "tehas-lab"]);
    assert_eq!(code, Some(77), "past the check, at root: {err}");
}

/// `industry upgrade --continue vX.Y.Z`, the entry a release hands an
/// upgrade over with (#2337): it takes a version and `--project`, never
/// `--version` or `--force`, and asks for root like the upgrade.
#[test]
fn the_hand_over_entry_takes_a_version_and_nothing_of_a_first_run() {
    let run = |args: &[&str]| {
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(args)
            .env("PATH", "")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for args in [
        vec!["upgrade", "--continue"],
        vec!["upgrade", "--continue", "v1.2.3", "--force"],
        vec!["upgrade", "--continue", "v1.2.3", "--version", "v9.0.0"],
        vec!["upgrade", "--version", "v9.0.0", "--continue", "v1.2.3"],
    ] {
        let (code, err) = run(&args);
        assert_eq!(code, Some(64), "{args:?}: {err}");
        assert!(err.contains("industry upgrade --continue vX.Y.Z"), "{err}");
    }
    let (code, err) = run(&["upgrade", "--continue", "v1.2.3", "--project", "-lab"]);
    assert_eq!(code, Some(64), "{err}");
    assert!(err.contains("not a name"), "{err}");
    let (code, err) = run(&["upgrade", "--continue", "v1.2.3"]);
    assert_eq!(code, Some(77), "past the parse, at root: {err}");
    assert!(err.contains("sudo"), "{err}");
}

/// The run's project: the `--project` flag over `[backend] project`, which
/// doctor, upgrade and factory create all resolve through this one
/// function, so the port and the warning agree on one value.
#[test]
fn the_project_flag_wins_over_the_setting() {
    let named = |project: Option<&str>| {
        let dir = testing::TestDir::new("industry-host-cli-example");
        // The example names the gateway's listener certificate at a host
        // path no test host has: the copy carries one that reads beside it.
        testing::copy_example(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
            &dir,
            settings::adapter_cert_set,
        );
        let mut s = settings::load(&dir).unwrap();
        let (user, image, source) = match &s.backend {
            settings::Backend::Incus {
                user,
                image,
                source,
                ..
            } => (user.clone(), image.clone(), source.clone()),
        };
        s.backend = settings::Backend::Incus {
            user,
            image,
            source,
            project: project.map(str::to_owned),
        };
        s
    };
    assert_eq!(
        want_project(Some("flag"), Some(&named(Some("tehas-lab")))).as_deref(),
        Some("flag"),
        "the flag overrides the setting"
    );
    assert_eq!(
        want_project(None, Some(&named(Some("tehas-lab")))).as_deref(),
        Some("tehas-lab"),
        "unset, the setting carries the run"
    );
    assert_eq!(want_project(None, Some(&named(None))).as_deref(), None);
    assert_eq!(want_project(Some("flag"), None).as_deref(), Some("flag"));
    // The flag value is checked as the setting is.
    assert!(check_project(Some("tehas-lab")).is_ok());
    assert!(check_project(None).is_ok());
    for bad in ["", "Tehas", "tehas lab", "-lab", "lab-", "lab/x"] {
        assert!(check_project(Some(bad)).is_err(), "{bad:?} is not a name");
    }
}

#[test]
fn not_root_is_seen_in_proc_status() {
    assert!(is_root("Name:\tindustry\nUid:\t0\t0\t0\t0\n"));
    assert!(!is_root("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"));
    assert!(!is_root("garbage"));
}

#[test]
fn the_host_runs_exactly_the_commands_the_command_parses() {
    // The host's set is the list, not a copy of it: a name added to Op is a
    // command the host runs, and one dropped from it is a command the host
    // refuses.
    assert_eq!(factory_ops().to_vec(), Op::NAMES.to_vec());
    for name in factory_ops() {
        assert!(
            Op::parse(name).is_some(),
            "the host runs {name}, which is not a command"
        );
    }
}

#[test]
fn archive_is_a_command_of_the_host() {
    assert_eq!(Op::parse("archive"), Some(Op::Archive));
    assert!(factory_ops().contains(&"archive"));
}

/// The real machine, faked: the concierge gate asks the machine port's
/// fake world one question, and the host's commands are kept.
#[derive(Default)]
struct Fake(fake_host::Host, FakeMachines);

impl Fake {
    /// The 1.x concierge's container there, stopped, or gone.
    fn concierge(&self, there: bool) {
        let p = if there {
            Presence::Stopped
        } else {
            Presence::Missing
        };
        self.1.machine(&Target::of("concierge").unwrap(), p);
    }

    fn ran(&self, starts: &str) -> bool {
        self.0.ran(starts)
    }
}

fn out(reply: Reply) -> Output {
    let ok = reply.ok();
    Output {
        status: Some(reply.status),
        stdout: reply.stdout,
        stderr: if ok {
            String::new()
        } else {
            "failed".to_owned()
        },
        stderr_bytes: 0,
    }
}

impl Runner for Fake {
    fn machines(&self) -> impl Machines + '_ {
        &self.1
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.1
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(out(self.0.call(program, args)))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(out(self.0.call(program, args)))
    }
}

impl industry_host::HostRunner for Fake {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        provision::over_runner(self)
    }
}

#[test]
fn the_upgrade_refuses_beside_the_concierge_before_it_runs() {
    let f = Fake::default();
    f.concierge(true);
    assert_eq!(upgrade_gated(&f, None, false), Some(ExitCode::from(78)));
    // None of the run's own asking happened: the gate stopped it.
    assert!(!f.ran("uname"), "upgrade::run was reached");
}

/// A root-run `industry settings check` copies the settings into a folder
/// of root's alone, the upgrade's own, made at mode 0700 when it is not
/// there, never into the temporary folder others may write; another user's
/// check copies them into the temporary folder, as before.
#[test]
fn a_root_settings_check_copies_into_a_folder_of_roots_alone() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("industry-check-scratch");
    let l = Layout::under(&d);
    let scratch = check_scratch("Uid:\t0\t0\t0\t0\n", &l).unwrap();
    assert_eq!(scratch.parent(), Some(l.upgrade().as_path()));
    assert_ne!(scratch.parent(), Some(std::env::temp_dir().as_path()));
    let mode = std::fs::metadata(l.upgrade()).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o700, "{mode:o}");
    let other = check_scratch("Uid:\t1000\t1000\t1000\t1000\n", &l).unwrap();
    assert_eq!(other.parent(), Some(std::env::temp_dir().as_path()));
}

#[test]
fn a_concierge_question_not_answered_refuses_both_gates() {
    // A host whose machine tools do not answer is not a host without the
    // container: both gates refuse, as they do beside it.
    let f = Fake::default();
    f.1.unreachable();
    assert_eq!(upgrade_gated(&f, None, false), Some(ExitCode::from(78)));
    assert!(!f.ran("uname"), "upgrade::run was reached");
    let d = TestDir::new("industry-concierge-unanswered");
    let l = Layout::under(&d);
    provision::layout::save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    let dir = testing::TestDir::new("industry-host-cli-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let example = std::path::PathBuf::from(dir.path());
    let s = settings::load(&example).unwrap();
    std::mem::forget(dir);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        refused.iter().any(|line| line
            == "cannot tell whether the container concierge is on this host: \
                cannot reach the machine host; nothing was changed"),
        "{refused:?}"
    );
}

#[test]
fn the_root_settings_check_refuses_with_the_concierge_container() {
    let d = TestDir::new("industry-concierge-check");
    let l = Layout::under(&d);
    provision::layout::save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    let dir = testing::TestDir::new("industry-host-cli-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let example = std::path::PathBuf::from(dir.path());
    let s = settings::load(&example).unwrap();
    std::mem::forget(dir);
    let f = Fake::default();
    f.concierge(true);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        refused
            .iter()
            .any(|line| line.contains("stop and delete it first")),
        "{refused:?}"
    );
    // The container gone: the same check no longer names it.
    let f = Fake::default();
    f.concierge(false);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l);
    assert!(
        !refused.iter().any(|line| line.contains("concierge")),
        "{refused:?}"
    );
}

/// What a root run's `/proc/self/status` looks like, and another user's.
const ROOT: &str = "Uid:\t0\t0\t0\t0\n";
const OTHER: &str = "Uid:\t1000\t1000\t1000\t1000\n";

/// The tree at `from` copied into `to`, which must not exist yet.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

/// A host whose answers are kept and whose settings folder holds the
/// gate's 2.0 Obeya tree: the checkout refuses to load under 2.1, as the
/// host's own 2.0 program still reads it.
fn obeya_host(name: &str) -> Layout {
    let d = TestDir::new(name);
    let l = Layout::under(&d);
    provision::layout::save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/obeya-from-2.0/on-2.0"),
        &l.settings(),
    );
    let refused = format!("{:?}", settings::load(&l.settings()).unwrap_err());
    assert!(
        refused.contains("[obeya] is not read since 2.1"),
        "{refused}"
    );
    std::mem::forget(d);
    l
}

/// The check carries only the copy the upgrade made in root's folder: not
/// another user's run of it, not the checkout, not a folder beside the
/// copy. A 1.0.x upgrade points the check at the checkout itself, where
/// nothing is ever carried (#2335).
#[test]
fn the_check_carries_only_the_upgrades_own_copy() {
    let d = TestDir::new("industry-check-carries");
    let l = Layout::under(&d);
    let copy = l.upgrade().join("settings");
    assert!(check_carries(ROOT, &l, &copy));
    assert!(!check_carries(OTHER, &l, &copy));
    assert!(!check_carries(ROOT, &l, &l.settings()));
    assert!(!check_carries(
        ROOT,
        &l,
        &l.upgrade().join("settings-read-1-2")
    ));
    assert!(!check_carries(
        ROOT,
        &l,
        std::path::Path::new("/var/lib/industry-upgrade/settings")
    ));
    // A released 2.0 program's upgrade stages its copy in the industry
    // home: never carried here, so 2.0's names are judged strictly there
    // (decision 478).
    assert!(!check_carries(ROOT, &l, &l.home().join("upgrade-settings")));
}

/// Every file under `root`, by its path through it and its bytes: the
/// whole tree, so a test can say that nothing under it was written.
fn tree_bytes(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_path_buf();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// The one carrier rule (#2335, decision 478): the check of the upgrade's
/// copy judges and writes nothing. The checkout keeps 2.0's names byte for
/// byte even when the copy passes every gate, and still refuses to load:
/// the upgrade alone carries it, on its own rewrite of that checkout, once
/// its gates have passed. A copy whose carried form loads nothing is
/// refused with 78, again with the checkout as it was.
#[test]
fn the_check_of_the_upgrades_copy_writes_the_checkout_nothing() {
    let l = obeya_host("industry-check-writes-nothing");
    let before = tree_bytes(&l.settings());
    // The copy 2.1's upgrade makes in root's folder, in the carried form.
    let copy = l.upgrade().join("settings");
    let _ = std::fs::remove_dir_all(&copy);
    settings::copy_carried(&l.settings(), &copy).unwrap();
    let got = check_settings_on(ROOT, &l, &copy, None);
    assert_eq!(got, Some(ExitCode::SUCCESS));
    // The check read that copy and wrote nothing back: the checkout is
    // byte for byte what the host's 2.0 program left, still no tree this
    // release loads.
    assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
    assert!(settings::load(&l.settings()).is_err());
    // Another user's run judges the same copy and writes nothing either.
    let got = check_settings_on(OTHER, &l, &copy, None);
    assert_eq!(got, Some(ExitCode::SUCCESS));
    assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
    // A copy whose carried form loads nothing is refused before anything
    // is judged good: here, a factory file that is no TOML, in the copy
    // alone. The checkout is again untouched.
    let broken = "tag = \"v2.0.0\"\n[workshop\nobeya = false\n";
    std::fs::write(copy.join("factories/acme-web/factory.toml"), broken).unwrap();
    let got = check_settings_on(ROOT, &l, &copy, None);
    assert_eq!(got, Some(ExitCode::from(78)));
    assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
}

/// A released 2.0 program's upgrade stages its copy in the industry home,
/// not in root's folder. This release's check judges that copy strictly
/// (decision 478): 2.0's names for Obeya are refused there, nothing is
/// carried, nothing is written, and the deploy guide's manual path stands.
#[test]
fn the_check_of_a_2_0_programs_copy_refuses_the_obeya_names() {
    let l = obeya_host("industry-check-2-0-staging");
    let staged = l.home().join("upgrade-settings");
    let _ = std::fs::remove_dir_all(&staged);
    copy_tree(&l.settings(), &staged);
    assert!(!check_carries(ROOT, &l, &staged));
    let before = tree_bytes(&l.settings());
    let got = check_settings_on(ROOT, &l, &staged, None);
    assert_eq!(got, Some(ExitCode::from(78)));
    assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
}
