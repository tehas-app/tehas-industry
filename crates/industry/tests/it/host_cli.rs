//! The host's commands as the binary keeps them (`host::cli`): who is root,
//! and the factory commands a host runs, which must be the one list of
//! `ops`. The commands themselves have tests of their own, and the two
//! gates in front of `industry upgrade` run here on a fake machine.

use std::io;
use std::path::Path;
use std::process::{self, ExitCode};

use industry::check_project;
use industry::host::cli::{
    check_scratch, check_settings_on, developer_key_on, factory_ops, host_secrets_refused_on,
    is_root, upgrade_gated, want_project,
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

    fn input(&self, program: &str, args: &[String], _: &[u8]) -> io::Result<Output> {
        self.ask(program, args)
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
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l, &mut |_| {});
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
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l, &mut |_| {});
    assert!(
        refused
            .iter()
            .any(|line| line.contains("stop and delete it first")),
        "{refused:?}"
    );
    // The container gone: the same check no longer names it.
    let f = Fake::default();
    f.concierge(false);
    let refused = host_secrets_refused_on(&f, "Uid:\t0\t0\t0\t0\n", &s, &example, &l, &mut |_| {});
    assert!(
        !refused.iter().any(|line| line.contains("concierge")),
        "{refused:?}"
    );
    // A line of its secrets that may have no name is said, not refused.
    f.0.answer("systemd-creds decrypt", 0, "A=1\nc2VjcmV0XZhbHVl==\n");
    let mut said = Vec::new();
    let status = "Uid:\t0\t0\t0\t0\n";
    let after = host_secrets_refused_on(&f, status, &s, &example, &l, &mut |m: &str| {
        said.push(m.to_owned());
    });
    assert!(
        !after.iter().any(|line| line.contains("line 2")),
        "{after:?}"
    );
    let told = |m: &String| {
        m.starts_with(
            "note: industry.env: line 2: has nothing after its name's = but more = or what \
             begins with = or #,",
        )
    };
    assert!(said.iter().any(told), "{said:?}");
    assert!(!said.iter().any(|m| m.contains("c2Vj")), "{said:?}");
}

