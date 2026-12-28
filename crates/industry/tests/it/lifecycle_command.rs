//! `industry factory upgrade` from the command line: what it refuses
//! before it touches a machine, and the journal lines it leaves.

mod back;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;

/// A settings checkout with one factory, `a`, at a tag, made from a release,
/// and its tokens outside it: the files `lifecycle.rs`'s `Dirs::release`
/// writes.
struct Checkout {
    root: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
}

impl Checkout {
    fn release(tag: &str) -> Checkout {
        let root = testing::TestDir::new("industry-lifecycle-test");
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        let from = format!("release_repo = {:?}", "tehas-app/tehas-factory");
        // The vendored kit opens the adapter upstream, so an upgrade is
        // asked for the upstream before a tag is read: the checkout names
        // the gateway's adapter listener, with the certificate of the
        // settings tests copied into the tree for the load to read its pins.
        let cert = repo.join("adapter-cert.pem");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../settings/tests/fixtures/adapter-upstream/current.pem"),
            &cert,
        )
        .unwrap();
        // The factory's own client certificate and key, so an upgrade on
        // the upstream's path does not stop on their absence: the settings'
        // p256 pair, whose public key the pin names (#2634).
        let keys = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/keys");
        let client_cert = repo.join("client.pem");
        let client_key = repo.join("client.key");
        std::fs::copy(keys.join("p256.pem"), &client_cert).unwrap();
        std::fs::copy(keys.join("p256.key"), &client_key).unwrap();
        std::fs::set_permissions(&client_key, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(
            repo.join("industry.toml"),
            format!(
                "[adapter]\napp_id = 123456\n\n\
                 [backend]\nkind = \"incus\"\nuser = \"tehas\"\n{from}\n\n\
                 [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
                 [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 3\n\n\
                 [gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\
                 adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\n\
                 adapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
                cert.display()
            ),
        )
        .unwrap();
        std::fs::write(
            repo.join("models.json"),
            r#"{"providers":{"fleet":{"baseUrl":"http://192.0.2.1:8480/v1","apiKey":"$TEHAS_MODEL_KEY_FLEET","models":[{"id":"m"}]}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), factory_toml(&repo, tag)).unwrap();
        std::fs::write(
            dir.join("instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("models.json"),
            r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"unused"}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let env = secrets.join("a.env");
        std::fs::write(&env, key_line()).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        Checkout {
            root,
            repo,
            secrets,
        }
    }

    /// The temporary folder of the command, made when it is not there.
    fn tmp(&self) -> PathBuf {
        let tmp = self.root.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        tmp
    }

    /// Where the test's `logger` writes, one line per call.
    fn journal_path(&self) -> PathBuf {
        self.root.join("journal")
    }

    /// Where the fake `runuser` writes one line per call.
    fn runuser_log(&self) -> PathBuf {
        self.root.join("runuser-log")
    }

    /// The lines the fake `runuser` wrote: empty when it never ran.
    fn runuser_log_lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.runuser_log())
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Where the fake `id` writes one line per call.
    fn id_log(&self) -> PathBuf {
        self.root.join("id-log")
    }

    /// The lines the fake `id` wrote.
    fn id_log_lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.id_log())
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Where the client files of `release` are.
    fn client_dir(&self) -> PathBuf {
        self.repo.clone()
    }

    /// What `factories/a/factory.toml` says now.
    fn factory(&self) -> String {
        std::fs::read_to_string(self.repo.join("factories/a/factory.toml")).unwrap()
    }
}

/// The App key as the boot secret holds it: the provision fixture, in the
/// base64 an env line takes.
fn key_line() -> String {
    use base64::Engine;
    let pem = include_str!("../../../provision/fixtures/test-app-key.pem");
    format!(
        "INDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(pem)
    )
}

/// The sha256 of the client certificate's subject public key, as the
/// settings' p256 fixture holds it (`keys/p256.spki`).
const CLIENT_SPKI: &str = "20b8d2e92fb4d45260518d3822246adad9202019a60c2a3d5efdabd337a51a93";

/// What `factories/a/factory.toml` says for a factory at `tag`, its client
/// files the ones `release` copies under `root`.
fn factory_toml(root: &Path, tag: &str) -> String {
    format!(
        "tag = {tag:?}\npool = \"main\"\nsize = \"small\"\n\
         adapter_spki = [\"{CLIENT_SPKI}\"]\n\
         adapter_client_cert = \"{root}/client.pem\"\nadapter_client_key = \"{root}/client.key\"\n",
        root = root.display()
    )
}

/// The uid of the test's own process, read the way the command reads it.
fn my_uid() -> u32 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|u| u.split_whitespace().nth(1))
        .and_then(|u| u.parse().ok())
        .expect("the test process names its uid")
}

