//! `industry workshop create` against a fake runner, as `tests/it/create.rs` runs
//! `factory create`: which commands it runs, in what order, what a second
//! run leaves alone, and that no secret is on a command line.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common;

use base64::Engine;
use industry::backend::Output;
use industry::create::Runner;
use industry::host::layout::Layout;
use industry::toolchain;
use industry::workshop::{self, Stop};

const APP_KEY: &str = include_str!("../../../github-app/tests/fixtures/test-app-key.pem");
const GATEWAY_KEY: &str = "gwkey0123456789abcdefghijklmnopqrstuvwxyz";
const MCP_KEY: &str = "mcpkey-acme-web-0123456789abcdef";
const APP_TOKEN: &str = common::MINTED;
const GATE_PUBLIC: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGatePublicKeyOfTheChat industry-workshop-gate";
/// pi-rukas's extension/package.json at the pinned release, as far as the
/// engines go.
const RUKAS_PACKAGE: &str =
    r#"{"name":"@trail-openers/pi-rukas","engines":{"bun":">=1.2.20","npm":">=11.10.0"}}"#;
/// The commit of the newest pi-rukas release in [`RUKAS_TAGS`].
const RUKAS_COMMIT: &str = "1111111111111111111111111111111111111111";
/// pi-rukas's `git ls-remote --tags`: the newest of line 0 is v0.14.50, an
/// annotated tag, and neither the release candidate nor v1 is taken.
const RUKAS_TAGS: &str = "\
2222222222222222222222222222222222222222\trefs/tags/v0.14.9
3333333333333333333333333333333333333333\trefs/tags/v0.14.50
1111111111111111111111111111111111111111\trefs/tags/v0.14.50^{}
4444444444444444444444444444444444444444\trefs/tags/v0.15.0-rc1
5555555555555555555555555555555555555555\trefs/tags/v1.0.0
";
/// How the container's user asks for pi-rukas's tags.
const RUKAS_TAGS_ASK: &str = "incus exec workshop --cwd /home/millwright --env HOME=/home/millwright \
     --env USER=millwright -- runuser -u millwright -- git ls-remote --tags";
/// How the run reads the digest the container has applied.
const APPLIED_READ: &str = "incus exec workshop -- cat /var/lib/industry-workshop/applied";
const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHostKeyOfTheIndustryHost root@host\n";

/// Answers by the start of a command line; anything else exits 0. A
/// command run (not asked) is recorded apart, so a second run can be
/// shown to make nothing.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    asked: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    envs: RefCell<Vec<(String, String)>>,
    inputs: RefCell<Vec<(String, String)>>,
    /// Steps that fail when run, by the start of their command line.
    fails: RefCell<Vec<String>>,
    /// Standard error of an answer, by the start of its command line, in
    /// place of "failed".
    errors: RefCell<BTreeMap<String, String>>,
    /// Commands that cannot be started when asked, by the start of their
    /// command line.
    unstarted: RefCell<Vec<String>>,
    /// The GitHub the token for the clone is minted at.
    github: common::GitHub,
}

impl Fake {
    fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers
            .borrow_mut()
            .insert(starts.to_owned(), (status, stdout.to_owned()));
    }

    /// `starts` exits `status` with `stderr` and prints nothing.
    fn answer_error(&self, starts: &str, status: i32, stderr: &str) {
        self.answer(starts, status, "");
        self.errors
            .borrow_mut()
            .insert(starts.to_owned(), stderr.to_owned());
    }

    /// What a command answers. Only what is asked is answered from the
    /// table: a step that runs succeeds.
    fn reply(&self, line: &str, asked: bool) -> Output {
        if !asked {
            let failed = self.fails.borrow().iter().any(|f| line.starts_with(f));
            return Output {
                status: Some(if failed { 1 } else { 0 }),
                stderr: if failed {
                    "failed".into()
                } else {
                    String::new()
                },
                ..Output::default()
            };
        }
        let answers = self.answers.borrow();
        let best = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len());
        let (status, stdout) = best.map_or((0, String::new()), |(_, v)| v.clone());
        let error = best.and_then(|(k, _)| self.errors.borrow().get(k).cloned());
        Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr: match error {
                Some(e) => e,
                None if status == 0 => String::new(),
                None => "failed".into(),
            },
        }
    }

    fn ran(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }

    fn input_of(&self, contains: &str) -> Option<String> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.contains(contains))
            .map(|(_, t)| t.clone())
    }

    /// Every command line, asked or run, and every environment value.
    fn every_line(&self) -> Vec<String> {
        let mut all = self.asked.borrow().clone();
        all.extend(self.ran.borrow().iter().cloned());
        all.extend(self.envs.borrow().iter().map(|(k, v)| format!("{k}={v}")));
        all
    }
}

fn line(program: &str, args: &[String]) -> String {
    format!("{program} {}", args.join(" "))
}

impl Runner for Fake {
    fn github_api(&self) -> String {
        self.github.url()
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.asked.borrow_mut().push(l.clone());
        if self.unstarted.borrow().iter().any(|u| l.starts_with(u)) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "incus: not found"));
        }
        Ok(self.reply(&l, true))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        Ok(self.reply(&l, false))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs.borrow_mut().extend(env.iter().cloned());
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        self.inputs
            .borrow_mut()
            .push((l.clone(), String::from_utf8_lossy(stdin).into_owned()));
        Ok(self.reply(&l, false))
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn write_mode(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A host under a directory of its own: the example settings with a
/// `[workshop]`, the programs, the skills, its host key and industry's secrets.
struct World {
    root: testing::TestDir,
    l: Layout,
    repo: PathBuf,
    secrets: PathBuf,
    skills: PathBuf,
}

const CHAT: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
                    model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
                    url = \"http://industry.lan\"\nhost_label = \"-host\"\n";

fn world(chat: bool, secrets: &[(&str, &str)]) -> World {
    let root = testing::TestDir::new("industry-workshop-create");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    if chat {
        let toml = repo.join("industry.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap().replace(
            "\nservers = []\n",
            "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
        );
        text.push_str(CHAT);
        std::fs::write(&toml, text).unwrap();
        let factory = repo.join("factories/acme-web");
        std::fs::write(factory.join("millwright.env"), "MW_FACTORY=acme-web\n").unwrap();
        let env = factory.join("instance.env");
        let mut text = std::fs::read_to_string(&env).unwrap();
        text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
        std::fs::write(&env, text).unwrap();
    }
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in industry::workshop::PROGRAMS {
        std::fs::write(l.bin().join(p), format!("the {p} program")).unwrap();
    }
    let skills = root.join("skills");
    for s in workshop::skill_names() {
        std::fs::create_dir_all(skills.join(s)).unwrap();
        std::fs::write(skills.join(s).join("SKILL.md"), format!("# {s}\n")).unwrap();
    }
    let host_key = l.host_key();
    std::fs::create_dir_all(host_key.parent().unwrap()).unwrap();
    std::fs::write(&host_key, HOST_KEY).unwrap();
    let dir = root.join("secrets");
    std::fs::create_dir_all(&dir).unwrap();
    let text: String = secrets.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    write_mode(&dir.join("industry.env"), &text, 0o600);
    World {
        root,
        l,
        repo,
        secrets: dir,
        skills,
    }
}

fn app_key_b64() -> String {
    base64::engine::general_purpose::STANDARD.encode(APP_KEY)
}

fn all_secrets() -> Vec<(&'static str, String)> {
    vec![
        ("INDUSTRY_WORKSHOP_APP_KEY", app_key_b64()),
        ("INDUSTRY_GATEWAY_KEY_MILLWRIGHT", GATEWAY_KEY.to_owned()),
        ("INDUSTRY_MCP_KEY_ACME_WEB", MCP_KEY.to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_ID", "Iv1.client".to_owned()),
        (
            "INDUSTRY_WORKSHOP_CLIENT_SECRET",
            "client-secret".to_owned(),
        ),
    ]
}

fn full_world() -> World {
    let s = all_secrets();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    world(true, &pairs)
}

/// What a container made from scratch answers: nothing is there yet.
fn fresh(f: &Fake) {
    f.answer("incus info workshop", 1, "");
    f.answer("incus exec workshop --", 1, "");
    f.answer_error(
        APPLIED_READ,
        1,
        "cat: /var/lib/industry-workshop/applied: No such file or directory",
    );
    // Nothing under the old names is there either.
    f.answer("incus exec workshop -- sh -c ! ", 0, "");
    f.answer("sh -c test", 1, "");
    f.answer("test -d", 1, "");
    f.answer("grep -qxF", 1, "");
    host_answers(f);
}

/// What the host and the container answer on every run. No container has
/// an old name unless a test says so.
fn host_answers(f: &Fake) {
    f.answer("incus info millwright", 1, "");
    f.answer("incus info foreman", 1, "");
    f.answer(
        "getent passwd industry-gate",
        0,
        "industry-gate:x:997:997::/var/lib/industry-gate:/bin/sh\n",
    );
    f.answer("id -nG industry-gate", 0, "industry-gate\n");
    f.answer(
        "git -C",
        0,
        "git@github.com:example-org/industry-settings.git\n",
    );
    f.answer(
        "incus exec workshop -- cat /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY.pub",
        0,
        GATE_PUBLIC,
    );
    f.answer(
        "incus exec workshop -- cat /home/millwright/pi-rukas/extension/package.json",
        0,
        RUKAS_PACKAGE,
    );
    f.answer(RUKAS_TAGS_ASK, 0, RUKAS_TAGS);
}

fn fix_repo_answers(f: &Fake, w: &World) {
    let r = w.repo.display().to_string();
    f.answer(
        &format!("git -C {r} -c safe.directory=* remote get-url origin"),
        0,
        "git@github.com:example-org/industry-settings.git\n",
    );
    f.answer(
        &format!("git -C {r} -c safe.directory=* rev-parse --show-prefix"),
        0,
        "\n",
    );
}

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    let s = settings::load(&w.repo);
    let s = match s {
        Ok(s) => s,
        Err(p) => panic!("{p}"),
    };
    workshop::create(
        f,
        &w.l,
        &s,
        &w.repo,
        &w.secrets,
        &w.skills,
        &mut |l: &str| said.push(l.to_owned()),
    )
    .map(|()| said)
}

fn position(lines: &[String], contains: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(contains))
        .unwrap_or_else(|| panic!("no line with {contains:?} in {lines:#?}"))
}