/// What would stop or change the workshop's create after an upgrade is asked
/// where nothing is replaced yet: one MCP key for two factories is refused,
/// by the names of the two and never the key, and a repository that both name
/// is said.
#[test]
fn the_root_settings_check_asks_what_two_factories_share() {
    let d = TestDir::new("industry-shared-check");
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
    let dir = TestDir::new("industry-host-cli-shared");
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let toml = dir.path().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let chat = "\n[workshop]\nlisten = \"127.0.0.1:8490\"\n\
                factories = [\"acme-web\", \"acme-api\"]\n\
                model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    std::fs::write(&toml, text + chat).unwrap();
    let [web, api] = ["acme-web", "acme-api"].map(|f| dir.path().join("factories").join(f));
    copy_tree(&web, &api);
    let env = std::fs::read_to_string(api.join("instance.env")).unwrap();
    std::fs::write(
        api.join("instance.env"),
        env.replace("acme-web", "acme-api"),
    )
    .unwrap();
    for at in [&web, &api] {
        std::fs::write(at.join("millwright.env"), "MW_BACKLOG=acme/backlog\n").unwrap();
    }
    let s = settings::load(dir.path()).unwrap();
    let f = Fake::default();
    f.concierge(false);
    let key = "mcpkey-0123456789abcdef0123456789abcdef";
    let names = ["INDUSTRY_MCP_KEY_ACME_WEB", "INDUSTRY_MCP_KEY_ACME_API"];
    let secrets = names.map(|n| format!("{n}={key}\n")).concat();
    f.0.answer("systemd-creds decrypt", 0, &secrets);
    let mut said = Vec::new();
    let refused = host_secrets_refused_on(&f, ROOT, &s, dir.path(), &l, &mut |m: &str| {
        said.push(m.to_owned());
    });
    let both = |line: &&String, words: [&str; 2]| words.iter().all(|w| line.contains(w));
    assert!(refused.iter().any(|l| both(&l, names)), "{refused:?}");
    assert!(!refused.iter().chain(&said).any(|l| l.contains(key)));
    let shared = |l: &&String| l.contains("acme/backlog") && both(l, ["acme-web", "acme-api"]);
    assert!(said.iter().any(|l| shared(&l)), "{said:?}");
    // The person stands on the release before, which has these commands.
    let line = refused.iter().find(|l| both(l, names)).unwrap();
    assert!(line.contains("sudo industry secrets set INDUSTRY_MCP_KEY_ACME_"));
    assert!(!line.contains("secrets renew"), "{line}");

    // The check reads the keys from the two layers that the workshop's create
    // reads, the millwright's over the shared one: what a factory's own layer
    // says neither makes nor hides one key for two.
    let another = "mcpkey-fedcba9876543210fedcba9876543210";
    let [of_web, of_api] = names;
    for (industry, millwright, own, one_key) in [
        (
            format!("{of_web}={key}\n"),
            format!("{of_api}={key}\n"),
            another,
            true,
        ),
        (
            format!("{of_web}={key}\n{of_api}={key}\n"),
            String::new(),
            another,
            true,
        ),
        (
            format!("{of_web}={key}\n{of_api}={key}\n"),
            format!("{of_api}={another}\n"),
            key,
            false,
        ),
        (
            format!("{of_web}={key}\n{of_api}={another}\n"),
            String::new(),
            key,
            false,
        ),
    ] {
        let own = format!("{of_api}={own}\n");
        for (layer, text) in [
            ("/industry.env", &industry),
            ("/millwright.env", &millwright),
            ("/acme-api.env", &own),
            ("/acme-web.env", &String::new()),
        ] {
            f.0.answer_containing(&format!("{layer} -"), 0, text);
        }
        let refused = host_secrets_refused_on(&f, ROOT, &s, dir.path(), &l, &mut |_: &str| {});
        let told = refused.iter().any(|l| both(&l, names));
        assert_eq!(told, one_key, "{industry}{millwright}: {refused:#?}");
    }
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

/// The copy 2.1's own upgrade makes in root's folder holds 2.0's names
/// for Obeya as the checkout does: nothing takes them out. The new
/// release's check refuses it with 78, from root and from another user
/// alike, and the checkout is byte for byte what the host's 2.0 program
/// left, still no tree this release loads: the person takes the names out
/// by hand (deploy/README.md, "Obeya from 2.0").
#[test]
fn the_check_of_the_upgrades_copy_refuses_the_obeya_names() {
    let l = obeya_host("industry-check-writes-nothing");
    let before = tree_bytes(&l.settings());
    let copy = l.upgrade().join("settings");
    let _ = std::fs::remove_dir_all(&copy);
    settings::copy(&l.settings(), &copy, true).unwrap();
    for status in [ROOT, OTHER] {
        let got = check_settings_on(status, &l, &copy, None);
        assert_eq!(got, Some(ExitCode::from(78)), "{status}");
        assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
    }
    assert!(settings::load(&l.settings()).is_err());
}

/// A released 2.0 program's upgrade stages its copy in the industry home,
/// not in root's folder. This release's check judges that copy as it
/// judges every other: 2.0's names for Obeya are refused there, nothing
/// is written, and the deploy guide's hand path stands.
#[test]
fn the_check_of_a_2_0_programs_copy_refuses_the_obeya_names() {
    let l = obeya_host("industry-check-2-0-staging");
    let staged = l.home().join("upgrade-settings");
    let _ = std::fs::remove_dir_all(&staged);
    copy_tree(&l.settings(), &staged);
    let before = tree_bytes(&l.settings());
    let got = check_settings_on(ROOT, &l, &staged, None);
    assert_eq!(got, Some(ExitCode::from(78)));
    assert_eq!(tree_bytes(&l.settings()), before, "the check wrote nothing");
}

/// `industry settings check --repo` run as a person runs it: a line of
/// industry.toml that does not parse reaches the terminal with its number
/// and without a token it holds, plain, behind a written line end or
/// behind a colour code.
#[test]
fn settings_check_prints_a_broken_line_without_its_secret() {
    let sample = redact::secret_samples()
        .into_iter()
        .find(|s| s.shape == redact::Shape::HostToken)
        .expect("the corpus has a host's token");
    let mut shown = Vec::new();
    for before in ["", r"x\n", "\u{1b}[31m"] {
        let dir = TestDir::new("industry-check-broken-line-bin");
        let broken = format!("[adapter]\napp_id = 1\nnote = {before}{}\n", sample.value);
        std::fs::write(dir.join("industry.toml"), broken).unwrap();
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["settings", "check", "--repo"])
            .arg(dir.path())
            .output()
            .unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(78), "{before:?}: {said}");
        assert!(
            said.contains("TOML parse error at line 3"),
            "{before:?}: {said}"
        );
        shown.extend(sample.shows_in(&said).then_some(said));
    }
    assert!(shown.is_empty(), "the token shows in {shown:#?}");
}