/// The machine's own `id`, by absolute path, resolved before the fake bin
/// folder goes first on the PATH: the fakes call it by that path, so they
/// stay the only fakes on it.
fn real_id() -> String {
    let out = process::Command::new("sh")
        .arg("-c")
        .arg("command -v id")
        .output()
        .unwrap();
    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert!(path.starts_with('/'), "the machine has an id: {path:?}");
    path
}

/// Run the command itself against the settings of `d`, as its own user:
/// its exit code and its error. `industry` is answered as the test's own
/// user, which is what the elevated run of the command becomes on a host.
fn command(d: &Checkout, tag: &str) -> (i32, String) {
    run_as(d, tag, my_uid())
}

/// The program of the machines, which the tests stand in for.
const MACHINES: &str = "incus";

/// `command`, with the host's `industry` user holding `industry_uid`: a
/// law gives the test's own uid when the caller is meant to be that user,
/// and another uid when it is meant to be a third one.
///
/// A `logger`, an `incus`, a `runuser` and an `id` of the test's come
/// first on the PATH, so the command writes nothing to the test machine's
/// journal and touches no machine; what it gave `logger` is in
/// `d.journal_path()`. The `runuser` is honest, as the machine's own one
/// is: it asks the real `id` who calls it and refuses every caller that is
/// not root with `runuser: may not be used by non-root users`, its own
/// user among them, and runs the old line only for a root caller. A fake
/// that execs the command for any caller hid that every host upgrade
/// stopped at the check of the settings checkout: the elevated run is the
/// industry user, and util-linux's runuser grants that user no run, so a
/// check asking runuser of it stopped every upgrade there (#2710). Each
/// call is written to `d.runuser_log()`, so a law can see whether runuser
/// ran at all. The `id` answers `id -u industry`, the one form the check
/// of the checkout may ask, with `industry_uid`, and execs the machine's
/// own `id` for anything else; each call is written to `d.id_log()`. Any
/// line the `runuser` is given other than the host's one line for a run as
/// a user, `-u <user> -- <cmd>`, is refused with exit 1, so a command that
/// asked the machine another way fails the law that ran it rather than
/// passing on a fake that guessed.
fn run_as(d: &Checkout, tag: &str, industry_uid: u32) -> (i32, String) {
    let machines = "echo 'Error: not allowed in this test' >&2\nexit 1\n";
    typed(
        d,
        &["upgrade", "a"],
        &["--tag", tag],
        machines,
        industry_uid,
    )
}