#[test]
fn steps_in_order() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let launch = position(&ran, "incus launch images:ubuntu/26.04 workshop");
    assert!(ran[launch].contains("--device eth0,security.port_isolation=true"));
    assert!(ran[launch].contains("-c limits.cpu=2 -c limits.memory=4GiB"));
    assert!(
        !ran[launch].contains("nesting"),
        "no nesting: the chat runs no Docker"
    );
    let t = toolchain::vendored().unwrap();
    let node = format!("https://nodejs.org/dist/v{}/", t.node);
    let bun = format!(
        "https://github.com/oven-sh/bun/releases/download/bun-v{}/",
        t.bun
    );
    let pi = format!(
        "npm install -g --ignore-scripts @earendil-works/pi-coding-agent@{}",
        t.pi
    );
    let rukas = format!("git clone --quiet {}", t.rukas_repo);
    let checkout = format!("checkout -q --detach {RUKAS_COMMIT}");
    let order = [
        "incus launch",
        "useradd --create-home --shell /bin/bash millwright",
        "install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop",
        "install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/tmp",
        "apt-get install",
        node.as_str(),
        bun.as_str(),
        pi.as_str(),
        rukas.as_str(),
        checkout.as_str(),
        "./install.sh",
        "ssh-keygen",
        "/var/lib/industry-workshop/pull-gh/hosts.yml",
        "git clone --quiet --config credential.helper=!gh auth git-credential",
        "/etc/sudoers.d/.industry-gate.new",
        "visudo -cf",
        "/etc/sudoers.d/industry-gate",
        "/var/lib/industry-gate/.ssh/authorized_keys",
        "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_APP_KEY",
        "/home/millwright/.ssh/config",
        "/home/millwright/.pi/agent/models.json",
        "/home/millwright/.config/millwright/acme-web.env",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
        "incus file push",
        "/etc/systemd/system/industry-workshop.service",
        "systemctl daemon-reload",
        "systemctl enable --now industry-workshop-pull.timer",
        "systemctl start industry-workshop-pull.service",
        "systemctl enable industry-workshop-relay.service",
        "systemctl restart industry-workshop-relay.service",
        "systemctl enable industry-workshop.service",
        "systemctl restart industry-workshop.service",
        "/var/lib/industry-workshop/applied",
    ];
    let at: Vec<usize> = order.iter().map(|o| position(&ran, o)).collect();
    for (i, pair) in at.windows(2).enumerate() {
        assert!(
            pair[0] < pair[1],
            "{:?} comes before {:?}: {ran:#?}",
            order[i],
            order[i + 1]
        );
    }
    assert!(
        !ran.iter()
            .any(|l| l.contains("docker") || l.contains("--build")),
        "no sandbox image"
    );
}

/// Moves `[workshop] url`, and adds three factories more than `[workshop]` names:
/// two on the url's name and one on a public name.
fn with_panels(w: &World) {
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    // CHAT sets a url already, which the sign-in needs: this moves it to
    // the name the panels' factories are under.
    let text = text.replace(
        "url = \"http://industry.lan\"\n",
        "url = \"http://industry.tehas\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    for (name, domain) in [
        ("acme-web", "acme-web.tehas"),
        ("acme-api", "acme-api.tehas"),
        ("acme-site", "acme-site.example.org"),
    ] {
        let dir = w.repo.join("factories").join(name);
        if !dir.exists() {
            copy(&w.repo.join("factories/acme-web"), &dir);
            std::fs::remove_file(dir.join("millwright.env")).unwrap();
        }
        let env = dir.join("instance.env");
        let mut text = std::fs::read_to_string(&env).unwrap();
        text.push_str(&format!("TEHAS_DOMAIN={domain}\n"));
        std::fs::write(&env, text).unwrap();
    }
}

#[test]
fn no_factory_is_asked_for_a_panel() {
    // The Tokens item in a factory's dashboard was dropped: tehas has no
    // `panel` command, and over http a session cannot be held in its frame.
    let w = full_world();
    with_panels(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(!f.every_line().iter().any(|l| l.contains("panel")));
    assert!(!said.iter().any(|l| l.contains("Tokens")), "{said:#?}");
}

#[test]
fn a_changed_url_restarts_the_chat() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop/applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    with_panels(&w);
    let again = Fake::default();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    again.answer(APPLIED_READ, 0, &applied);
    run(&again, &w).unwrap();
    let ran = again.ran();
    let pull = position(&ran, "systemctl start industry-workshop-pull.service");
    assert!(
        pull < position(&ran, "systemctl restart industry-workshop.service"),
        "the chat reads the setting from its clone: {ran:#?}"
    );
    let now = again
        .input_of("/var/lib/industry-workshop/applied")
        .expect("the run records what it applied");
    assert_ne!(applied, now);

    // Applied, a third run restarts nothing.
    let third = Fake::default();
    host_answers(&third);
    fix_repo_answers(&third, &w);
    third.answer(APPLIED_READ, 0, &now);
    run(&third, &w).unwrap();
    assert!(third.ran().is_empty(), "{:#?}", third.ran());
}

#[test]
fn second_run_changes_nothing() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop/applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    let again = Fake::default();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    again.answer(APPLIED_READ, 0, &applied);
    let said = run(&again, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = again.ran();
    assert!(ran.is_empty(), "a second run made or changed: {ran:#?}");
    assert!(
        again.github.seen().is_empty(),
        "no token is minted when the clone is there"
    );
}

#[test]
fn a_missing_applied_file_applies_everything() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("none applied yet")),
        "{said:#?}"
    );
    assert!(f.input_of("/var/lib/industry-workshop/applied").is_some());
    assert!(
        f.ran().iter().any(|l| l.contains("systemctl")),
        "{:#?}",
        f.ran()
    );
}

/// A live container whose applied digest cannot be read: the run must stop
/// before it writes anything, not take it as nothing applied.
fn unreadable(f: &Fake, w: &World) -> String {
    host_answers(f);
    fix_repo_answers(f, w);
    let Err(Stop::Failed(e)) = run(f, w) else {
        panic!("the run must stop");
    };
    assert!(e.contains("/var/lib/industry-workshop/applied"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    assert!(f.input_of("/var/lib/industry-workshop/applied").is_none());
    e
}

#[test]
fn an_applied_digest_that_cannot_be_read_stops_and_pushes_nothing() {
    let w = full_world();
    let f = Fake::default();
    f.answer_error(APPLIED_READ, 1, "Error: Instance is not running");
    let e = unreadable(&f, &w);
    assert!(e.contains("Instance is not running"), "{e}");

    // The same exit with cat's own error, but not for a missing file.
    let f = Fake::default();
    f.answer_error(
        APPLIED_READ,
        1,
        "cat: /var/lib/industry-workshop/applied: Permission denied",
    );
    let e = unreadable(&f, &w);
    assert!(e.contains("Permission denied"), "{e}");
}

#[test]
fn an_applied_digest_read_that_cannot_start_stops_and_pushes_nothing() {
    let w = full_world();
    let f = Fake::default();
    f.unstarted.borrow_mut().push(APPLIED_READ.to_owned());
    let e = unreadable(&f, &w);
    assert!(e.contains("not found"), "{e}");
}

#[test]
fn a_container_that_never_boots_stops_the_chat_and_says_where_it_is_stuck() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.answer("timeout", 1, "initializing\n");
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the chat must stop");
    };
    assert!(e.contains("workshop"), "{e}");
    assert!(e.contains("initializing"), "{e}");
    assert!(
        !f.ran().iter().any(|l| l.contains("useradd")),
        "nothing runs past the wait"
    );
}

#[test]
fn a_changed_secret_is_applied_again() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop/applied")
        .unwrap();

    let mut s = all_secrets();
    s[2].1 = "mcpkey-acme-web-rotated-0123456789".to_owned();
    let text: String = s.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    write_mode(&w.secrets.join("industry.env"), &text, 0o600);
    let again = Fake::default();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    again.answer(APPLIED_READ, 0, &applied);
    run(&again, &w).unwrap();
    assert_eq!(
        again.input_of("INDUSTRY_MCP_KEY_ACME_WEB").unwrap().trim(),
        "mcpkey-acme-web-rotated-0123456789"
    );
    position(&again.ran(), "systemctl restart industry-workshop.service");
}

/// The workshop mints its own tokens in its container (it is a long-running
/// service that outlives a token), so the container is given the industry's
/// key, as a file only its user reads, and nothing else of the app's.
#[test]
fn the_workshop_gets_the_industry_key_as_a_private_file() {
    let mut s = all_secrets();
    s[0].0 = "INDUSTRY_GITHUB_APP_KEY";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let push = f
        .ran()
        .into_iter()
        .find(|l| l.contains("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY"))
        .expect("the key is pushed");
    assert!(
        push.ends_with(
            "put /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY millwright:millwright 0600"
        ),
        "{push}"
    );
    assert!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY")
            .unwrap()
            .contains("PRIVATE KEY")
    );
}