/// A plugin's version nobody answers for does not pass the check, and is
/// named (#3232). It is the first line on stderr, the one an upgrade reads,
/// also with another plugin that has something to note, which goes to stdout,
/// and with settings that have a note of their own, which comes after.
/// Port 1 of this machine takes no connection.
#[test]
fn settings_check_does_not_pass_a_plugin_version_it_could_not_ask_for() {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = TestDir::new("industry-check-plugin-version");
    testing::copy_example(&example, &dir, settings::adapter_cert_set);
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[mcp]\n");
    for (name, version) in [("alone", ""), ("notes", "version = \"1.2.0\"\n")] {
        text.push_str(&format!(
            "\n[[plugin]]\nname = \"{name}\"\nrepo = \"https://127.0.0.1:1/{name}\"\n{version}commit = \"{}\"\nceiling = \"view\"\n",
            "1".repeat(40)
        ));
    }
    std::fs::write(&toml, text).unwrap();
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["settings", "check", "--repo"])
        .arg(dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{stderr}");
    let first = stderr.lines().next().unwrap_or_default();
    assert!(
        first.starts_with("industry: plugin notes: never confirmed to this host")
            && first.contains(&format!(
                "run `sudo industry settings check --repo {}` once",
                dir.display()
            ))
            && first.contains(": the tag \"v1.2.0\" of "),
        "{stderr}"
    );
    assert!(stderr.contains("[mcp] is ignored"), "{stderr}");
    assert_eq!(
        stdout,
        "industry: plugin alone: it names no version, so it is held by its commit alone\n"
    );
}

/// `industry developer key` on a host set up with `names`: what it says, and
/// its exit code.
fn developer_key(names: Option<&str>, out: &mut impl io::Write) -> (ExitCode, String) {
    let d = TestDir::new("industry-developer-key");
    let l = Layout::under(&d);
    let answers = Answers {
        settings_url: "git@github.com:acme/settings.git".into(),
        settings_dir: None,
        names: names.map(str::to_owned),
    };
    provision::layout::save(&l, &answers).unwrap();
    let alice = settings::Developer {
        name: "alice".into(),
        project: "acme-web".into(),
        pool: "lan".into(),
    };
    let people = [("alice".to_owned(), alice)].into();
    let mut said = String::new();
    let mut say = |line: &str| said += &format!("{line}\n");
    let done = developer_key_on(&Fake::default(), &l, &people, "alice", out, &mut say);
    (done, said)
}

/// The address is under the name init was given, and with none it is not
/// said.
#[test]
fn a_developer_key_has_the_address_of_inits_answer() {
    let mut out = Vec::new();
    let (code, said) = developer_key(Some("example"), &mut out);
    assert_eq!(code, ExitCode::SUCCESS, "{said}");
    assert!(said.contains("http://gateway.example/lan/v1\n"), "{said}");
    assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 1);
    let (code, said) = developer_key(None, &mut out);
    assert_eq!(code, ExitCode::SUCCESS, "{said}");
    assert!(said.contains("no name on the network"), "{said}");
    assert!(!said.contains("http://"), "{said}");
}

/// A key that is not printed is a failure, by its exit code too.
#[test]
fn a_developer_key_that_is_not_printed_fails() {
    let mut full = io::Cursor::new([0u8; 0]);
    let (code, said) = developer_key(Some("example"), &mut full);
    assert_eq!(code, ExitCode::from(1), "{said}");
    assert!(said.contains("was not shown"), "{said}");
    assert!(!said.contains("http://"), "{said}");
}