/// `industry factory <verb>` over the settings of `d`, with `last` at its end
/// and a client of the machines that is the shell script `machines`: see
/// [`run_as`].
fn typed(
    d: &Checkout,
    verb: &[&str],
    last: &[&str],
    machines: &str,
    industry_uid: u32,
) -> (i32, String) {
    let bin = d.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let id = real_id();
    let scripts = [
        (
            "logger",
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
                d.journal_path().display()
            ),
        ),
        (MACHINES, format!("#!/bin/sh\n{machines}")),
        (
            "runuser",
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> '{}' \n\
                 if [ \"$({id} -u)\" != 0 ]; then\n\
                 echo 'runuser: may not be used by non-root users' >&2\n\
                 exit 1\n\
                 fi\n\
                 if [ \"$1\" = -u ] && [ \"$3\" = -- ]; then shift 3; exec \"$@\"; fi\n\
                 echo 'fake runuser: not the line for a run as a user' >&2\n\
                 exit 1\n",
                d.runuser_log().display(),
            ),
        ),
        (
            "id",
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> '{}' \n\
                 if [ \"$#\" -eq 2 ] && [ \"$1\" = -u ] && [ \"$2\" = industry ]; then\n\
                 echo {industry_uid}\n\
                 exit 0\n\
                 fi\n\
                 exec {id} \"$@\"\n",
                d.id_log().display(),
            ),
        ),
    ];
    for (name, text) in scripts {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("factory")
        .args(verb)
        .arg("--repo")
        .arg(&d.repo)
        .arg("--secrets")
        .arg(&d.secrets)
        .args(last)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("TMPDIR", d.tmp())
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run `script` in the settings checkout, failing the test when it fails.
fn sh(dir: &Path, script: &str) {
    let out = process::Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A create and an upgrade begin with the temporary folders that an earlier
/// run left, before anything refuses them, and one that stays changes
/// nothing of how they end.
#[test]
fn a_create_and_an_upgrade_remove_the_temporary_folders_an_earlier_run_left() {
    // Above the most the kernel gives, so no process has it.
    let pid = (1 << 22) + 1;
    let shut_mode = std::fs::Permissions::from_mode;
    for verb in ["create", "upgrade"] {
        let d = Checkout::release("v2.2.30");
        let machines = "echo 'Error: not allowed in this test' >&2\nexit 1\n";
        let run = || typed(&d, &[verb, "a"], &[], machines, my_uid());
        let (plain_code, plain) = run();
        let left = d.tmp().join(format!("industry-create-a-{pid}-0"));
        let shut = d.tmp().join(format!("industry-create-a-{pid}-1"));
        for at in [&left, &shut] {
            std::fs::create_dir(at).unwrap();
            std::fs::write(at.join("file"), "text").unwrap();
        }
        std::fs::set_permissions(&shut, shut_mode(0o000)).unwrap();
        let (code, err) = run();
        std::fs::set_permissions(&shut, shut_mode(0o700)).unwrap();
        let said = [
            format!(
                "a: {}: a temporary folder that an earlier run left stays: ",
                shut.display()
            ),
            format!(
                "a: removed from {} the temporary folders that an earlier run left: \
                 industry-create-a-{pid}-0",
                d.tmp().display()
            ),
        ];
        for line in &said {
            assert!(err.contains(line.as_str()), "{verb}: {line}: {err}");
        }
        assert!(!left.exists(), "{verb}: {err}");
        assert_eq!(code, plain_code, "{verb}: {err}");
        let last = |text: &str| text.lines().last().map(str::to_owned);
        assert_eq!(last(&err), last(&plain), "{verb}");
    }
}

/// Settings that do not read refuse the command early, and what an earlier
/// run left is gone by then, and named.
#[test]
fn a_command_its_settings_refuse_still_removes_the_temporary_folders_left() {
    // Above the most the kernel gives, so no process has it.
    let name = format!("industry-create-a-{}-0", (1 << 22) + 1);
    for verb in ["create", "upgrade"] {
        let d = Checkout::release("v2.2.30");
        std::fs::write(d.repo.join("industry.toml"), "[backend\n").unwrap();
        let left = d.tmp().join(&name);
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("file"), "text").unwrap();
        let (code, err) = typed(&d, &[verb, "a"], &[], "exit 1\n", my_uid());
        let line = format!(
            "a: removed from {} the temporary folders that an earlier run left: {name}",
            d.tmp().display()
        );
        assert!(err.contains(&line), "{verb}: no line of the removal: {err}");
        assert!(!left.exists(), "{verb}: the folder stays: {err}");
        assert_eq!(code, 78, "{verb}: {err}");
        assert!(err.contains("industry.toml"), "{verb}: {err}");
    }
}

#[test]
fn a_tag_that_is_not_a_release_tag_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.2.30");
    let (code, err) = command(&d, "0.9");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("release tag"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml(&d.client_dir(), "v2.2.30"),
        "nothing was written"
    );
    let journal = std::fs::read_to_string(d.journal_path()).unwrap_or_default();
    let lines: Vec<_> = journal.lines().collect();
    assert_eq!(lines.len(), 2, "{journal}");
    assert!(lines[0].starts_with("-t industry-factory -- "), "{journal}");
    assert!(
        lines[0].ends_with(" factory upgrade a: started"),
        "{journal}"
    );
    assert!(
        lines[1].contains(" factory upgrade a: stopped: "),
        "{journal}"
    );
}