#[test]
fn secrets_travel_on_stdin() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let secret_words = [
        GATEWAY_KEY,
        MCP_KEY,
        APP_TOKEN,
        "BEGIN RSA PRIVATE KEY",
        &app_key_b64()[..40],
    ];
    for l in f.every_line() {
        for s in secret_words {
            assert!(!l.contains(s), "a secret on a command line: {l}");
        }
    }
    let pem = f
        .input_of("/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_APP_KEY")
        .unwrap();
    assert!(
        pem.contains("PRIVATE KEY"),
        "the app's key arrives as its .pem file, as serve reads it"
    );
    assert_eq!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB")
            .unwrap()
            .trim(),
        MCP_KEY
    );
    let push = f
        .ran()
        .into_iter()
        .find(|l| l.contains("/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB"))
        .unwrap();
    assert!(
        push.ends_with(
            "put /var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB millwright:millwright 0600"
        ),
        "{push}"
    );
    let hosts = f
        .input_of("/var/lib/industry-workshop/pull-gh/hosts.yml")
        .unwrap();
    assert!(
        hosts.contains(APP_TOKEN),
        "the clone's token reaches gh's file"
    );
    let models = f
        .input_of("/home/millwright/.pi/agent/models.json")
        .unwrap();
    assert!(!models.contains(GATEWAY_KEY), "pi holds no key");
}

#[test]
fn only_the_relays_user_gets_the_gateway_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    // pi runs as the chat's user, so nothing of that user's may hold it.
    assert_eq!(
        f.input_of("/var/lib/industry-workshop-relay/gateway-key")
            .unwrap()
            .trim(),
        GATEWAY_KEY
    );
    assert!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT")
            .is_none(),
        "the chat's user can read this directory"
    );
    let ran = f.ran();
    let key = ran
        .iter()
        .find(|l| l.contains("/var/lib/industry-workshop-relay/gateway-key"))
        .unwrap();
    assert!(
        key.ends_with(
            "put /var/lib/industry-workshop-relay/gateway-key workshop-relay:workshop-relay 0600"
        ),
        "{key}"
    );
    assert!(
        ran.iter().any(|l| l.contains(
            "useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay"
        )),
        "{ran:?}"
    );
    assert!(
        ran.iter().any(|l| l.contains(
            "install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay"
        )),
        "{ran:?}"
    );
}

#[test]
fn gate_key_is_forced_command() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let keygen = &ran[position(&ran, "ssh-keygen")];
    assert!(
        keygen.contains("runuser -u millwright -- ssh-keygen -q -t ed25519 -N  -C industry-workshop-gate -f /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY"),
        "made in the container as its user, so the private key never leaves it: {keygen}"
    );
    let keys = w.l.gate_home().join(".ssh/authorized_keys");
    let ran = f.ran();
    let install = &ran[position(&ran, &keys.display().to_string())];
    assert!(
        install.starts_with("sh -c ")
            && install.ends_with(&format!("put {} root:root 0644", keys.display())),
        "root's, so the gate's user cannot change its own key: {install}"
    );
    let dir = &ran[position(&ran, &w.l.gate_home().join(".ssh").display().to_string())];
    assert!(
        dir.starts_with("install -d -m 0755 -o root -g root "),
        "{dir}"
    );
    let text = f
        .input_of(&format!("put {} root:root", keys.display()))
        .unwrap();
    let want = format!(
        "restrict,command=\"sudo -n -u industry {} millwright-gate --repo {} --state {}\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGatePublicKeyOfTheChat industry-workshop-gate\n",
        w.l.bin().join("industry").display(),
        w.repo.display(),
        w.l.state("loop").display()
    );
    assert_eq!(text, want);
    assert!(
        f.input_of(&format!("{}/.ssh/authorized_keys", w.l.home().display()))
            .is_none(),
        "industry's own keys are not the gate's"
    );
}

#[test]
fn the_gate_users_keys_hold_the_gate_key_only() {
    let w = full_world();
    let keys = w.l.gate_home().join(".ssh/authorized_keys");
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(&keys, "ssh-ed25519 AAAAOther someone\n").unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let text = f
        .input_of(&format!("put {} root:root", keys.display()))
        .unwrap();
    assert!(!text.contains("AAAAOther"), "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
}

/// An earlier build put the gate's key in industry's own keys.
#[test]
fn an_old_gate_line_leaves_industrys_keys() {
    let w = full_world();
    let keys = w.l.home().join(".ssh/authorized_keys");
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(
        &keys,
        "ssh-ed25519 AAAAOther someone\nrestrict,command=\"x\" ssh-ed25519 AAAAOld industry-foreman-gate\n",
    )
    .unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let sed = &ran[position(
        &ran,
        &format!(
            "sed -i -e / industry-workshop-gate[[:space:]]*$/d -e / industry-foreman-gate[[:space:]]*$/d {}",
            keys.display()
        ),
    )];
    assert!(
        sed.starts_with("sed -i "),
        "the file keeps its owner and mode: {sed}"
    );

    std::fs::write(&keys, "ssh-ed25519 AAAAOther someone\n").unwrap();
    let again = Fake::default();
    fresh(&again);
    fix_repo_answers(&again, &w);
    run(&again, &w).unwrap();
    assert!(!again.ran().iter().any(|l| l.starts_with("sed")));
}

#[test]
fn sudo_lets_the_gate_user_run_the_gate_as_industry_and_nothing_else() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let new = "/etc/sudoers.d/.industry-gate.new";
    let install = &ran[position(
        &ran,
        &format!("put {} root:root", w.root.join(&new[1..]).display()),
    )];
    assert!(
        install.starts_with("sh -c ")
            && install.ends_with(&format!(
                "put {} root:root 0440",
                w.root.join(&new[1..]).display()
            )),
        "{install}"
    );
    let text = f
        .input_of(&w.root.join(&new[1..]).display().to_string())
        .unwrap();
    let want = format!(
        "# Written by industry workshop create: the workshop's gate key logs in as\n\
         # industry-gate, which may run the gate as industry and nothing else.\n\
         Defaults:industry-gate env_keep = \"SSH_ORIGINAL_COMMAND\"\n\
         industry-gate ALL = (industry) NOPASSWD: {} millwright-gate --repo {} --state {}\n",
        w.l.bin().join("industry").display(),
        w.repo.display(),
        w.l.state("loop").display()
    );
    assert_eq!(text, want);
    let check = position(
        &ran,
        &format!("visudo -cf {}", w.root.join(&new[1..]).display()),
    );
    let mv = position(
        &ran,
        &format!(
            "mv -f {} {}",
            w.root.join(&new[1..]).display(),
            w.l.sudoers_gate().display()
        ),
    );
    let keys = position(
        &ran,
        &w.l.gate_home()
            .join(".ssh/authorized_keys")
            .display()
            .to_string(),
    );
    assert!(
        position(
            &ran,
            &format!("put {} root:root", w.root.join(&new[1..]).display())
        ) < check
    );
    assert!(check < mv && mv < keys, "{ran:#?}");
}

#[test]
fn a_drop_in_visudo_refuses_is_never_put_in_place() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.fails.borrow_mut().push("visudo".to_owned());
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.starts_with("mv -f") && l.contains("sudoers")),
        "{ran:#?}"
    );
    assert!(
        !ran.iter().any(|l| l.contains("authorized_keys")),
        "{ran:#?}"
    );
}

#[test]
fn the_gate_command_takes_only_plain_paths() {
    let ok = workshop::gate_command(
        Path::new("/usr/local/bin/industry"),
        Path::new("/var/lib/industry/settings"),
        Path::new("/var/lib/industry/state/loop"),
    )
    .unwrap();
    assert_eq!(
        ok,
        "/usr/local/bin/industry millwright-gate --repo /var/lib/industry/settings \
         --state /var/lib/industry/state/loop"
    );
    // sudoers reads these as its own syntax, and sshd's command= ends at a quote.
    for bad in [
        "settings", "/a b", "/a\"b", "/a'b", "/a\\b", "/a,b", "/a:b", "/a=b", "/a*b", "/a?b",
        "/a[b", "/a#b", "/a!b", "/a\tb",
    ] {
        assert!(
            workshop::gate_command(
                Path::new("/usr/local/bin/industry"),
                Path::new(bad),
                Path::new("/var/lib/industry/state/loop"),
            )
            .is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn ssh_config_names_the_bridge_and_pins_the_host_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let config = f.input_of("/home/millwright/.ssh/config").unwrap();
    for want in [
        "Host gate\n",
        "HostName 192.0.2.1\n",
        "User industry-gate\n",
        "IdentityFile /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY\n",
        "IdentitiesOnly yes\n",
        "BatchMode yes\n",
        "StrictHostKeyChecking yes\n",
    ] {
        assert!(config.contains(want), "{want:?} in {config}");
    }
    let known = f.input_of("/home/millwright/.ssh/known_hosts").unwrap();
    assert_eq!(
        known,
        "192.0.2.1 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHostKeyOfTheIndustryHost\n"
    );
}

#[test]
fn pi_reaches_the_gateway_with_the_chats_pool() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let models = f
        .input_of("/home/millwright/.pi/agent/models.json")
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&models).unwrap();
    assert_eq!(
        v["providers"]["fleet"]["baseUrl"],
        "http://127.0.0.1:47810/main/v1"
    );
    assert_eq!(v["providers"]["fleet"]["apiKey"], "relay");
    let unit = f
        .input_of("/etc/systemd/system/industry-workshop-relay.service")
        .unwrap();
    assert!(unit.contains("User=workshop-relay\n"), "{unit}");
    assert!(
        unit.contains(
            "relay --listen 127.0.0.1:47810 --gateway http://192.0.2.1:8480 \
             --key-file /var/lib/industry-workshop-relay/gateway-key\n"
        ),
        "{unit}"
    );
    assert!(!unit.contains('@'), "{unit}");
}