/// The client pair left in `factory.toml` on the way back to a 2.1 release:
/// the command ends with the exit of a setting and says what to take out
/// (tehas-app/tehas-industry#3264).
#[test]
fn a_2_1_tag_with_the_client_pair_named_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.2.30");
    let (code, err) = command(&d, "v2.1.7");
    assert_eq!(code, 78, "{err}");
    assert!(
        err.contains("take adapter_client_cert and adapter_client_key out of factories/a/factory.toml, commit that, run the upgrade, and only then take adapter_spki out"),
        "{err}"
    );
    assert_eq!(
        d.factory(),
        factory_toml(&d.client_dir(), "v2.2.30"),
        "nothing was written"
    );
}

/// The program as built refuses by the tehas it carries: a made-up tag past it
/// ends with the exit of a setting, and the machine is only read.
#[test]
fn a_tag_newer_than_industry_carries_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.2.30");
    let asked = d.root.join("asked");
    let machines = format!("echo \"$*\" >> '{}'\nexit 1\n", asked.display());
    let to = ["--tag", "v99.0.0"];
    let (code, err) = typed(&d, &["upgrade", "a"], &to, &machines, my_uid());
    assert_eq!(code, 78, "{err}");
    let pin = include_str!("../../../../vendor/tehas/PIN");
    let says = format!("a: tehas v99.0.0 is newer than {pin}, ");
    assert!(err.contains(&says), "{err}");
    assert!(
        err.contains("run sudo industry upgrade, to a release that knows v99.0.0"),
        "{err}"
    );
    assert_eq!(d.factory(), factory_toml(&d.client_dir(), "v2.2.30"));
    let asked = std::fs::read_to_string(&asked).unwrap_or_default();
    let reads = ["query ", "config get "];
    let read = |l: &str| reads.iter().any(|r| l.contains(r));
    assert!(asked.lines().all(read), "{asked}");
}

#[test]
fn an_uncommitted_factory_toml_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.2.30");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    // A person's edit that is not committed yet.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml(&d.client_dir(), "v2.2.39"),
    )
    .unwrap();
    let (code, err) = command(&d, "v2.2.31");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("not committed"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml(&d.client_dir(), "v2.2.39"),
        "the edit is left to its author"
    );
}

/// The one change that is not committed is the tag that is asked for, in the
/// file or in the index too: the check lets it through, and lets no other
/// through beside it. Real git answers.
#[test]
fn an_uncommitted_tag_alone_does_not_stop_the_upgrade_to_it() {
    for (then, passes) in [
        (":", true),
        ("git add factories", true),
        ("echo '# mine' >> factories/a/factory.toml", false),
        (
            "git add factories && echo '# mine' >> factories/a/factory.toml",
            false,
        ),
        // The file has the tag alone, and the next commit another change.
        (
            "cp factories/a/factory.toml t && echo '# mine' >> factories/a/factory.toml \
             && git add factories && cp t factories/a/factory.toml && rm t",
            false,
        ),
    ] {
        let d = Checkout::release("v2.2.30");
        sh(
            &d.repo,
            "git init -q -b main . && git add factories/a/factory.toml industry.toml \
             && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
        );
        let toml = factory_toml(&d.client_dir(), "v2.2.31");
        std::fs::write(d.repo.join("factories/a/factory.toml"), &toml).unwrap();
        sh(&d.repo, then);
        let (code, err) = command(&d, "v2.2.31");
        assert_eq!(!err.contains("commit them or put"), passes, "{then}: {err}");
        assert_eq!(code != 78, passes, "{then}: {err}");
        assert!(d.factory().starts_with(&toml), "{then}");
    }
}