#[test]
fn each_factory_gets_the_skills_local_settings() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let env = f
        .input_of("/home/millwright/.config/millwright/acme-web.env")
        .unwrap();
    let lines: Vec<&str> = env.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        lines,
        [
            "MW_SETTINGS_DIR=/var/lib/industry-workshop/settings/factories/acme-web",
            "MW_REACH=mcp",
            "MW_GRANT=millwright",
            "MW_GATE=gate",
            "MW_MCP_KEY_FILE=/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB",
        ]
    );
}

#[test]
fn the_settings_clone_is_read_only_and_follows_the_prefix() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &format!(
            "git -C {} -c safe.directory=* rev-parse --show-prefix",
            w.repo.display()
        ),
        0,
        "industry/\n",
    );
    run(&f, &w).unwrap();
    let ran = f.ran();
    let clone = &ran[position(&ran, "industry-settings.git")];
    assert!(
        clone.contains(
            "https://github.com/example-org/industry-settings.git /var/lib/industry-workshop/settings"
        ),
        "{clone}"
    );
    assert!(clone.contains("--config remote.origin.pushurl="), "{clone}");
    let env = f
        .input_of("/home/millwright/.config/millwright/acme-web.env")
        .unwrap();
    assert!(
        env.contains(
            "MW_SETTINGS_DIR=/var/lib/industry-workshop/settings/industry/factories/acme-web\n"
        ),
        "{env}"
    );
    let unit = f
        .input_of("/etc/systemd/system/industry-workshop.service")
        .unwrap();
    assert!(
        unit.contains("--repo /var/lib/industry-workshop/settings/industry "),
        "{unit}"
    );
    // industry-patrol reads its settings folder from here.
    assert_eq!(
        f.input_of("/var/lib/industry-patrol/settings-dir")
            .as_deref(),
        Some("/var/lib/industry-workshop/settings/industry\n")
    );
}

#[test]
fn no_chat_is_78() {
    let w = world(false, &[]);
    let f = Fake::default();
    let s = settings::load(&w.repo).unwrap();
    let got = workshop::create(&f, &w.l, &s, &w.repo, &w.secrets, &w.skills, &mut |_| {});
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
    assert!(f.ran().is_empty() && f.asked.borrow().is_empty());
}

#[test]
fn a_missing_secret_is_78_before_any_step() {
    for missing in [
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
        "INDUSTRY_MCP_KEY_ACME_WEB",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
    ] {
        let s = all_secrets();
        let pairs: Vec<(&str, &str)> = s
            .iter()
            .filter(|(k, _)| *k != missing)
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        let w = world(true, &pairs);
        let f = Fake::default();
        fresh(&f);
        fix_repo_answers(&f, &w);
        let got = run(&f, &w);
        match got {
            Err(Stop::Settings(e)) => {
                // The app's key is asked for under the industry's name.
                let named = missing
                    .replace("WORKSHOP_APP", "GITHUB_APP")
                    .replace("WORKSHOP_CLIENT", "GITHUB_CLIENT");
                assert!(e.contains(&named), "{e}")
            }
            other => panic!("{missing}: {other:?}"),
        }
        assert!(f.ran().is_empty(), "{missing}: {:?}", f.ran());
    }
}

/// A `[workshop.senders]` entry for acme-web, added to a world's settings.
fn with_sender(w: &World) {
    let toml = w.repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[workshop.senders.work-session]\nfactories = [\"acme-web\"]\n");
    std::fs::write(&toml, text).unwrap();
}

#[test]
fn a_sender_without_its_key_is_78_before_any_step() {
    let w = full_world();
    with_sender(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION"), "{e}")
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

#[test]
fn a_senders_key_travels_on_stdin_to_workshops_secrets() {
    let key = "sender-key-0123456789abcdef";
    let mut s = all_secrets();
    s.push(("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION", key.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_sender(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_SENDER_WORK_SESSION";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
    let push = f.ran().into_iter().find(|l| l.contains(file)).unwrap();
    assert!(
        push.ends_with(&format!("put {file} millwright:millwright 0600")),
        "{push}"
    );
    for l in f.every_line() {
        assert!(!l.contains(key), "a sender's key on a command line: {l}");
    }
}

/// `[wizard]`, and the wizard on for every factory, added to a world's
/// settings.
fn with_wizard(w: &World) {
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "url = \"http://industry.lan\"\n",
        "url = \"http://industry.lan\"\nwizard = true\n",
    );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.lan\"\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n"
        ),
    )
    .unwrap();
}

fn with_obeya(w: &World) {
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "url = \"http://industry.lan\"\n",
        "url = \"http://industry.lan\"\nobeya = true\n",
    );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.lan\"\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n"
        ),
    )
    .unwrap();
}