/// However the committed file writes its tag, what `industry` itself writes
/// there passes. Another line of the file that looks like the tag is another
/// change.
#[test]
fn the_tag_that_industry_wrote_passes_in_every_spelling() {
    const OLD: &str = "tag = \"v2.2.30\"";
    let table = format!("[patrol]\nnote = \"\"\"\n{OLD}\n\"\"\"\n");
    type Spelt<'a> = &'a dyn Fn(String) -> String;
    let spelt: [(&str, Spelt); 9] = [
        ("as add writes it", &|t| t),
        ("close", &|t| t.replace(OLD, "tag=\"v2.2.30\"")),
        ("aligned", &|t| t.replace(OLD, "tag      = \"v2.2.30\"")),
        ("indented", &|t| t.replace(OLD, "  tag = \"v2.2.30\"")),
        ("single quotes", &|t| t.replace(OLD, "tag = 'v2.2.30'")),
        ("a quoted key", &|t| t.replace(OLD, "\"tag\" = \"v2.2.30\"")),
        ("a comment", &|t| t.replace(OLD, &format!("{OLD} # ours"))),
        ("CRLF", &|t| t.replace('\n', "\r\n")),
        ("no line end", &|t| t.trim_end().to_owned()),
    ];
    let change = settings::FactoryChange {
        tag: Some("v2.2.31".to_owned()),
        ..settings::FactoryChange::default()
    };
    let passes = |is: &str, last: &str, write: &dyn Fn(&Checkout)| {
        let d = Checkout::release("v2.2.30");
        std::fs::write(d.repo.join("factories/a/factory.toml"), last).unwrap();
        sh(
            &d.repo,
            "git init -q -b main . && git add factories/a/factory.toml industry.toml \
             && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
        );
        write(&d);
        let now = d.factory();
        assert_ne!(now, last, "{is}");
        let (code, err) = command(&d, "v2.2.31");
        assert_eq!(d.factory(), now, "{is}: {err}");
        assert_eq!(
            code == 78,
            err.contains("commit them or put"),
            "{is}: {err}"
        );
        code != 78
    };
    let plain = |d: &Checkout| factory_toml(&d.client_dir(), "v2.2.30");
    let any = Checkout::release("v2.2.30");
    for (is, spell) in spelt {
        let last = spell(plain(&any));
        let own = |d: &Checkout| {
            settings::set(&d.repo, "a", &change).unwrap();
        };
        assert!(passes(is, &last, &own), "{is}");
    }
    // The second such line is changed, and the tag itself is as it was.
    for first in [OLD, "tag=\"v2.2.30\""] {
        let text = plain(&any).replace(OLD, "");
        let last = format!("{first}\n{text}{table}");
        let at = last.rfind(OLD).unwrap();
        let now = format!(
            "{}{}",
            &last[..at],
            last[at..].replace("v2.2.30", "v2.2.31")
        );
        let other = |d: &Checkout| {
            std::fs::write(d.repo.join("factories/a/factory.toml"), &now).unwrap();
        };
        assert!(!passes(first, &last, &other), "{first}");
    }
}

/// The check of the settings checkout runs git itself when the process
/// already is the industry user: that user is what the elevated run of
/// `sudo industry factory upgrade` becomes on a host, and the machine's
/// runuser refuses every caller that is not root, its own user among
/// them, so a check asking runuser of it stopped every host upgrade. The
/// fake `runuser` refuses here as util-linux's does, and the fake `id`
/// makes this process the industry user.
#[test]
fn a_caller_that_is_the_industry_user_checks_the_checkout_with_git_itself() {
    let me = my_uid();
    let d = Checkout::release("v2.2.30");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    // A person's edit that is not committed yet: the user's own git sees
    // it, and the bump is refused as it is on root's line.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml(&d.client_dir(), "v2.2.39"),
    )
    .unwrap();
    let (code, err) = run_as(&d, "v2.2.31", me);
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("not committed"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml(&d.client_dir(), "v2.2.39"),
        "the edit is left to its author"
    );
    assert_eq!(
        d.runuser_log_lines(),
        Vec::<String>::new(),
        "the industry user asks runuser for nothing, and gets nothing"
    );

    // The same file put back as it was committed: the check passes with
    // the user's own git, and the run goes on until the fake machine
    // answers it, far from the check.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml(&d.client_dir(), "v2.2.30"),
    )
    .unwrap();
    let (code, err) = run_as(&d, "v2.2.31", me);
    assert_eq!(code, 1, "{err}");
    assert!(!err.contains("cannot check"), "{err}");
    assert!(!err.contains("git status"), "{err}");
    assert!(
        err.contains("not allowed in this test"),
        "the run went on to the fake machine: {err}"
    );
    assert_eq!(
        d.runuser_log_lines(),
        Vec::<String>::new(),
        "the industry user asks runuser for nothing, and gets nothing"
    );
    assert_eq!(
        d.id_log_lines(),
        ["-u industry", "-u industry"],
        "the uid of the user is asked once per run, and in no other form"
    );
}