#[test]
fn with_obeya_the_workshop_needs_its_key_before_any_step() {
    let w = full_world();
    with_obeya(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(e.contains("INDUSTRY_OBEYA_KEY"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

#[test]
fn a_short_obeya_key_is_refused_without_showing_it() {
    let mut s = all_secrets();
    s.push(("INDUSTRY_OBEYA_KEY", "short".to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_obeya(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("INDUSTRY_OBEYA_KEY"), "{e}");
            assert!(!e.contains("short"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

#[test]
fn obeyas_key_travels_on_stdin_to_the_workshops_secrets() {
    let key = "obeya-key-0123456789abcdefghijklmnopqrst";
    let mut s = all_secrets();
    s.push(("INDUSTRY_OBEYA_KEY", key.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_obeya(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_OBEYA_KEY";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
    for l in f.every_line() {
        assert!(!l.contains(key), "Obeya's key on a command line: {l}");
    }
}

#[test]
fn without_obeya_the_workshop_gets_no_obeya_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(f.input_of("INDUSTRY_OBEYA_KEY").is_none());
}

#[test]
fn with_the_wizard_the_workshop_needs_its_key_before_any_step() {
    let w = full_world();
    with_wizard(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(e.contains("INDUSTRY_WIZARD_KEY"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

#[test]
fn the_wizard_s_key_travels_on_stdin_to_the_workshops_secrets() {
    let key = "wizard-key-0123456789abcdefghijklmnopqrst";
    let mut s = all_secrets();
    s.push(("INDUSTRY_WIZARD_KEY", key.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_wizard(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_WIZARD_KEY";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
    for l in f.every_line() {
        assert!(!l.contains(key), "the wizard's key on a command line: {l}");
    }
}

#[test]
fn without_the_wizard_the_workshop_gets_no_wizard_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(f.input_of("INDUSTRY_WIZARD_KEY").is_none());
}

#[test]
fn a_bad_app_key_is_78() {
    let mut s = all_secrets();
    s[0].1 = "bm90IGEga2V5".to_owned();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    assert!(matches!(run(&f, &w), Err(Stop::Settings(_))));
    assert!(f.ran().is_empty());
}

#[test]
fn a_missing_program_stops_before_any_step() {
    let w = full_world();
    std::fs::remove_file(w.l.bin().join("industry-mcp")).unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains("industry-mcp"), "{e}");
            // A host on a release from before the chat upgrades with that
            // release's program, which puts only its own two in place.
            assert!(
                e.contains("--force --version"),
                "it says what puts it there: {e}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty());
}

#[test]
fn a_missing_skill_stops_before_any_step() {
    let w = full_world();
    let skill = workshop::skill_names().next().unwrap();
    std::fs::remove_file(w.root.join("skills").join(skill).join("SKILL.md")).unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains(skill), "{e}");
            assert!(e.contains("--force --version"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty());
}

#[test]
fn the_chat_gets_every_skill_but_release() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
    let mut found: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_dir())
        .map(|e| e.file_name().into_string().unwrap())
        // industrial-engineer holds the cycle scoring rubrics, which the
        // engineer reads; it is not a skill for the chat.
        .filter(|n| n != "millwright-release" && n != "industrial-engineer")
        .collect();
    found.sort();
    let mut listed: Vec<&str> = workshop::skill_names().collect();
    listed.sort_unstable();
    assert_eq!(listed, found);
    for s in workshop::skill_names() {
        assert!(dir.join(s).join("SKILL.md").is_file(), "{s}");
    }
}

#[test]
fn settings_not_on_github_are_78() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &format!(
            "git -C {} -c safe.directory=* remote get-url origin",
            w.repo.display()
        ),
        0,
        "/srv/git/settings.git\n",
    );
    assert!(matches!(run(&f, &w), Err(Stop::Settings(_))));
    assert!(f.ran().is_empty());
}

#[test]
fn the_unit_runs_serve_as_millwright() {
    let units = industry::host::units::workshop_units(
        "/var/lib/industry-workshop/settings",
        "http://192.0.2.1:8480",
    );
    let (_, serve) = units
        .iter()
        .find(|(n, _)| n == "industry-workshop.service")
        .unwrap();
    assert!(serve.contains("\nUser=millwright\n"), "{serve}");
    assert!(serve.contains("\nRestart=always\n"), "{serve}");
    assert!(
        serve.contains(
            "ExecStart=/usr/local/bin/industry-workshop serve --repo /var/lib/industry-workshop/settings \
             --state /var/lib/industry-workshop --secrets /var/lib/industry-workshop/secrets \
             --pi /usr/local/bin/pi --gate gate --relay http://127.0.0.1:47810\n"
        ),
        "{serve}"
    );
    let (_, pull) = units
        .iter()
        .find(|(n, _)| n == "industry-workshop-pull.service")
        .unwrap();
    assert!(pull.contains("\nUser=millwright\n"), "{pull}");
    assert!(
        pull.contains("git -C /var/lib/industry-workshop/settings pull --ff-only --quiet"),
        "{pull}"
    );
    // Its own gh directory, never pi's: pi's token covers the factories only.
    assert!(
        pull.contains("Environment=GH_CONFIG_DIR=/var/lib/industry-workshop/pull-gh\n"),
        "{pull}"
    );
    assert!(
        !pull.contains("GH_CONFIG_DIR=/var/lib/industry-workshop/gh\n"),
        "{pull}"
    );
    assert!(
        units
            .iter()
            .any(|(n, _)| n == "industry-workshop-pull.timer")
    );
    for (_, text) in &units {
        assert!(!text.contains('@'), "a placeholder is left: {text}");
    }
}

#[test]
fn a_gate_user_without_a_shell_is_78_before_any_step() {
    for shell in ["/usr/sbin/nologin", "/bin/false", "", "none"] {
        let w = full_world();
        let f = Fake::default();
        fresh(&f);
        fix_repo_answers(&f, &w);
        if shell == "none" {
            f.answer("getent passwd industry-gate", 2, "");
        } else {
            f.answer(
                "getent passwd industry-gate",
                0,
                &format!("industry-gate:x:997:997::/var/lib/industry-gate:{shell}\n"),
            );
        }
        match run(&f, &w) {
            Err(Stop::Settings(e)) => assert!(e.contains("industry init"), "{shell}: {e}"),
            other => panic!("{shell}: {other:?}"),
        }
        assert!(f.ran().is_empty(), "{shell}: {:?}", f.ran());
    }
}

/// incus-admin is root on the host, and the gate's user has a shell.
#[test]
fn a_gate_user_in_any_other_group_is_78_before_any_step() {
    for groups in [
        "industry-gate incus-admin",
        "industry-gate sudo",
        "",
        "fails",
    ] {
        let w = full_world();
        let f = Fake::default();
        fresh(&f);
        fix_repo_answers(&f, &w);
        if groups == "fails" {
            f.answer("id -nG industry-gate", 1, "");
        } else {
            f.answer("id -nG industry-gate", 0, &format!("{groups}\n"));
        }
        match run(&f, &w) {
            Err(Stop::Settings(e)) => assert!(e.contains("industry-gate"), "{groups}: {e}"),
            other => panic!("{groups}: {other:?}"),
        }
        assert!(f.ran().is_empty(), "{groups}: {:?}", f.ran());
    }
}

#[test]
fn node_is_pinned_by_its_sha256_and_checked() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let apt = &ran[position(&ran, "apt-get install")];
    assert!(
        !apt.contains("nodejs") && !apt.contains(" npm"),
        "the distro's node is not the pinned one: {apt}"
    );
    let t = toolchain::vendored().unwrap();
    let (tarball, sha) = t.node_tarball("x86_64").unwrap();
    let node = &ran[position(&ran, &tarball)];
    assert!(node.contains(&sha), "{node}");
    assert!(node.contains("sha256sum -c"), "{node}");
    // The factory's NODE_SHA256 is the .tar.xz's: the .tar.gz never passes.
    assert!(
        tarball.ends_with(".tar.xz") && node.contains("tar -xJf"),
        "{node}"
    );
    assert!(
        apt.contains("xz-utils"),
        "tar needs xz for the tarball: {apt}"
    );
    assert!(
        node.contains(&format!("test \"$(node --version)\" = v{}", t.node)),
        "the install fails when node is not the pinned one: {node}"
    );

    let bun = &ran[position(&ran, "install -m 0755 /tmp/bun/bun /usr/local/bin/bun")];
    let (zip, sha) = t.bun_zip("x86_64").unwrap();
    assert!(bun.contains(&zip) && bun.contains(&sha), "{bun}");
    assert!(bun.contains("sha256sum -c"), "{bun}");
    assert!(
        bun.contains(&format!("test \"$(bun --version)\" = {}", t.bun)),
        "the install fails when bun is not the pinned one: {bun}"
    );
}

/// The factory's versions.env is the one source: nothing in industry
/// names a version or a checksum of its own.
#[test]
fn versions_are_the_vendored_factory_files() {
    let t = toolchain::vendored().unwrap();
    let env = toolchain::VENDORED;
    for (key, value) in [
        ("NODE_VERSION", &t.node),
        ("BUN_VERSION", &t.bun),
        ("PI_VERSION", &t.pi),
        ("PI_RUKAS_REPO", &t.rukas_repo),
    ] {
        assert!(env.contains(&format!("\n{key}={value}\n")), "{key}");
    }
    let (tarball, sha) = t.node_tarball("x86_64").unwrap();
    assert_eq!(
        tarball,
        format!(
            "https://nodejs.org/dist/v{0}/node-v{0}-linux-x64.tar.xz",
            t.node
        )
    );
    assert!(env.contains(&format!("\nNODE_SHA256={sha}\n")));
    let (zip, sha) = t.bun_zip("x86_64").unwrap();
    assert_eq!(
        zip,
        format!(
            "https://github.com/oven-sh/bun/releases/download/bun-v{}/bun-linux-x64.zip",
            t.bun
        )
    );
    assert!(env.contains(&format!("\nBUN_SHA256={sha}\n")));
    let source = include_str!("../../src/workshop.rs");
    for v in [&t.node, &t.bun, &t.pi] {
        assert!(!source.contains(v.as_str()), "workshop.rs names {v}");
    }
}

#[test]
fn checksums_are_for_x86_64_only() {
    let t = toolchain::vendored().unwrap();
    for arch in ["aarch64", "riscv64"] {
        assert!(t.node_tarball(arch).is_none(), "{arch}");
        assert!(t.bun_zip(arch).is_none(), "{arch}");
    }
}

#[test]
fn pi_rukas_follows_the_newest_release_of_its_line() {
    let t = toolchain::vendored().unwrap();
    assert!(t.rukas_needs_tags());
    assert_eq!(
        t.rukas_target(RUKAS_TAGS),
        Some((RUKAS_COMMIT.to_owned(), "release v0.14.50".to_owned()))
    );
    let line = |follow: &str, refs: &str| {
        let env = toolchain::VENDORED.replace(
            "PI_RUKAS_FOLLOW=release:0",
            &format!("PI_RUKAS_FOLLOW={follow}"),
        );
        toolchain::parse(&env).map(|t| t.rukas_target(refs).map(|(c, _)| c))
    };
    assert_eq!(
        line("release", RUKAS_TAGS).unwrap().as_deref(),
        Some("5555555555555555555555555555555555555555")
    );
    assert_eq!(
        line("release:0.14", RUKAS_TAGS).unwrap().as_deref(),
        Some(RUKAS_COMMIT)
    );
    assert_eq!(line("release:0.16", RUKAS_TAGS).unwrap(), None);
    assert_eq!(line("release:0", "").unwrap(), None);
    let pinned = "6666666666666666666666666666666666666666";
    assert_eq!(
        line(&format!("commit:{pinned}"), "").unwrap().as_deref(),
        Some(pinned)
    );
    for refused in ["branch:main", "release:x", "commit:abc", "newest"] {
        assert!(line(refused, RUKAS_TAGS).is_err(), "{refused}");
    }
    // A tag listed with two commits is no answer.
    let twice = "\
1111111111111111111111111111111111111111\trefs/tags/v0.1.0
2222222222222222222222222222222222222222\trefs/tags/v0.1.0
";
    assert_eq!(line("release:0", twice).unwrap(), None);
}

/// A missing or misshapen value stops before anything is made.
#[test]
fn a_bad_versions_env_is_refused() {
    let env = toolchain::VENDORED;
    assert!(toolchain::parse(env).is_ok());
    for (from, to) in [
        ("NODE_VERSION=", "NODE_VERSIONX="),
        ("NODE_SHA256=", "NODE_SHA256X="),
        ("BUN_VERSION=", "BUN_VERSIONX="),
        ("BUN_SHA256=", "BUN_SHA256X="),
        ("PI_VERSION=", "PI_VERSIONX="),
        ("PI_RUKAS_REPO=", "PI_RUKAS_REPOX="),
        ("PI_RUKAS_FOLLOW=", "PI_RUKAS_FOLLOWX="),
        ("PI_RUKAS_REPO=https://", "PI_RUKAS_REPO=http://"),
        ("NODE_VERSION=", "NODE_VERSION=v"),
        ("BUN_SHA256=", "BUN_SHA256=zz"),
    ] {
        let broken = env.replacen(from, to, 1);
        assert_ne!(broken, env, "{from}");
        assert!(toolchain::parse(&broken).is_err(), "{from} -> {to}");
    }
}

#[test]
fn no_answer_from_pi_rukas_stops_before_its_install() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(RUKAS_TAGS_ASK, 128, "");
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("no tags answered, and the run went on");
    };
    assert!(e.contains("ls-remote"), "{e}");
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.contains("checkout") || l.contains("./install.sh")),
        "{ran:#?}"
    );
}

#[test]
fn pinned_bun_meets_pi_rukas() {
    let met = |p: &str| workshop::bun_engine_met(p, "1.4.2", "release v0.14.50");
    met(RUKAS_PACKAGE).unwrap();
    met(r#"{"engines":{"bun":">= 1.4.2"}}"#).unwrap();
    met(r#"{"engines":{"node":">=20"}}"#).unwrap();
    met(r#"{"name":"x"}"#).unwrap();
    let t = toolchain::vendored().unwrap();
    workshop::bun_engine_met(RUKAS_PACKAGE, &t.bun, "release v0.14.50").unwrap();
    let newer = met(r#"{"engines":{"bun":">=1.10.0"}}"#).unwrap_err();
    assert!(
        newer.contains("bun >=1.10.0") || newer.contains("1.10.0"),
        "{newer}"
    );
    for unread in [
        r#"{"engines":{"bun":"^1.2.0"}}"#,
        r#"{"engines":{"bun":">=1.2"}}"#,
        r#"{"engines":{"bun":1}}"#,
        "not json",
    ] {
        assert!(met(unread).is_err(), "{unread}");
    }
}

#[test]
fn a_bun_too_old_for_pi_rukas_stops_before_its_install() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        "incus exec workshop -- cat /home/millwright/pi-rukas/extension/package.json",
        0,
        r#"{"engines":{"bun":">=9.0.0"}}"#,
    );
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("a bun pi-rukas refuses is not installed against");
    };
    let t = toolchain::vendored().unwrap();
    assert!(e.contains(">=9.0.0") && e.contains(&t.bun), "{e}");
    assert!(e.contains("release v0.14.50"), "{e}");
    let ran = f.ran();
    assert!(
        !ran.iter().any(|l| l.contains("./install.sh")),
        "pi-rukas's installer ran: {ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.contains("visudo")), "{ran:#?}");
}

#[test]
fn programs_are_pushed_aside_then_renamed_into_place() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    for p in workshop::PROGRAMS {
        let push = &ran[position(&ran, &format!("{}/{p} workshop/", w.l.bin().display()))];
        assert!(
            push.contains(&format!("workshop/usr/local/bin/.{p}.new ")),
            "a running program is never written over: {push}"
        );
        let mv = position(
            &ran,
            &format!("mv -f /usr/local/bin/.{p}.new /usr/local/bin/{p}"),
        );
        assert!(position(&ran, &format!("{p} workshop/")) < mv);
        assert!(mv < position(&ran, "systemctl restart industry-workshop.service"));
    }
}

#[test]
fn the_skills_commit_goes_in_when_the_release_has_one() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(!ran.iter().any(|l| l.contains("push the skills commit")));
    assert!(!ran.iter().any(|l| l.contains("skills/COMMIT workshop/")));
    let clear = position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/COMMIT");

    std::fs::write(w.skills.join("COMMIT"), "abc\n").unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let push = position(
        &ran,
        "skills/COMMIT workshop/home/millwright/.pi/agent/skills/COMMIT",
    );
    assert_eq!(
        position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/COMMIT"),
        clear
    );
    assert!(clear < push);
    assert!(
        push < position(
            &ran,
            "chown millwright:millwright /home/millwright/.pi/agent/skills/COMMIT"
        )
    );
}

const SKILLS_COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// A skill from another repository on the host, as `industry upgrade`
/// leaves it: its directory beside the release's and the record naming it.
fn with_repo_skill(w: &World, name: &str) {
    std::fs::create_dir_all(w.skills.join(name)).unwrap();
    std::fs::write(w.skills.join(name).join("SKILL.md"), format!("# {name}\n")).unwrap();
    std::fs::write(
        w.skills.join("REPOS"),
        format!("acme/skills {SKILLS_COMMIT} v1.0.0 {name}\n"),
    )
    .unwrap();
}

#[test]
fn a_skill_from_another_repository_goes_in_beside_the_releases() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let skills = "/home/millwright/.pi/agent/skills";
    let clear = position(&ran, &format!("rm -rf -- {skills}/deploy"));
    let push = position(&ran, &format!("skills/deploy workshop{skills}/"));
    let own = position(&ran, &format!("chown -R root:root {skills}/deploy"));
    let read_only = position(&ran, &format!("chmod -R a-w {skills}/deploy"));
    assert!(clear < push && push < own && own < read_only);
    let record = position(&ran, &format!("skills/REPOS workshop{skills}/REPOS"));
    assert!(position(&ran, &format!("rm -f -- {skills}/REPOS")) < record);
    assert!(record < position(&ran, "systemctl restart industry-workshop.service"));
}

/// Skills from another repository are read only to industry (spec
/// `2026-11-05-skills-repos.md`, "Records"): nothing the millwright runs,
/// the evolving skills' writer among them, may change one.
#[test]
fn a_skill_from_another_repository_is_never_the_millwrights_to_write() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let at = "/home/millwright/.pi/agent/skills/deploy";
    assert!(
        !ran.iter()
            .any(|l| l.contains("chown") && l.contains("millwright:") && l.ends_with(at)),
        "{ran:#?}"
    );
    // The release's skills stay the millwright's, as they were.
    position(
        &ran,
        "chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright",
    );
}

#[test]
fn without_skills_repositories_the_containers_record_is_cleared_and_none_pushed() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/REPOS");
    assert!(!ran.iter().any(|l| l.contains("skills/REPOS workshop/")));
}

#[test]
fn a_skill_a_repository_dropped_is_cleared_from_the_container() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        "incus exec workshop -- cat /home/millwright/.pi/agent/skills/REPOS",
        0,
        &format!("acme/skills {SKILLS_COMMIT} v0.9.0 deploy gone millwright\n"),
    );
    run(&f, &w).unwrap();
    let ran = f.ran();
    position(&ran, "rm -rf -- /home/millwright/.pi/agent/skills/gone");
    assert!(
        !ran.iter()
            .any(|l| l.contains("clear the skill millwright of before")),
        "a release skill is never cleared as a repository's: {ran:#?}"
    );
}

#[test]
fn a_recorded_repository_skill_without_its_skill_md_stops_before_the_container() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    std::fs::remove_file(w.skills.join("deploy/SKILL.md")).unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("a missing repository skill is installed against");
    };
    assert!(e.contains("deploy: no SKILL.md"), "{e}");
    assert!(e.contains("sudo industry upgrade"), "{e}");
}

#[test]
fn a_repository_skill_changes_what_the_container_has_applied() {
    let w = full_world();
    let digest = |w: &World| {
        let f = Fake::default();
        fresh(&f);
        fix_repo_answers(&f, w);
        run(&f, w).unwrap();
        f.input_of("/var/lib/industry-workshop/applied")
            .expect("the digest is written")
    };
    let before = digest(&w);
    with_repo_skill(&w, "deploy");
    let with = digest(&w);
    assert_ne!(before, with);
    std::fs::write(w.skills.join("deploy/SKILL.md"), "# deploy, changed\n").unwrap();
    assert_ne!(with, digest(&w));
}

/// The workshop reads its settings from the clone once, when it starts: a
/// change to any of them is a change to what it has applied, and restarts it.
#[test]
fn a_change_to_the_settings_the_workshop_starts_with_restarts_it() {
    let w = full_world();
    let applied = |w: &World| {
        let f = Fake::default();
        fresh(&f);
        fix_repo_answers(&f, w);
        run(&f, w).unwrap();
        f.input_of("/var/lib/industry-workshop/applied")
            .expect("the digest is written")
    };
    let factory = w.repo.join("factories/acme-web");
    let append = |path: &std::path::Path, line: &str| {
        let mut text = std::fs::read_to_string(path).unwrap();
        text.push_str(line);
        std::fs::write(path, text).unwrap();
    };
    let mut seen = vec![applied(&w)];
    let mut changed = |what: &str, w: &World| {
        let now = applied(w);
        assert!(!seen.contains(&now), "{what} left the digest as it was");
        seen.push(now);
    };
    append(
        &factory.join("factory.toml"),
        "\n[workshop]\ntickets = \"managed\"\n",
    );
    changed("factory.toml's [workshop] tickets", &w);
    append(&factory.join("instance.env"), "# a comment\n");
    changed("instance.env", &w);
    append(&factory.join("millwright.env"), "# another comment\n");
    changed("millwright.env", &w);
    append(&w.repo.join("industry.toml"), "# a comment\n");
    changed("industry.toml", &w);
    // And the same settings again are applied already: no restart.
    let again = applied(&w);
    assert_eq!(&again, seen.last().unwrap());
}

#[test]
fn a_factory_file_that_cannot_be_read_stops_the_verb() {
    let w = full_world();
    let dir = w.repo.join("factories/acme-web");
    let got = workshop::start_settings(&w.repo, [("acme-web", dir.as_path())]).unwrap();
    let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "industry.toml",
            "factories/acme-web/factory.toml",
            "factories/acme-web/instance.env",
            "factories/acme-web/millwright.env",
        ]
    );
    std::fs::remove_file(dir.join("millwright.env")).unwrap();
    let got = workshop::start_settings(&w.repo, [("acme-web", dir.as_path())]).unwrap();
    assert_eq!(got[3].0, "factories/acme-web/millwright.env (none)");
    std::fs::remove_file(dir.join("instance.env")).unwrap();
    let err = workshop::start_settings(&w.repo, [("acme-web", dir.as_path())]).unwrap_err();
    assert!(err.contains("instance.env"), "{err}");
}