/// A caller that is neither root nor the industry user is refused before
/// the checkout is read, by name: the check answers whether root may
/// later act on settings that user can write, so no third process may
/// drive it. The refusal says who it runs as, who it needs, and how to
/// run the command.
#[test]
fn a_caller_that_is_neither_root_nor_the_industry_user_is_refused_by_name() {
    let me = my_uid();
    let d = Checkout::release("v2.2.30");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    let committed = factory_toml(&d.client_dir(), "v2.2.30");
    // A dirty checkout first: the refusal may not depend on the
    // checkout, because it comes before the checkout is read.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml(&d.client_dir(), "v2.2.39"),
    )
    .unwrap();
    let (code, err) = run_as(&d, "v2.2.31", me + 1);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains(&me.to_string()), "names who it runs as: {err}");
    assert!(
        err.contains("industry"),
        "names the industry user it needs: {err}"
    );
    assert!(
        err.contains(&(me + 1).to_string()),
        "names that user's uid: {err}"
    );
    assert!(err.contains("sudo"), "says how to run it: {err}");
    assert!(!err.contains("cannot check"), "{err}");
    // The same file put back as it was committed: the same refusal, so
    // nothing of the checkout was read either way.
    std::fs::write(d.repo.join("factories/a/factory.toml"), committed.as_str()).unwrap();
    let (code, err2) = run_as(&d, "v2.2.31", me + 1);
    assert_eq!(code, 1, "{err2}");
    assert_eq!(err2, err, "dirty and clean give the same refusal");
    assert_eq!(
        d.factory(),
        committed,
        "no bump was written, dirty or clean"
    );
    assert_eq!(
        d.runuser_log_lines(),
        Vec::<String>::new(),
        "no runuser, and no git behind one"
    );
}

/// The work of a lost terminal goes on: a line it cannot write there does not
/// end it, and the journal still gets its end (tehas-app/tehas-industry#3322).
#[test]
fn a_command_whose_terminal_is_gone_runs_to_its_end() {
    for op in ["create", "upgrade"] {
        let d = Checkout::release("v2.2.30");
        // Makes the test's own programs.
        command(&d, "0.9");
        std::fs::remove_file(d.journal_path()).unwrap();
        let path = std::env::var("PATH").unwrap_or_default();
        let (gone, to) = std::io::pipe().unwrap();
        drop(gone);
        let ended = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory", op, "a", "--repo"])
            .arg(&d.repo)
            .arg("--secrets")
            .arg(&d.secrets)
            .env("PATH", format!("{}:{path}", d.root.join("bin").display()))
            .stderr(to)
            .status()
            .unwrap();
        assert_ne!(ended.code(), Some(101), "{op}: {ended}");
        let journal = std::fs::read_to_string(d.journal_path()).unwrap();
        let last = journal.lines().last().unwrap();
        assert!(
            last.contains(&format!("factory {op} a: stopped: ")),
            "{journal}"
        );
    }
}