/// What the first run wrote on the host, as the host would have it: the
/// fake runs nothing, so a second run would find nothing.
fn written_on_the_host(first: &Fake, w: &World) {
    let keys = w.l.gate_home().join(".ssh/authorized_keys");
    let text = first
        .input_of(&format!("put {} root:root", keys.display()))
        .unwrap();
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(&keys, text).unwrap();
    let new = w.root.join("etc/sudoers.d/.industry-gate.new");
    let text = first.input_of(&new.display().to_string()).unwrap();
    let at = w.l.sudoers_gate();
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, text).unwrap();
}

/// Nothing opens `/dev/stdin`: under `incus exec` fd 0 is the host's pipe,
/// which an unprivileged container cannot open again, and on a host the
/// host's own `install /dev/stdin` failed under `industry upgrade` too.
#[test]
fn nothing_opens_dev_stdin() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let inside: Vec<String> = f
        .ran()
        .into_iter()
        .filter(|l| l.contains("/dev/stdin"))
        .collect();
    assert!(inside.is_empty(), "{inside:#?}");
}

/// The put script as the container runs it, here on a real pipe: the text
/// lands whole, with the mode asked for, and nothing is left beside it.
#[test]
fn put_writes_its_standard_input() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let dir = testing::TestDir::new("industry-put");
    let at = dir.join("secret");
    std::fs::write(&at, "the old value, longer than the new one\n").unwrap();
    let id = |flag: &str| {
        String::from_utf8(Command::new("id").arg(flag).output().unwrap().stdout)
            .unwrap()
            .trim()
            .to_owned()
    };
    let me = format!("{}:{}", id("-un"), id("-gn"));
    for _ in 0..2 {
        let mut child = Command::new("sh")
            .args(["-c", workshop::PUT_SH, "put"])
            .arg(&at)
            .args([me.as_str(), "0640"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"new value\n")
            .unwrap();
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "new value\n");
    let mode = std::fs::metadata(&at).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["secret"], "nothing left beside it");
}

// --- The rename (docs/plans/2026-11-07-workshop-rename.md) -------------------

/// A host where the container still has its old name, and runs: the
/// container and everything in it is there, under the names before.
fn renamed_from_foreman(f: &Fake) {
    host_answers(f);
    f.answer("incus info foreman", 0, "Status: RUNNING\n");
    f.answer("incus info workshop", 1, "");
    f.answer("sh -c incus info foreman", 1, "");
    f.answer(
        "sh -c incus info foreman | grep -qx 'Status: RUNNING'",
        0,
        "",
    );
    // Inside, the old names are there until moved.
    f.answer("incus exec workshop -- sh -c ! ", 1, "");
    // Nothing of the chat era is.
    f.answer(CHAT_ERA_CHECK, 0, "");
    // The new names are not, so they are made after the moves.
    f.answer("incus exec workshop -- test -d", 1, "");
    f.answer("incus exec workshop -- id -u", 1, "");
}

/// How the run asks whether the chat era left anything in the container.
const CHAT_ERA_CHECK: &str = "incus exec workshop -- sh -c ! test -e /var/lib/industry-chat ";

#[test]
fn a_container_under_the_old_name_is_renamed_before_anything_else() {
    let w = full_world();
    let f = Fake::default();
    renamed_from_foreman(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let disable = position(
        &ran,
        "incus exec foreman -- systemctl disable --now industry-foreman.service",
    );
    let stop = position(&ran, "incus stop foreman");
    let rename = position(&ran, "incus rename foreman workshop");
    assert!(disable < stop && stop < rename, "{ran:#?}");
    let units = position(&ran, "rm -f /etc/systemd/system/industry-foreman.service");
    let state = position(
        &ran,
        "mv /var/lib/industry-foreman /var/lib/industry-workshop",
    );
    let relay = position(
        &ran,
        "mv /var/lib/industry-foreman-relay /var/lib/industry-workshop-relay",
    );
    let user = position(&ran, "usermod -l workshop-relay foreman-relay");
    let key = position(
        &ran,
        "mv /var/lib/industry-workshop/secrets/INDUSTRY_FOREMAN_GATE_KEY /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY",
    );
    assert!(
        rename < units && units < state,
        "nothing runs from what moves: {ran:#?}"
    );
    assert!(state < key, "the key moves with the state: {ran:#?}");
    // Before the steps that would make them new beside the old ones.
    assert!(
        state < position(&ran, "-g millwright /var/lib/industry-workshop"),
        "{ran:#?}"
    );
    assert!(relay < position(&ran, "useradd --system"), "{ran:#?}");
    assert!(user < position(&ran, "useradd --system"), "{ran:#?}");
    position(&ran, "rm -f -- /usr/local/bin/industry-foreman");
    // The secrets under their old names go once the gate's key has moved.
    let old = position(
        &ran,
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_FOREMAN_*",
    );
    assert!(key < old, "{ran:#?}");
    // Nothing of the chat era is touched: this release does not know it.
    assert!(
        !ran.iter()
            .any(|l| l.contains("industry-chat") || l.contains("chat-relay")),
        "{ran:#?}"
    );
}

#[test]
fn a_new_state_beside_the_old_one_stops_the_move() {
    let script = industry::workshop::moved_steps()
        .into_iter()
        .find(|s| s.what == "move /var/lib/industry-foreman to /var/lib/industry-workshop")
        .unwrap()
        .args
        .join(" ");
    assert!(
        script.contains("if [ -e /var/lib/industry-workshop ]; then") && script.contains("exit 1"),
        "{script}"
    );
}

#[test]
fn what_the_chat_era_left_in_the_container_stops_before_any_move() {
    let w = full_world();
    let f = Fake::default();
    renamed_from_foreman(&f);
    f.answer(CHAT_ERA_CHECK, 1, "");
    // The step that stops the run fails as `false` does.
    f.fails
        .borrow_mut()
        .push("incus exec workshop -- false".to_owned());
    fix_repo_answers(&f, &w);
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the chat era's names in the container must stop the run");
    };
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(e.contains("From the chat to foreman"), "{e}");
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.contains("mv /var/lib/industry-foreman")),
        "{ran:#?}"
    );
    // The check covers each of the chat era's names.
    let check = f
        .asked
        .borrow()
        .iter()
        .find(|l| l.starts_with(CHAT_ERA_CHECK))
        .cloned()
        .unwrap();
    for name in [
        "/var/lib/industry-chat-relay",
        "/usr/local/bin/industry-chat",
        "id -u chat-relay",
    ] {
        assert!(check.contains(name), "{name}: {check}");
    }
}

#[test]
fn what_the_chat_era_left_in_the_old_container_stops_before_the_rename() {
    let w = full_world();
    let f = Fake::default();
    renamed_from_foreman(&f);
    f.answer(
        "incus exec foreman -- sh -c ! test -e /var/lib/industry-chat ",
        1,
        "",
    );
    f.fails
        .borrow_mut()
        .push("incus exec foreman -- false".to_owned());
    fix_repo_answers(&f, &w);
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the chat era's names in the foreman container must stop the run");
    };
    assert!(e.contains("in the foreman container"), "{e}");
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    let ran = f.ran();
    for line in [
        "incus exec foreman -- systemctl disable",
        "incus stop foreman",
        "incus rename foreman",
    ] {
        assert!(!ran.iter().any(|l| l.contains(line)), "{line}: {ran:#?}");
    }
}

#[test]
fn a_stopped_old_container_is_started_to_be_checked() {
    let w = full_world();
    let f = Fake::default();
    renamed_from_foreman(&f);
    f.answer(
        "sh -c incus info foreman | grep -qx 'Status: RUNNING'",
        1,
        "",
    );
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let start = position(&ran, "incus start foreman");
    let checked =
        f.asked.borrow().iter().any(|l| {
            l.starts_with("incus exec foreman -- sh -c ! test -e /var/lib/industry-chat ")
        });
    assert!(checked, "{:#?}", f.asked.borrow());
    assert!(start < position(&ran, "incus stop foreman"), "{ran:#?}");
}

#[test]
fn caddy_is_given_the_new_name_on_a_run_after_the_rename() {
    // A run that renamed, then stopped, leaves Caddy on the old name; the
    // next run finds no rename to do.
    let w = full_world();
    industry::host::answers::save(
        &w.l,
        &industry::host::answers::Answers {
            settings_url: "git@github.com:example-org/industry-settings.git".into(),
            settings_dir: None,
            names: Some("tail1234".into()),
        },
    )
    .unwrap();
    let f = Fake::default();
    fresh(&f);
    f.answer("incus info workshop", 0, "");
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(!f.ran().iter().any(|l| l.contains("incus rename")));
    let caddy = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    assert!(caddy.contains("workshop.incus"), "{caddy}");
    assert!(!caddy.contains("foreman.incus"), "{caddy}");
}

#[test]
fn no_factory_can_take_the_workshops_container_names() {
    for name in [workshop::CONTAINER, workshop::OLD_CONTAINER] {
        assert!(settings::WORKSHOP_CONTAINERS.contains(&name), "{name}");
    }
}