/// The work goes on after the terminal it is shown on has gone, whether it
/// prints itself or a program that it runs does, and ends as done: an undrain
/// leaves its end in the journal, and a rehearsed adopt runs two programs that
/// go on printing, more than a pipe holds.
#[test]
fn the_work_outlives_the_terminal_it_is_shown_on() {
    let features: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .chain([factory_api::STORE_CHECK])
        .collect();
    let api =
        serde_json::json!({"api": 1, "tehas": "v2.2.30", "repo": "acme/a", "features": features});
    let prints = "i=0; while [ $i -lt 9000 ]; do i=$((i+1)); echo out $i || exit 9; echo err $i >&2 || exit 9; done; echo done >> done";
    let gone = "touch asked; until [ -e gone ]; do sleep 0.05; done";
    let store =
        r#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"issues":3}}"#;
    for (op, rest, runs) in [
        ("undrain", &[][..], 0),
        ("adopt", &["--from", "boss@192.0.2.7", "--rehearse"][..], 2),
    ] {
        let d = Checkout::release("v2.2.30");
        // Makes the test's own programs.
        command(&d, "0.9");
        std::fs::remove_file(d.journal_path()).unwrap();
        let bin = d.root.join("bin");
        let incus = format!(
            "#!/bin/sh\ncd '{}'\ncase \"$*\" in\n\
             *'id -u tehas' | *'id -g tehas') echo 1000 ;;\n\
             *'limit --json') {gone}; echo '{{\"api\":1,\"state\":\"none\"}}' ;;\n\
             *'api --json') echo '{api}' ;;\n\
             *'state check --json') echo '{store}' ;;\n\
             *' stop '*) {gone}; {prints} ;;\n\
             *unpack*) cat > /dev/null; {prints} ;;\n\
             esac\n",
            bin.display()
        );
        for (name, text) in [
            (MACHINES, incus.as_str()),
            ("ssh", "#!/bin/sh\necho packed\n"),
        ] {
            std::fs::write(bin.join(name), text).unwrap();
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(bin.join(name), mode).unwrap();
        }
        let path = std::env::var("PATH").unwrap_or_default();
        let (mut seen, to) = testing::terminal();
        // The command goes at once, and with it what the test itself holds of
        // the terminal's other end.
        let mut work = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory", op, "a"])
            .args(rest)
            .arg("--repo")
            .arg(&d.repo)
            .env("PATH", format!("{}:{path}", bin.display()))
            .stdin(process::Stdio::null())
            .stdout(to.try_clone().unwrap())
            .stderr(to)
            .spawn()
            .unwrap();
        let mut looks = 0;
        while !bin.join("asked").exists() {
            looks += 1;
            if looks > 1000 || work.try_wait().unwrap().is_some() {
                let _ = work.kill();
                let mut said = String::new();
                let _ = std::io::Read::read_to_string(&mut seen, &mut said);
                panic!("{op}: not asked: {said}");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        drop(seen);
        std::fs::write(bin.join("gone"), "").unwrap();
        assert_eq!(work.wait().unwrap().code(), Some(0), "{op}");
        let done = std::fs::read_to_string(bin.join("done")).unwrap_or_default();
        assert_eq!(done.lines().count(), runs, "{op}: a program was cut");
        let journal = std::fs::read_to_string(d.journal_path()).unwrap_or_default();
        if op == "undrain" {
            let ends: Vec<_> = journal
                .lines()
                .filter_map(|l| l.split_once("factory undrain a: "))
                .map(|(_, end)| end)
                .collect();
            assert_eq!(ends.len(), 2, "{journal}");
            assert_eq!(ends[0], "started");
            assert!(!ends[1].starts_with("stopped: "), "{journal}");
        }
    }
}

/// `--replace-app-key` reaches a create, which refuses it for a factory behind
/// the gateway before it asks any machine. An upgrade takes no such flag.
#[test]
fn a_create_takes_the_flag_that_replaces_the_app_key_and_an_upgrade_does_not() {
    let d = Checkout::release("v2.2.0");
    let machines = "echo 'Error: not allowed in this test' >&2\nexit 1\n";
    let run = |words: &[&str]| typed(&d, words, &[], machines, my_uid());
    let words = "holds no key of the adapter's app, so --replace-app-key has nothing to replace";
    let (code, err) = run(&["create", "a", "--replace-app-key"]);
    assert_eq!(code, 64, "{err}");
    assert!(err.contains(words), "{err}");
    let (_, err) = run(&["create", "a"]);
    assert!(!err.contains(words), "{err}");
    let (code, err) = run(&["upgrade", "a", "--replace-app-key"]);
    assert_eq!(code, 64, "{err}");
    assert!(
        err.contains("usage: industry") && !err.contains(words),
        "{err}"
    );
}