#[test]
fn a_container_under_the_chat_era_name_alone_stops_before_any_step() {
    let w = full_world();
    let f = Fake::default();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    f.answer("incus info millwright", 0, "");
    f.answer("incus info workshop", 1, "");
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the chat era's container must stop the run");
    };
    assert!(e.contains("the millwright container"), "{e}");
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(e.contains("From the chat to foreman"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn two_containers_stop_before_any_step() {
    for (there, says) in [
        (
            &["foreman", "workshop"][..],
            "the foreman and the workshop containers are both here",
        ),
        (
            &["millwright", "workshop"],
            "the millwright and the workshop containers are both here",
        ),
        (
            &["millwright", "foreman"],
            "the millwright and the foreman containers are both here",
        ),
        (
            &["millwright", "foreman", "workshop"],
            "the millwright, the foreman and the workshop containers are all here",
        ),
    ] {
        let w = full_world();
        let f = Fake::default();
        host_answers(&f);
        fix_repo_answers(&f, &w);
        for c in ["millwright", "foreman", "workshop"] {
            f.answer(
                &format!("incus info {c}"),
                i32::from(!there.contains(&c)),
                "",
            );
        }
        let Err(Stop::Failed(e)) = run(&f, &w) else {
            panic!("{there:?} must stop the run");
        };
        assert!(e.contains(says), "{there:?}: {e}");
        assert!(e.contains("a person decides which"), "{there:?}: {e}");
        assert!(f.ran().is_empty(), "{there:?}: {:#?}", f.ran());
    }
}

#[test]
fn the_chat_eras_gate_line_in_industrys_keys_stops_before_any_step() {
    let w = full_world();
    let keys = w.l.home().join(".ssh/authorized_keys");
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(
        &keys,
        "restrict,command=\"x\" ssh-ed25519 AAAAOld industry-chat-gate\n",
    )
    .unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the chat era's gate line must stop the run");
    };
    assert!(e.contains("industry-chat-gate"), "{e}");
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn the_app_key_under_its_old_name_is_read() {
    let mut s = all_secrets();
    s[0].0 = "INDUSTRY_FOREMAN_APP_KEY";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(
        said.iter()
            .any(|l| l.contains("INDUSTRY_FOREMAN_APP_KEY is INDUSTRY_WORKSHOP_APP_KEY's old name")),
        "{said:#?}"
    );
    let pem = f
        .input_of("/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_APP_KEY")
        .expect("the key goes in under its new name");
    assert_eq!(pem.trim_end(), APP_KEY.trim_end());
}

#[test]
fn the_app_key_under_the_industrys_name_alone_starts_the_workshop() {
    let mut s = all_secrets();
    s[0].0 = "INDUSTRY_GITHUB_APP_KEY";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let pem = f
        .input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY")
        .expect("the container's copy is handed the industry's name");
    assert_eq!(pem.trim_end(), APP_KEY.trim_end());
}

#[test]
fn the_app_key_under_both_names_differing_is_78() {
    let mut s = all_secrets();
    s.push((
        "INDUSTRY_FOREMAN_APP_KEY",
        "c29tZXRoaW5nIGVsc2U=".to_owned(),
    ));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Settings(e)) = run(&f, &w) else {
        panic!("two keys must stop the run");
    };
    assert!(e.contains("both set and differ"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn the_sign_in_secrets_under_their_old_names_are_read() {
    let s: Vec<(&str, String)> = all_secrets()
        .into_iter()
        .map(|(k, v)| match k {
            "INDUSTRY_WORKSHOP_CLIENT_ID" => ("INDUSTRY_FOREMAN_CLIENT_ID", v),
            "INDUSTRY_WORKSHOP_CLIENT_SECRET" => ("INDUSTRY_FOREMAN_CLIENT_SECRET", v),
            _ => (k, v),
        })
        .collect();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    for (old, new) in [
        ("INDUSTRY_FOREMAN_CLIENT_ID", "INDUSTRY_WORKSHOP_CLIENT_ID"),
        (
            "INDUSTRY_FOREMAN_CLIENT_SECRET",
            "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        ),
    ] {
        assert!(
            said.iter()
                .any(|l| l.contains(&format!("{old} is {new}'s old name"))),
            "{said:#?}"
        );
        assert!(
            f.input_of(&format!("/var/lib/industry-workshop/secrets/{new}"))
                .is_some(),
            "{new} goes in under its new name"
        );
    }
}

#[test]
fn a_senders_key_under_its_old_name_is_read() {
    let key = "sender-key-0123456789abcdef";
    let mut s = all_secrets();
    s.push(("INDUSTRY_FOREMAN_SENDER_WORK_SESSION", key.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_sender(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains(
            "INDUSTRY_FOREMAN_SENDER_WORK_SESSION is INDUSTRY_WORKSHOP_SENDER_WORK_SESSION's old name"
        )),
        "{said:#?}"
    );
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_SENDER_WORK_SESSION";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
}

#[test]
fn a_senders_key_under_both_names_differing_is_78() {
    let mut s = all_secrets();
    s.push((
        "INDUSTRY_WORKSHOP_SENDER_WORK_SESSION",
        "sender-key-new-0123456789".to_owned(),
    ));
    s.push((
        "INDUSTRY_FOREMAN_SENDER_WORK_SESSION",
        "sender-key-old-0123456789".to_owned(),
    ));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_sender(&w);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Settings(e)) = run(&f, &w) else {
        panic!("two keys must stop the run");
    };
    assert!(e.contains("both set and differ"), "{e}");
    assert!(!e.contains("is not in industry's secrets"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn a_secret_under_a_chat_era_name_is_78() {
    let mut s = all_secrets();
    s.push(("INDUSTRY_CHAT_APP_KEY", app_key_b64()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Settings(e)) = run(&f, &w) else {
        panic!("a chat-era secret must stop the run");
    };
    assert!(e.contains("INDUSTRY_CHAT_APP_KEY"), "{e}");
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn foreman_create_runs_workshop_create_and_says_so() {
    let w = world(false, &[]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["foreman", "create", "--repo"])
        .arg(&w.repo)
        .arg("--secrets")
        .arg(&w.secrets)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("foreman create is workshop create's old name; running workshop create"),
        "{err}"
    );
    // workshop create's own refusal: these settings have no [workshop].
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("no [workshop]"), "{err}");
}

#[test]
fn chat_create_is_refused_with_the_way_on() {
    let w = world(true, &[]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["chat", "create", "--repo"])
        .arg(&w.repo)
        .arg("--secrets")
        .arg(&w.secrets)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("chat create is the chat era's name"), "{err}");
    assert!(err.contains("upgrade to v0.13.1 first"), "{err}");
    assert!(err.contains("From the chat to foreman"), "{err}");
}

#[test]
fn the_patrol_scan_user_and_its_one_sudo_rule() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let user = position(
        &ran,
        "useradd --system --user-group --no-create-home --home-dir /var/lib/patrol-scan \
         --shell /usr/sbin/nologin patrol-scan",
    );
    let home = position(
        &ran,
        "install -d -m 0700 -o patrol-scan -g patrol-scan /var/lib/patrol-scan",
    );
    // The patrol's folder is not in the workshop's state, which the scan
    // user cannot enter, and the scan user reads it through its group.
    let dir = position(
        &ran,
        "install -d -m 2750 -o millwright -g patrol-scan /var/lib/industry-patrol",
    );
    assert!(user < home && home < dir, "{ran:#?}");

    let new = "/etc/sudoers.d/.industry-patrol.new";
    let put = position(&ran, &format!("put {new} root:root 0440"));
    let check = position(&ran, &format!("visudo -cf {new}"));
    let mv = position(&ran, &format!("mv -f {new} /etc/sudoers.d/industry-patrol"));
    assert!(put < check && check < mv, "{ran:#?}");
    let rule = f.input_of(&format!("put {new}")).unwrap();
    assert!(
        rule.contains(
            "\nmillwright ALL = (root) NOPASSWD: /usr/local/bin/industry-patrol sandbox *\n"
        ),
        "{rule}"
    );
}

#[test]
fn a_patrol_rule_visudo_refuses_is_never_put_in_place() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.fails
        .borrow_mut()
        .push("incus exec workshop -- visudo".to_owned());
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.contains("/etc/sudoers.d/industry-patrol") && l.contains("mv -f")),
        "{ran:#?}"
    );
}

#[test]
fn the_container_gets_the_new_client_names_when_the_host_has_them() {
    let mut s = all_secrets();
    s[3].0 = "INDUSTRY_GITHUB_CLIENT_ID";
    s[4].0 = "INDUSTRY_GITHUB_CLIENT_SECRET";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let dir = "/var/lib/industry-workshop/secrets";
    assert_eq!(
        f.input_of(&format!("{dir}/INDUSTRY_GITHUB_CLIENT_ID"))
            .unwrap()
            .trim(),
        "Iv1.client"
    );
    assert!(
        f.input_of(&format!("{dir}/INDUSTRY_GITHUB_CLIENT_SECRET"))
            .is_some()
    );
    for old in [
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
    ] {
        assert!(f.input_of(&format!("{dir}/{old}")).is_none(), "{old}");
    }
}

#[test]
fn the_container_gets_the_old_client_names_only_when_the_host_has_no_new_ones() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let dir = "/var/lib/industry-workshop/secrets";
    assert!(
        f.input_of(&format!("{dir}/INDUSTRY_WORKSHOP_CLIENT_ID"))
            .is_some()
    );
    assert!(
        f.input_of(&format!("{dir}/INDUSTRY_GITHUB_CLIENT_ID"))
            .is_none()
    );
}

#[test]
fn the_first_clone_reads_the_settings_with_its_own_gh_and_leaves_pis_alone() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    // The token is minted for the settings repository, to read its code only.
    let mint = f
        .github
        .seen()
        .into_iter()
        .find(|s| s.method == "POST" && s.path.ends_with("/access_tokens"))
        .expect("a token is minted for the clone");
    let body: serde_json::Value = serde_json::from_str(&mint.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"permissions": {"contents": "read"}, "repositories": ["industry-settings"]}),
        "{}",
        mint.body
    );
    // It goes to the pull's gh directory, which the clone runs with.
    let hosts = f
        .input_of("/var/lib/industry-workshop/pull-gh/hosts.yml")
        .unwrap();
    assert!(hosts.contains(APP_TOKEN));
    let clone = f
        .ran()
        .into_iter()
        .find(|l| l.contains("git clone --quiet --config credential.helper"))
        .unwrap();
    assert!(
        clone.contains("GH_CONFIG_DIR=/var/lib/industry-workshop/pull-gh "),
        "{clone}"
    );
    // pi's gh directory gets nothing from create: serve writes it with the
    // agents' scoped token.
    assert!(
        f.input_of("/var/lib/industry-workshop/gh/hosts.yml")
            .is_none(),
        "the clone's token must not reach pi's gh"
    );
    assert!(
        f.ran().iter().any(|l| l.contains(
            "install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/pull-gh"
        )),
        "the pull's directory is made"
    );
}

#[test]
fn without_github_the_workshop_gets_the_old_app_id_beside_the_key() {
    let mut s = all_secrets();
    s.push(("INDUSTRY_GITHUB_APP_ID", "123456".to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml)
        .unwrap()
        .replace("[github]\napp_id = 123456\n", "");
    assert!(!text.contains("[github]"));
    std::fs::write(&toml, text).unwrap();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert_eq!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_ID")
            .unwrap()
            .trim(),
        "123456"
    );
}

#[test]
fn with_github_the_workshop_gets_no_old_app_id() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_ID")
            .is_none()
    );
}
