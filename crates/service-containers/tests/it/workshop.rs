//! `industry workshop create` against a fake runner, as `tests/it/create.rs` runs
//! `factory create`: which commands it runs, in what order, what a second
//! run leaves alone, and that no secret is on a command line.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common::fake::APPLIED_BEFORE;
use crate::common::{self, Fake};

use base64::Engine;
use provision::layout::Layout;
use provision::{BootStep, Fault, Op, Presence, Refusal, Said, Service, Target, Times};
use service_containers::toolchain;
use service_containers::workshop::{self, Stop};
use tehas_ports::fake::World as CodeWorld;
use tehas_ports::{Actor, Scope};

const APP_KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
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
/// pi-rukas's `git ls-remote --tags`: the newest of line 0, and of line
/// 0.15 that tehas's branch follows, is v0.15.50, an annotated tag. Line
/// 0.14 stops at v0.14.9, and neither the release candidate nor v1 is taken.
const RUKAS_TAGS: &str = "\
2222222222222222222222222222222222222222\trefs/tags/v0.14.9
3333333333333333333333333333333333333333\trefs/tags/v0.15.50
1111111111111111111111111111111111111111\trefs/tags/v0.15.50^{}
4444444444444444444444444444444444444444\trefs/tags/v0.16.0-rc1
5555555555555555555555555555555555555555\trefs/tags/v1.0.0
";
/// How the container's user asks for pi-rukas's tags.
const RUKAS_TAGS_ASK: &str = "exec workshop as millwright in /home/millwright \
     with HOME=/home/millwright with USER=millwright: git ls-remote --tags";
/// A command as the container's user, as [`RUKAS_TAGS_ASK`] runs one.
fn as_millwright(command: &str) -> String {
    RUKAS_TAGS_ASK.replace("git ls-remote --tags", command)
}

/// The vendored versions.env with `follow` as its one `PI_RUKAS_FOLLOW`
/// line. A vendored 1.0.x release carries `release:0`, a commit of tehas's
/// v2 branch `release:0.15`.
fn versions_following(follow: &str) -> String {
    let mut text: String = toolchain::VENDORED
        .lines()
        .filter(|l| !l.starts_with("PI_RUKAS_FOLLOW="))
        .map(|l| format!("{l}\n"))
        .collect();
    text.push_str(&format!("PI_RUKAS_FOLLOW={follow}\n"));
    text
}

/// The toolchain of the vendored versions.env, read as `workshop create`
/// reads it.
fn vendored() -> toolchain::Toolchain {
    match workshop::toolchain_of(toolchain::VENDORED) {
        Ok(t) => t,
        Err(_) => panic!("the vendored versions.env does not read"),
    }
}

fn following(follow: &str) -> toolchain::Toolchain {
    toolchain::parse(&versions_following(follow)).unwrap()
}

/// A commit a tehas release could pin pi-rukas at.
const PIN: &str = "6666666666666666666666666666666666666666";

/// Where a run with the vendored versions.env moves pi-rukas, and how it
/// says so (`pinned` or the release taken). A tehas release pins a commit;
/// a commit of tehas's branch, which the 2.0 branch vendors until the trio,
/// follows a line, whose tags `f` then answers with [`RUKAS_TAGS`].
fn vendored_rukas(f: &Fake) -> (String, String) {
    let t = vendored();
    if t.rukas_needs_tags() {
        f.answer(&[RUKAS_TAGS_ASK], 0, RUKAS_TAGS);
    }
    t.rukas_target(RUKAS_TAGS)
        .expect("the vendored versions.env names a commit or a line with a tag")
}

/// Whether the vendored files are a tehas release, by their MANIFEST's
/// `tag` line, and not a commit of a branch.
fn vendored_release() -> bool {
    include_str!("../../../../vendor/tehas/MANIFEST")
        .lines()
        .any(|l| l.starts_with("tag "))
}

/// The pi-rukas part of a run alone, for a toolchain the vendored release
/// does not have: what it ended with and what it said.
fn rukas_run(f: &Fake, tools: &toolchain::Toolchain) -> (Result<(), Stop>, Vec<String>) {
    made(f);
    let mut said = Vec::new();
    let got = workshop::rukas(f, tools, &mut |l: &str| said.push(l.to_owned()));
    (got, said)
}

/// Where the container keeps the digest it has applied.
const APPLIED: &str = "/var/lib/industry-workshop.applied";
/// What a whole run leaves at [`APPLIED_BEFORE`].
const MOVED: &str = "moved\n";
const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHostKeyOfTheIndustryHost root@host\n";

/// The settings repository the example names.
const SETTINGS_REPO: &str = "example-org/industry-settings";

/// A host whose code host has the settings repository, private to a
/// stranger, where the token for the clone is minted (I4 slice 22c).
fn fake() -> Fake {
    Fake::new(Some((
        SETTINGS_REPO,
        CodeWorld::new().named(SETTINGS_REPO).private(),
    )))
}

const ON: Service = Service::Workshop;

/// The workshop's container as a first run leaves it: running, on its own
/// isolated device.
fn made(f: &Fake) {
    f.made(ON, provision::create::ISOLATED);
}

/// The digest the container says it has applied, as a whole run leaves it.
fn applied_is(f: &Fake, digest: &str) {
    f.seed(ON, APPLIED, digest);
    f.seed(ON, APPLIED_BEFORE, MOVED);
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
    /// The skills repositories main.rs would pass in, read from the host's
    /// record; none until [`with_repo_skill`] puts one there.
    installed: std::cell::RefCell<Vec<settings::InstalledSkillRepo>>,
}

const CHAT: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
                    model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
                    url = \"http://industry.lan\"\n";

fn world(chat: bool, secrets: &[(&str, &str)]) -> World {
    let root = testing::TestDir::new("industry-workshop-create");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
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
    }
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in service_containers::workshop::PROGRAMS {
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
        installed: std::cell::RefCell::default(),
    }
}

fn app_key_b64() -> String {
    base64::engine::general_purpose::STANDARD.encode(APP_KEY)
}

fn all_secrets() -> Vec<(&'static str, String)> {
    vec![
        ("INDUSTRY_GITHUB_APP_KEY", app_key_b64()),
        ("INDUSTRY_GATEWAY_KEY_MILLWRIGHT", GATEWAY_KEY.to_owned()),
        ("INDUSTRY_MCP_KEY_ACME_WEB", MCP_KEY.to_owned()),
        ("INDUSTRY_GITHUB_CLIENT_ID", "Iv1.client".to_owned()),
        ("INDUSTRY_GITHUB_CLIENT_SECRET", "client-secret".to_owned()),
    ]
}

fn full_world() -> World {
    let s = all_secrets();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    world(true, &pairs)
}

/// What a container made from scratch answers: nothing is there yet.
fn fresh(f: &Fake) {
    f.answer(&["exec workshop"], 1, "");
    f.answer(&["sh -c test"], 1, "");
    f.answer(&["test -d"], 1, "");
    f.answer(&["grep -qxF"], 1, "");
    host_answers(f);
}

/// What the host and the container answer on every run.
fn host_answers(f: &Fake) {
    f.answer(
        &["getent passwd industry-gate"],
        0,
        "industry-gate:x:997:997::/var/lib/industry-gate:/bin/sh\n",
    );
    f.answer(&["id -nG industry-gate"], 0, "industry-gate\n");
    f.answer(
        &["git -C"],
        0,
        "git@github.com:example-org/industry-settings.git\n",
    );
    f.seed(
        ON,
        "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY.pub",
        GATE_PUBLIC,
    );
    f.seed(
        ON,
        "/home/millwright/pi-rukas/extension/package.json",
        RUKAS_PACKAGE,
    );
    f.answer(&[RUKAS_TAGS_ASK], 0, RUKAS_TAGS);
}

fn fix_repo_answers(f: &Fake, w: &World) {
    let r = w.repo.display().to_string();
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {r} remote get-url origin"
        )],
        0,
        "git@github.com:example-org/industry-settings.git\n",
    );
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {r} rev-parse --show-prefix"
        )],
        0,
        "\n",
    );
}

fn create(
    f: &Fake,
    w: &World,
    s: &provision::layout::Loaded,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let installed = w.installed.borrow();
    let skills = workshop::Skills {
        dir: &w.skills,
        installed: &installed,
    };
    workshop::create(f, &w.l, s, &w.repo, &w.secrets, skills, say)
}

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    let s = provision::layout::load_settings(&w.l, &w.repo);
    let s = match s {
        Ok(s) => s,
        Err(p) => panic!("{p}"),
    };
    create(f, w, &s, &mut |l: &str| said.push(l.to_owned())).map(|()| said)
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let (commit, _) = vendored_rukas(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let launch = position(&ran, "launch workshop images:ubuntu/26.04");
    assert!(ran[launch].ends_with(" isolated"), "{}", ran[launch]);
    assert!(ran[launch].contains("cpus=2 memory=4096MiB"));
    assert!(
        !ran[launch].contains("nesting"),
        "no nesting: the chat runs no Docker"
    );
    let t = vendored();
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
    // A release pins pi-rukas: its commit is checked out, and no tag is
    // looked up. A line's newest tag is looked up first.
    let checkout = format!("checkout -q --detach {commit}");
    assert_eq!(
        f.asked().iter().any(|l| l.contains("ls-remote")),
        vendored().rukas_needs_tags(),
        "only a line asks upstream for tags"
    );
    let order = [
        "launch workshop",
        "useradd --create-home --shell /bin/bash millwright",
        "install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop",
        "install -d -m 0700 -- /var/lib/industry-workshop/tmp",
        "install -d -m 0700 -o root -g root /var/lib/industry-workshop-keys",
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
        "rm -f -- /var/lib/industry-workshop.applied",
        "/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY",
        "/home/millwright/.ssh/config",
        "/home/millwright/.pi/agent/models.json",
        "/home/millwright/.config/millwright/acme-web.env",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_SECRET",
        "as workshop:/usr/local/bin/industry-workshop",
        "/etc/systemd/system/industry-workshop.service",
        "systemctl daemon-reload",
        "systemctl enable --now industry-workshop-pull.timer",
        "systemctl start industry-workshop-pull.service",
        "systemctl enable industry-workshop-relay.service",
        "systemctl restart industry-workshop-relay.service",
        "systemctl enable industry-workshop.service",
        "systemctl restart industry-workshop.service",
        "put workshop:/var/lib/industry-workshop.applied",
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(!f.every_line().iter().any(|l| l.contains("panel")));
    assert!(!said.iter().any(|l| l.contains("Tokens")), "{said:#?}");
}

#[test]
fn a_changed_url_restarts_the_chat() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    with_panels(&w);
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, &applied);
    run(&again, &w).unwrap();
    let ran = again.ran();
    let pull = position(&ran, "systemctl start industry-workshop-pull.service");
    assert!(
        pull < position(&ran, "systemctl restart industry-workshop.service"),
        "the chat reads the setting from its clone: {ran:#?}"
    );
    let now = again
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied");
    assert_ne!(applied, now);

    // Applied, a third run restarts nothing.
    let third = fake();
    host_answers(&third);
    fix_repo_answers(&third, &w);
    made(&third);
    applied_is(&third, &now);
    run(&third, &w).unwrap();
    assert!(third.ran().is_empty(), "{:#?}", third.ran());
}

#[test]
fn second_run_changes_nothing() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, &applied);
    let said = run(&again, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = again.ran();
    assert!(ran.is_empty(), "a second run made or changed: {ran:#?}");
    assert_eq!(
        again.code().sent(),
        0,
        "no token is minted when the clone is there"
    );
}

/// The service does not start beside a sign-in file in the secrets, so the
/// same digest does not count as applied then: the run writes everything
/// again, and takes the file away with the name a put writes first.
#[test]
fn a_sign_in_file_in_the_secrets_is_taken_out_though_the_digest_is_the_same() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, &applied);
    again.answer(
        &["for f; do if [ -e", "INDUSTRY_GITHUB_CLIENT_ID"],
        0,
        "/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID\n",
    );
    let said = run(&again, &w).unwrap();
    assert!(
        !said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = again.ran();
    let forget = position(&ran, "rm -f -- /var/lib/industry-workshop.applied");
    let key = position(
        &ran,
        "put workshop:/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_CLIENT_ID",
    );
    let take = position(
        &ran,
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID \
         /var/lib/industry-workshop/secrets/.INDUSTRY_GITHUB_CLIENT_ID.new",
    );
    let unit = position(&ran, "/etc/systemd/system/industry-workshop.service");
    let start = position(&ran, "systemctl restart industry-workshop.service");
    let record = position(&ran, "put workshop:/var/lib/industry-workshop.applied");
    let order = [forget, key, take, unit, start, record];
    assert!(order.is_sorted(), "{order:?} in {ran:#?}");
}

/// A container that does not say what stands in the secrets stops the run
/// before it writes anything.
#[test]
fn secrets_that_do_not_answer_stop_the_run() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied");
    written_on_the_host(&first, &w);

    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, &applied);
    again.answer(&["for f; do if [ -e"], 1, "");
    let Err(Stop::Failed(e)) = run(&again, &w) else {
        panic!("the run went on");
    };
    assert!(e.contains("/var/lib/industry-workshop/secrets"), "{e}");
    assert!(again.ran().is_empty(), "{:#?}", again.ran());
}

#[test]
fn a_missing_applied_file_applies_everything() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("none applied yet")),
        "{said:#?}"
    );
    assert!(f.input_of("/var/lib/industry-workshop.applied").is_some());
    assert!(
        f.ran().iter().any(|l| l.contains("systemctl")),
        "{:#?}",
        f.ran()
    );
}

/// The paths 1.x's patrol left in the workshop's container.
const PATROL_PATHS: [&str; 5] = [
    "/etc/sudoers.d/industry-patrol",
    "/etc/sudoers.d/.industry-patrol.new",
    "/usr/local/bin/industry-patrol",
    "/var/lib/industry-patrol",
    "/var/lib/patrol-scan",
];

/// The container's cleanup as `workshop create` ran it, and the script it
/// gave `sh -c`.
fn patrol_cleanup(ran: &[String]) -> (usize, String) {
    let at = position(
        ran,
        "exec workshop: sh -c rm -rf -- /etc/sudoers.d/industry-patrol",
    );
    let (_, script) = ran[at]
        .split_once(" sh -c ")
        .unwrap_or_else(|| panic!("{}", ran[at]));
    (at, script.to_owned())
}

/// What 1.x's patrol left goes: in the container its sudoers rules,
/// `industry-patrol`, its folder and the scan user as root, and the token
/// directory as the workshop's user, whose it is; on the host the program
/// and the `.prev` an upgrade kept of it.
/// Nothing pushes `industry-patrol` any more.
#[test]
fn what_the_patrol_left_is_taken_away() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let (_, script) = patrol_cleanup(&ran);
    assert!(
        script.starts_with(&format!("rm -rf -- {} && ", PATROL_PATHS.join(" "))),
        "{script}"
    );
    assert!(
        script.contains("userdel patrol-scan") && script.contains("groupdel patrol-scan"),
        "{script}"
    );
    let token = as_millwright("rm -rf -- /var/lib/industry-workshop/patrol-gh");
    assert!(ran.contains(&token), "{ran:#?}");
    let bin = w.l.bin().join("industry-patrol").display().to_string();
    assert!(
        ran.contains(&format!("rm -f -- {bin} {bin}.prev")),
        "{ran:#?}"
    );
}

/// The container's cleanup comes after the workshop's restart: until then a
/// 1.x workshop renews the patrol's token and writes its directory again.
#[test]
fn the_patrol_cleanup_runs_after_the_workshop_restarts() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let restart = position(&ran, "systemctl restart industry-workshop.service");
    let (cleanup, _) = patrol_cleanup(&ran);
    let token = position(&ran, "patrol-gh");
    assert!(restart < cleanup && restart < token, "{ran:#?}");
    assert_eq!(
        ran.iter().filter(|l| l.contains("patrol-gh")).count(),
        1,
        "{ran:#?}"
    );
}

/// Runs the cleanup's script with stand-ins for every command it calls,
/// `id` and `getent` answering `found`, and says what it called.
fn cleanup_calls(root: &Path, script: &str, found: bool) -> (bool, String) {
    let bin = root.join(if found { "bin-found" } else { "bin-absent" });
    std::fs::create_dir_all(&bin).unwrap();
    let log = bin.join("calls");
    let code = if found { 0 } else { 1 };
    for c in ["rm", "id", "getent", "userdel", "groupdel"] {
        let answer = if matches!(c, "id" | "getent") {
            code
        } else {
            0
        };
        write_mode(
            &bin.join(c),
            &format!(
                "#!/bin/sh\necho \"{c} $*\" >>'{}'\nexit {answer}\n",
                log.display()
            ),
            0o755,
        );
    }
    let ok = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .env("PATH", &bin)
        .status()
        .unwrap()
        .success();
    (ok, std::fs::read_to_string(&log).unwrap_or_default())
}

/// A container that never ran 1.x has none of it: the cleanup still
/// passes and deletes no user or group. One that did loses both.
#[test]
fn the_patrol_cleanup_passes_when_nothing_is_there() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let (_, script) = patrol_cleanup(&f.ran());
    let (ok, calls) = cleanup_calls(&w.root.join("cleanup"), &script, false);
    assert!(ok, "{calls}");
    assert!(
        !calls.contains("userdel") && !calls.contains("groupdel"),
        "{calls}"
    );
    assert!(calls.starts_with("rm -rf -- "), "{calls}");
    let (ok, calls) = cleanup_calls(&w.root.join("cleanup"), &script, true);
    assert!(ok, "{calls}");
    assert!(
        calls.contains("userdel patrol-scan\n") && calls.contains("groupdel patrol-scan\n"),
        "{calls}"
    );
}

/// A live container whose applied digest cannot be read: the run must stop
/// before it writes anything, not take it as nothing applied.
fn unreadable(f: &Fake, w: &World, fault: provision::Fault) -> String {
    made(f);
    // The third read: pi-rukas's package.json and the gate's key come first.
    f.port().fail(Op::Read, Times::Nth(2), fault);
    host_answers(f);
    fix_repo_answers(f, w);
    let Err(Stop::Failed(e)) = run(f, w) else {
        panic!("the run must stop");
    };
    assert!(e.contains("/var/lib/industry-workshop.applied"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    assert!(f.input_of("/var/lib/industry-workshop.applied").is_none());
    e
}

#[test]
fn an_applied_digest_that_cannot_be_read_stops_and_pushes_nothing() {
    let w = full_world();
    let f = fake();
    let stopped = Fault::NotRunning(Said::new("Error: Instance is not running"));
    let e = unreadable(&f, &w, stopped);
    assert!(e.contains("Instance is not running"), "{e}");

    // cat's own error, but not for a missing file.
    let f = fake();
    let denied = Fault::Refused(
        Refusal::Invalid,
        Said::new("exit 1: cat: /var/lib/industry-workshop.applied: Permission denied"),
    );
    let e = unreadable(&f, &w, denied);
    assert!(e.contains("Permission denied"), "{e}");
}

#[test]
fn an_applied_digest_read_that_cannot_start_stops_and_pushes_nothing() {
    let w = full_world();
    let f = fake();
    let gone = Fault::Unreachable(Said::new("the machine host: not found"));
    let e = unreadable(&f, &w, gone);
    assert!(e.contains("not found"), "{e}");
}

#[test]
fn a_container_that_never_boots_stops_the_chat_and_says_where_it_is_stuck() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    // Made by hand, stopped: it is started, and its boot never ends.
    f.there(ON, Presence::Stopped)
        .boots(&Target::Service(ON), &[BootStep::Waiting]);
    let mut said = Vec::new();
    let Err(Stop::Failed(e)) = create(
        &f,
        &w,
        &provision::layout::load_settings(&w.l, &w.repo).unwrap(),
        &mut |l: &str| said.push(l.to_owned()),
    ) else {
        panic!("the chat must stop");
    };
    assert!(e.contains("workshop"), "{e}");
    assert!(e.contains("has not booted"), "{e}");
    assert!(
        said.contains(&"wait for systemd: waiting".to_owned()),
        "{said:#?}"
    );
    assert!(
        !f.ran().iter().any(|l| l.contains("useradd")),
        "nothing runs past the wait"
    );
}

#[test]
fn a_changed_secret_is_applied_again() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .unwrap();

    let mut s = all_secrets();
    s[2].1 = "mcpkey-acme-web-rotated-0123456789".to_owned();
    let text: String = s.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    write_mode(&w.secrets.join("industry.env"), &text, 0o600);
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, &applied);
    run(&again, &w).unwrap();
    assert_eq!(
        again.input_of("INDUSTRY_MCP_KEY_ACME_WEB").unwrap().trim(),
        "mcpkey-acme-web-rotated-0123456789"
    );
    position(&again.ran(), "systemctl restart industry-workshop.service");
}

/// The workshop mints its own tokens in its container (it is a long-running
/// service that outlives a token), so the container is given the industry's
/// key as a file, and nothing else of the app's. Serve reads it as root.
#[test]
fn the_workshop_gets_the_industry_key_as_a_private_file() {
    let mut s = all_secrets();
    s[0].0 = "INDUSTRY_GITHUB_APP_KEY";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let push = f
        .ran()
        .into_iter()
        .find(|l| l.contains("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY"))
        .expect("the key is pushed");
    assert!(
        push.ends_with(
            "put workshop:/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY root:root 0600"
        ),
        "{push}"
    );
    assert!(
        f.input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
            .unwrap()
            .contains("PRIVATE KEY")
    );
}

/// The App's sign-in: its key, client id and client secret are root's files
/// of mode 0600 under their own folder, which is root's and 0700, beside the
/// other folders. No put owned by the user carries one of the three names,
/// and every apply takes the three files out of the secrets.
#[test]
fn the_sign_in_secrets_are_root_s_under_their_own_folder() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(
        ran.iter()
            .any(|l| l
                .contains("install -d -m 0700 -o root -g root /var/lib/industry-workshop-keys")),
        "the keys folder is not made root's and 0700: {ran:#?}"
    );
    for name in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ] {
        let at = format!("/var/lib/industry-workshop-keys/{name}");
        let push = ran
            .iter()
            .find(|l| l.contains(&at))
            .unwrap_or_else(|| panic!("no put of {name} in {ran:#?}"));
        assert!(
            push.ends_with(&format!("put workshop:{at} root:root 0600")),
            "{push}"
        );
        for l in &ran {
            if l.starts_with("put workshop:") && l.contains(name) {
                assert!(
                    !l.contains("millwright:millwright"),
                    "a sign-in name on a put of the user's: {l}"
                );
            }
        }
        assert!(
            ran.iter().any(|l| {
                l.contains("rm -f") && l.contains(&format!("{}/{}", workshop::SECRETS, name))
            }),
            "the {name} is left in the secrets: {ran:#?}"
        );
    }
}

#[test]
fn secrets_travel_on_stdin() {
    let w = full_world();
    let f = fake();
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
    // And each call as the adapter writes it: no secret in a line, and
    // only the length of what went on its standard input kept.
    let lines = f.adapter_lines();
    let key = lines
        .iter()
        .find(|(argv, _)| {
            argv.iter()
                .any(|w| w == "/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB")
        })
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(key.1.is_some_and(|n| n > 0), "{key:?}");
    for (argv, _) in &lines {
        for secret in secret_words {
            assert!(!argv.iter().any(|w| w.contains(secret)), "{argv:?}");
        }
    }
    let pem = f
        .input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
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
            "put workshop:/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB millwright:millwright 0600"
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
    let f = fake();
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
            "put workshop:/var/lib/industry-workshop-relay/gateway-key workshop-relay:workshop-relay 0600"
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let keygen = &ran[position(&ran, "ssh-keygen")];
    assert_eq!(
        *keygen,
        as_millwright(
            "ssh-keygen -q -t ed25519 -N  -C industry-workshop-gate -f /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY"
        ),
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
    let f = fake();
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
fn a_gate_line_leaves_industrys_keys() {
    let w = full_world();
    let keys = w.l.home().join(".ssh/authorized_keys");
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(
        &keys,
        "ssh-ed25519 AAAAOther someone\nrestrict,command=\"x\" ssh-ed25519 AAAAOld industry-workshop-gate\n",
    )
    .unwrap();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let sed = &ran[position(
        &ran,
        &format!(
            "sed -i -e / industry-workshop-gate[[:space:]]*$/d {}",
            keys.display()
        ),
    )];
    assert!(
        sed.starts_with("sed -i "),
        "the file keeps its owner and mode: {sed}"
    );

    std::fs::write(&keys, "ssh-ed25519 AAAAOther someone\n").unwrap();
    let again = fake();
    fresh(&again);
    fix_repo_answers(&again, &w);
    run(&again, &w).unwrap();
    assert!(!again.ran().iter().any(|l| l.starts_with("sed")));
}

#[test]
fn sudo_lets_the_gate_user_run_the_gate_as_industry_and_nothing_else() {
    let w = full_world();
    let f = fake();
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.fail("visudo");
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
    let f = fake();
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
    let f = fake();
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
    let f = fake();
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
            "MW_GATE=gate",
            "MW_MCP_KEY_FILE=/var/lib/industry-workshop/secrets/INDUSTRY_MCP_KEY_ACME_WEB",
        ]
    );
}

#[test]
fn the_settings_clone_is_read_only_and_follows_the_prefix() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {} rev-parse --show-prefix",
            w.repo.display()
        )],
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
}

/// The two reads of the checkout run as the industry user, on the one
/// host line the machine port owns for a run as a user
/// (`provision::host_as_user`): root asks no git of a checkout the
/// industry user can change, whose git config root's git would then read,
/// and no `safe.directory` widens root's git to every checkout (#2357).
#[test]
fn the_checkout_reads_run_as_the_industry_user_and_root_asks_no_git() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let r = w.repo.display().to_string();
    let asked = f.asked();
    assert!(
        asked
            .iter()
            .any(|l| l == &format!("runuser -u industry -- git -C {r} remote get-url origin")),
        "{asked:#?}"
    );
    assert!(
        asked
            .iter()
            .any(|l| l == &format!("runuser -u industry -- git -C {r} rev-parse --show-prefix")),
        "{asked:#?}"
    );
    assert!(
        !asked.iter().any(|l| l.starts_with("git ")),
        "root asks no git of the industry user's checkout: {asked:#?}"
    );
    assert!(
        !f.every_line().iter().any(|l| l.contains("safe.directory")),
        "no run sets git's trust to every checkout"
    );
}

#[test]
fn no_chat_is_78() {
    let w = world(false, &[]);
    let f = fake();
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    let got = create(&f, &w, &s, &mut |_| {});
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
    assert!(f.ran().is_empty() && f.asked().is_empty());
}

#[test]
fn a_missing_secret_is_78_before_any_step() {
    for missing in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
        "INDUSTRY_MCP_KEY_ACME_WEB",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ] {
        let s = all_secrets();
        let pairs: Vec<(&str, &str)> = s
            .iter()
            .filter(|(k, _)| *k != missing)
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        let w = world(true, &pairs);
        let f = fake();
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

/// The App's key is checked before any step to be an RSA key, the one
/// kind the App signs its JSON Web Token with: base64 of anything else is
/// refused, naming the variable and never its value.
#[test]
fn an_app_key_that_cannot_sign_is_78_before_any_step() {
    let not_a_key = base64::engine::general_purpose::STANDARD
        .encode("-----BEGIN RSA PRIVATE KEY-----\nbm90IGEga2V5\n-----END RSA PRIVATE KEY-----\n");
    let mut s = all_secrets();
    s[0].1 = not_a_key.clone();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("INDUSTRY_GITHUB_APP_KEY"), "{e}");
            assert!(!e.contains(&not_a_key) && !e.contains("bm90"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

/// The key the workshop is handed is one the App signs a JSON Web Token
/// with, as GitHub decodes it.
#[test]
fn the_app_key_handed_to_the_workshop_signs_a_jwt() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let pem = f
        .input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
        .unwrap();
    let jwt = github_client::app::jwt(5452597, &pem, 1_793_000_000).unwrap();
    assert_eq!(jwt.split('.').count(), 3, "{jwt}");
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
    let f = fake();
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_SENDER_WORK_SESSION";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
    let push = f.ran().into_iter().find(|l| l.contains(file)).unwrap();
    assert!(
        push.ends_with(&format!("put workshop:{file} millwright:millwright 0600")),
        "{push}"
    );
    for l in f.every_line() {
        assert!(!l.contains(key), "a sender's key on a command line: {l}");
    }
}

fn with_obeya(w: &World) {
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "url = \"http://industry.lan\"\n",
        "url = \"http://industry.lan\"\nannexes = [\"obeya\"]\n",
    );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[annex.obeya]\nurl = \"http://obeya.lan\"\nlisten = \"0.0.0.0:8493\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
        ),
    )
    .unwrap();
}

#[test]
fn with_obeya_the_workshop_needs_its_key_before_any_step() {
    let w = full_world();
    with_obeya(&w);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(e.contains("INDUSTRY_ANNEX_OBEYA_KEY"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:?}", f.ran());
}

#[test]
fn a_short_obeya_key_is_refused_without_showing_it() {
    let mut s = all_secrets();
    s.push(("INDUSTRY_ANNEX_OBEYA_KEY", "short".to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_obeya(&w);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("INDUSTRY_ANNEX_OBEYA_KEY"), "{e}");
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
    s.push(("INDUSTRY_ANNEX_OBEYA_KEY", key.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_obeya(&w);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let file = "/var/lib/industry-workshop/secrets/INDUSTRY_ANNEX_OBEYA_KEY";
    assert_eq!(f.input_of(file).unwrap().trim(), key);
    for l in f.every_line() {
        assert!(!l.contains(key), "Obeya's key on a command line: {l}");
    }
}

#[test]
fn without_obeya_the_workshop_gets_no_obeya_key() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(f.input_of("INDUSTRY_ANNEX_OBEYA_KEY").is_none());
}

#[test]
fn a_bad_app_key_is_78() {
    let mut s = all_secrets();
    s[0].1 = "bm90IGEga2V5".to_owned();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    assert!(matches!(run(&f, &w), Err(Stop::Settings(_))));
    assert!(f.ran().is_empty());
}

#[test]
fn a_missing_program_stops_before_any_step() {
    let w = full_world();
    std::fs::remove_file(w.l.bin().join("industry-mcp")).unwrap();
    let f = fake();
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
    let f = fake();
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
        .filter(|n| n != "millwright-release")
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {} remote get-url origin",
            w.repo.display()
        )],
        0,
        "/srv/git/settings.git\n",
    );
    assert!(matches!(run(&f, &w), Err(Stop::Settings(_))));
    assert!(f.ran().is_empty());
}

#[test]
fn github_https_takes_the_ssh_github_com_forms() {
    for remote in [
        "git@github.com:acme/app.git",
        "ssh://git@github.com/acme/app.git",
        "https://github.com/acme/app.git",
        "ssh://git@ssh.github.com:443/acme/app.git",
        "ssh://git@ssh.github.com/acme/app.git",
        "ssh://git@ssh.github.com:443/acme/app",
        "ssh://git@ssh.github.com/acme/app",
        "ssh://git@ssh.github.com:443/acme/app/",
        "ssh://git@ssh.github.com/acme/app/",
        "ssh://git@ssh.github.com:443/acme/app.git/",
        "ssh://git@ssh.github.com/acme/app.git/",
    ] {
        assert_eq!(
            workshop::github_https(remote).as_deref(),
            Some("https://github.com/acme/app.git"),
            "{remote}"
        );
    }
    for remote in [
        "https://ssh.github.com.evil.example/acme/app.git",
        "ssh://git@ssh.github.com:22/acme/app.git",
        "ssh://git@ssh.github.com:4434/acme/app.git",
        "ssh://git@ssh.github.com/../app",
        "ssh://ssh.github.com/acme/app.git",
        "git@ssh.github.com:acme/app.git",
        "ssh://git@ssh.github.com:443/acme",
        "ssh://git@ssh.github.com:443/acme/app/extra",
        "ssh://git@ssh.github.com:443//acme/app.git",
    ] {
        assert_eq!(workshop::github_https(remote), None, "{remote}");
    }
}

#[test]
fn github_https_names_the_clone_url_of_every_github_remote_form() {
    for remote in [
        "https://github.com/acme/app",
        "https://github.com/acme/app/",
        "https://github.com/acme/app.git/",
        "https://github.com/acme/app//",
        "git@github.com:acme/app",
        "git@github.com:acme/app.git/",
        "ssh://git@github.com/acme/app",
        "ssh://git@github.com/acme/app/",
    ] {
        assert_eq!(
            workshop::github_https(remote).as_deref(),
            Some("https://github.com/acme/app.git"),
            "{remote}"
        );
    }
    // The case is kept as written, and one `.git` is stripped, not two.
    assert_eq!(
        workshop::github_https("https://github.com/Acme/App").as_deref(),
        Some("https://github.com/Acme/App.git")
    );
    assert_eq!(
        workshop::github_https("https://github.com/acme/app.git.git").as_deref(),
        Some("https://github.com/acme/app.git.git")
    );
    for remote in [
        "",
        "http://github.com/acme/app.git",
        "https://user:token@github.com/acme/app.git",
        "https://GitHub.com/acme/app.git",
        "https://github.com:443/acme/app.git",
        "ssh://git@github.com:22/acme/app.git",
        "https://gitlab.com/acme/app.git",
        "https://ghe.example.com/acme/app.git",
        "https://github.com.evil.example/acme/app.git",
        "https://github.com/acme/app/tree/main",
        "https://github.com/../app",
        "https://github.com//acme/app.git",
        "/srv/git/settings.git",
    ] {
        assert_eq!(workshop::github_https(remote), None, "{remote}");
    }
}

/// `github_https` trims the whitespace around the remote itself, where
/// `repo_of_url` and the settings remote of `industry github` do not.
#[test]
fn github_https_trims_a_padded_remote_today() {
    for remote in [
        " https://github.com/acme/app.git",
        "https://github.com/acme/app.git\n",
        "\tgit@github.com:acme/app.git \n",
    ] {
        assert_eq!(
            workshop::github_https(remote).as_deref(),
            Some("https://github.com/acme/app.git"),
            "{remote:?}"
        );
    }
}

#[test]
fn the_settings_origin_on_ssh_github_com_clones_over_https() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {} remote get-url origin",
            w.repo.display()
        )],
        0,
        "ssh://git@ssh.github.com:443/example-org/industry-settings.git\n",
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
}

#[test]
fn a_settings_origin_that_mimics_ssh_github_com_is_78() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {} remote get-url origin",
            w.repo.display()
        )],
        0,
        "https://ssh.github.com.evil.example/example-org/industry-settings.git\n",
    );
    assert!(matches!(run(&f, &w), Err(Stop::Settings(_))));
    assert!(f.ran().is_empty());
}

/// The clone's token is minted for the repository the setup reads back out
/// of the clone URL it made, whatever form the settings origin was in: the
/// code host here knows the settings repository alone.
#[test]
fn the_settings_token_is_minted_for_the_repository_of_each_origin_form() {
    for origin in [
        "https://github.com/example-org/industry-settings\n",
        "https://github.com/example-org/industry-settings/\n",
        "https://github.com/example-org/industry-settings.git/\n",
        "ssh://git@github.com/example-org/industry-settings\n",
        "ssh://git@ssh.github.com/example-org/industry-settings.git\n",
    ] {
        let w = full_world();
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        f.answer(
            &[&format!(
                "runuser -u industry -- git -C {} remote get-url origin",
                w.repo.display()
            )],
            0,
            origin,
        );
        run(&f, &w).unwrap_or_else(|e| panic!("{origin:?}: {e:?}"));
        assert_eq!(f.code().sent(), 1, "{origin:?}: one mint for the clone");
        let ran = f.ran();
        let clone = &ran[position(&ran, "industry-settings.git")];
        assert!(
            clone.contains(
                "https://github.com/example-org/industry-settings.git /var/lib/industry-workshop/settings"
            ),
            "{origin:?}: {clone}"
        );
    }
}

#[test]
fn the_unit_runs_serve_as_millwright() {
    let units = service_containers::workshop::workshop_units(
        "/var/lib/industry-workshop/settings",
        "http://192.0.2.1:8480",
    );
    let (_, serve) = units
        .iter()
        .find(|(n, _)| n == "industry-workshop.service")
        .unwrap();
    // The service starts as root and becomes millwright itself, before
    // anything else runs: it is the only reader of the sign-in folder.
    // systemd must not set the user, or serve would never be root and
    // could not read those files.
    assert!(!serve.contains("User="), "{serve}");
    assert!(
        serve.contains("\nEnvironment=HOME=/home/millwright USER=millwright LOGNAME=millwright\n"),
        "{serve}"
    );
    assert!(serve.contains("\nRestart=always\n"), "{serve}");
    assert!(
        serve.contains(
            "ExecStart=/usr/local/bin/industry-workshop serve --repo /var/lib/industry-workshop/settings \
             --state /var/lib/industry-workshop --secrets /var/lib/industry-workshop/secrets \
             --keys /var/lib/industry-workshop-keys --user millwright \
             --pi /usr/local/bin/pi --gate gate --relay http://127.0.0.1:47810\n"
        ),
        "{serve}"
    );
    // The filled --keys names the one folder the puts write into.
    assert!(
        serve.contains(&format!("--keys {} --user millwright", workshop::KEYS)),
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
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        if shell == "none" {
            f.answer(&["getent passwd industry-gate"], 2, "");
        } else {
            f.answer(
                &["getent passwd industry-gate"],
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
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        if groups == "fails" {
            f.answer(&["id -nG industry-gate"], 1, "");
        } else {
            f.answer(&["id -nG industry-gate"], 0, &format!("{groups}\n"));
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let apt = &ran[position(&ran, "apt-get install")];
    assert!(
        !apt.contains("nodejs") && !apt.contains(" npm"),
        "the distro's node is not the pinned one: {apt}"
    );
    let t = vendored();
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

    let bun = &ran[position(&ran, "install -m 0755 \"$d/bun\" /usr/local/bin/bun")];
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
    let t = vendored();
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
    let t = vendored();
    for arch in ["aarch64", "riscv64"] {
        assert!(t.node_tarball(arch).is_none(), "{arch}");
        assert!(t.bun_zip(arch).is_none(), "{arch}");
    }
}

#[test]
fn pi_rukas_follows_the_newest_release_of_its_line() {
    let t = following("release:0");
    assert!(t.rukas_needs_tags());
    assert_eq!(
        t.rukas_target(RUKAS_TAGS),
        Some((RUKAS_COMMIT.to_owned(), "release v0.15.50".to_owned()))
    );
    let line = |follow: &str, refs: &str| {
        toolchain::parse(&versions_following(follow)).map(|t| t.rukas_target(refs).map(|(c, _)| c))
    };
    assert_eq!(
        line("release", RUKAS_TAGS).unwrap().as_deref(),
        Some("5555555555555555555555555555555555555555")
    );
    assert_eq!(
        line("release:0.15", RUKAS_TAGS).unwrap().as_deref(),
        Some(RUKAS_COMMIT)
    );
    // A line takes the newest of its own, not of a newer line.
    assert_eq!(
        line("release:0.14", RUKAS_TAGS).unwrap().as_deref(),
        Some("2222222222222222222222222222222222222222")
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

/// A tehas release from v1.1.0 pins pi-rukas: its versions.env ends with
/// the commit its line resolved to when it was packed. A commit of tehas's
/// branch is no release and carries the line.
#[test]
fn the_release_pins_pi_rukas_by_commit() {
    if vendored_release() {
        assert!(
            matches!(vendored().rukas_follow, toolchain::Follow::Commit(_)),
            "a release pins pi-rukas"
        );
        let last = toolchain::VENDORED.trim_end().lines().last().unwrap();
        assert!(
            last.starts_with("PI_RUKAS_FOLLOW=commit:"),
            "the pin is the last line"
        );
    } else {
        // The branch names a minor line (0.15 at this writing), and
        // RUKAS_TAGS holds a release of it, so the runs below take one.
        let toolchain::Follow::Release(Some(line)) = vendored().rukas_follow else {
            panic!("a commit of tehas's branch follows a line");
        };
        assert!(
            line.contains('.'),
            "the branch follows a minor line: {line}"
        );
        assert_eq!(
            vendored().rukas_target(RUKAS_TAGS),
            Some((RUKAS_COMMIT.to_owned(), "release v0.15.50".to_owned())),
            "RUKAS_TAGS has a release of line {line}"
        );
    }
    let t = following(&format!("commit:{PIN}"));
    let pinned = PIN.to_owned();
    assert!(!t.rukas_needs_tags());
    // The tags are not read, whatever they say.
    for refs in ["", RUKAS_TAGS] {
        assert_eq!(
            t.rukas_target(refs),
            Some((pinned.clone(), "pinned".to_owned()))
        );
    }
}

/// The last `PI_RUKAS_FOLLOW` line wins, as tehas reads it: a release's pin
/// after a checkout's line is the pin.
#[test]
fn the_last_follow_line_wins() {
    let pinned = "6666666666666666666666666666666666666666";
    let both = |first: &str, last: &str| {
        let text = versions_following(first);
        toolchain::parse(&format!("{text}PI_RUKAS_FOLLOW={last}\n"))
            .unwrap()
            .rukas_follow
    };
    assert_eq!(
        both("release:0", &format!("commit:{pinned}")),
        toolchain::Follow::Commit(pinned.to_owned())
    );
    assert_eq!(
        both(&format!("commit:{pinned}"), "release:0"),
        toolchain::Follow::Release(Some("0".to_owned()))
    );
}

/// A pin that is not a full commit id as git prints it is refused, and the
/// verb stops as on any bad setting, with 78.
#[test]
fn a_bad_pinned_commit_is_refused() {
    let good = "188a7a75b20354ed1bf4d81d409bbed0de993b05";
    assert!(toolchain::parse(&versions_following(&format!("commit:{good}"))).is_ok());
    for refused in [
        "commit:".to_owned(),
        "commit".to_owned(),
        "commit:188a7a7".to_owned(),
        format!("commit:{good}0"),
        format!("commit:{}", &good[..39]),
        format!("commit:{}", good.to_ascii_uppercase()),
        format!("commit:{}g", &good[..39]),
        format!("commit: {good}"),
        format!("commit:{good}:"),
        format!("pinned:{good}"),
        good.to_owned(),
        "release:".to_owned(),
        "release:0.14.2".to_owned(),
        "branch:main".to_owned(),
    ] {
        let text = versions_following(&refused);
        let e = toolchain::parse(&text).unwrap_err();
        assert!(e.contains("PI_RUKAS_FOLLOW"), "{refused}: {e}");
        assert!(
            matches!(workshop::toolchain_of(&text), Err(Stop::Settings(_))),
            "{refused} is a bad setting"
        );
    }
}

/// A missing or misshapen value stops before anything is made.
#[test]
fn a_bad_versions_env_is_refused() {
    let env = versions_following(&format!("commit:{PIN}"));
    let env = env.as_str();
    assert!(toolchain::parse(env).is_ok());
    // Each from is anchored at a line's start: the comments name some keys.
    for (from, to) in [
        ("\nNODE_VERSION=", "\nNODE_VERSIONX="),
        ("\nNODE_SHA256=", "\nNODE_SHA256X="),
        ("\nBUN_VERSION=", "\nBUN_VERSIONX="),
        ("\nBUN_SHA256=", "\nBUN_SHA256X="),
        ("\nPI_VERSION=", "\nPI_VERSIONX="),
        ("\nPI_RUKAS_REPO=", "\nPI_RUKAS_REPOX="),
        ("\nPI_RUKAS_FOLLOW=", "\nPI_RUKAS_FOLLOWX="),
        ("\nPI_RUKAS_REPO=https://", "\nPI_RUKAS_REPO=http://"),
        ("\nNODE_VERSION=", "\nNODE_VERSION=v"),
        ("\nBUN_SHA256=", "\nBUN_SHA256=zz"),
        ("\nPI_RUKAS_FOLLOW=commit:", "\nPI_RUKAS_FOLLOW=commit:x"),
    ] {
        assert_eq!(env.matches(from).count(), 1, "{from}");
        let broken = env.replace(from, to);
        assert!(toolchain::parse(&broken).is_err(), "{from} -> {to}");
        assert!(
            matches!(workshop::toolchain_of(&broken), Err(Stop::Settings(_))),
            "{from} -> {to}"
        );
    }
}

/// A line, as a tehas checkout or a vendored 1.0.x release carries it: the
/// newest tag of the line is checked out, then installed.
#[test]
fn a_line_takes_its_newest_tag_then_installs() {
    let f = fake();
    fresh(&f);
    let (got, said) = rukas_run(&f, &following("release:0"));
    got.unwrap();
    assert!(
        said.contains(&format!("pi-rukas: release v0.15.50 ({RUKAS_COMMIT})")),
        "{said:#?}"
    );
    assert!(f.asked().iter().any(|l| l.starts_with(RUKAS_TAGS_ASK)));
    let ran = f.ran();
    let fetch = position(&ran, "fetch --quiet --tags --force origin");
    let checkout = position(&ran, &format!("checkout -q --detach {RUKAS_COMMIT}"));
    let install = position(&ran, "./install.sh");
    assert!(fetch < checkout && checkout < install, "{ran:#?}");
}

#[test]
fn no_answer_from_pi_rukas_stops_before_its_install() {
    let f = fake();
    fresh(&f);
    f.answer(&[RUKAS_TAGS_ASK], 128, "");
    let Err(Stop::Failed(e)) = rukas_run(&f, &following("release:0")).0 else {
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
    let met = |p: &str| workshop::bun_engine_met(p, "1.4.2", "release v0.15.50");
    met(RUKAS_PACKAGE).unwrap();
    met(r#"{"engines":{"bun":">= 1.4.2"}}"#).unwrap();
    met(r#"{"engines":{"node":">=20"}}"#).unwrap();
    met(r#"{"name":"x"}"#).unwrap();
    let t = vendored();
    workshop::bun_engine_met(RUKAS_PACKAGE, &t.bun, "release v0.15.50").unwrap();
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

/// The pinned commit's answer is the clone: a commit the fetch does not
/// bring fails the checkout, and nothing is installed.
#[test]
fn a_pinned_commit_upstream_lacks_stops_before_its_install() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let (commit, _) = vendored_rukas(&f);
    f.fail(&as_millwright("git -C /home/millwright/pi-rukas checkout"));
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the pinned commit was not there, and the run went on");
    };
    assert!(e.contains("move pi-rukas to the commit"), "{e}");
    assert_eq!(
        f.asked().iter().any(|l| l.contains("ls-remote")),
        vendored().rukas_needs_tags(),
        "only a line asks upstream for tags"
    );
    let ran = f.ran();
    position(&ran, &format!("checkout -q --detach {commit}"));
    assert!(
        !ran.iter().any(|l| l.contains("./install.sh")),
        "pi-rukas's installer ran: {ran:#?}"
    );
}

/// The same check of bun for a line as for a pin.
#[test]
fn a_bun_too_old_for_a_line_stops_before_its_install() {
    let f = fake();
    fresh(&f);
    f.seed(
        ON,
        "/home/millwright/pi-rukas/extension/package.json",
        r#"{"engines":{"bun":">=9.0.0"}}"#,
    );
    let Err(Stop::Failed(e)) = rukas_run(&f, &following("release:0")).0 else {
        panic!("a bun pi-rukas refuses is not installed against");
    };
    assert!(
        e.contains(">=9.0.0") && e.contains("release v0.15.50"),
        "{e}"
    );
    assert!(
        !f.ran().iter().any(|l| l.contains("./install.sh")),
        "pi-rukas's installer ran"
    );
}

#[test]
fn a_bun_too_old_for_pi_rukas_stops_before_its_install() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let (commit, how) = vendored_rukas(&f);
    f.seed(
        ON,
        "/home/millwright/pi-rukas/extension/package.json",
        r#"{"engines":{"bun":">=9.0.0"}}"#,
    );
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("a bun pi-rukas refuses is not installed against");
    };
    let t = vendored();
    assert!(e.contains(">=9.0.0") && e.contains(&t.bun), "{e}");
    assert!(e.contains(&format!("{how} ({commit})")), "{e}");
    let ran = f.ran();
    assert!(
        !ran.iter().any(|l| l.contains("./install.sh")),
        "pi-rukas's installer ran: {ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.contains("visudo")), "{ran:#?}");
}

/// Each program goes in as the port puts a program in place: beside the
/// one in use, then renamed over it, so a running program is never
/// written over. The adapter's own tests hold that to its lines.
#[test]
fn programs_are_put_in_place_before_the_restart() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let said = run(&f, &w).unwrap();
    let ran = f.ran();
    for p in workshop::PROGRAMS {
        let install = position(
            &ran,
            &format!(
                "install {}/{p} as workshop:/usr/local/bin/{p}",
                w.l.bin().display()
            ),
        );
        assert!(install < position(&ran, "systemctl restart industry-workshop.service"));
        let pushed = format!("push {p}");
        let placed = format!("put {p} in place");
        let at = |l: &str| said.iter().position(|s| s == l).unwrap();
        assert!(at(&pushed) < at(&placed), "{said:#?}");
    }
}

#[test]
fn the_skills_commit_goes_in_when_the_release_has_one() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(!ran.iter().any(|l| l.contains("push the skills commit")));
    assert!(!ran.iter().any(|l| l.contains("skills/COMMIT workshop:")));
    let clear = position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/COMMIT");

    std::fs::write(w.skills.join("COMMIT"), "abc\n").unwrap();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    // The millwright's, as the skills are: that user writes it.
    let from = w.skills.join("COMMIT").display().to_string();
    let push = position(
        &ran,
        &format!("push tree as millwright {from} workshop:/home/millwright/.pi/agent/skills/"),
    );
    assert_eq!(
        position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/COMMIT"),
        clear
    );
    assert!(clear < push);
}

const SKILLS_COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// A skill from another repository on the host, as `industry upgrade`
/// leaves it: its directory beside the release's and the record naming it,
/// which the container takes as a file. What main.rs would pass in is that
/// record read with settings' parser.
fn with_repo_skill(w: &World, name: &str) {
    std::fs::create_dir_all(w.skills.join(name)).unwrap();
    std::fs::write(w.skills.join(name).join("SKILL.md"), format!("# {name}\n")).unwrap();
    let record = format!("acme/skills {SKILLS_COMMIT} v1.0.0 {name}\n");
    std::fs::write(w.skills.join(settings::SKILL_REPOS_FILE), &record).unwrap();
    *w.installed.borrow_mut() = settings::installed_skill_repos(&record);
}

/// Where the container keeps them, root's and read only. The user's own
/// skills folder names each one's place there.
const REPO_SKILLS: &str = "/var/lib/industry-workshop-skills";

#[test]
fn a_skill_from_another_repository_goes_in_beside_the_releases() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let skills = "/home/millwright/.pi/agent/skills";
    let clear = position(&ran, &format!("clear {skills} deploy"));
    let push = position(&ran, &format!("skills/deploy workshop:{REPO_SKILLS}/"));
    let own = position(&ran, &format!("chown -R root:root {REPO_SKILLS}/deploy"));
    let read_only = position(&ran, &format!("chmod -R a-w {REPO_SKILLS}/deploy"));
    let named = position(
        &ran,
        &format!("ln -s -T -- {REPO_SKILLS}/deploy {skills}/deploy"),
    );
    assert!(clear < push && push < own && own < read_only && read_only < named);
    let record = position(&ran, &format!("skills/REPOS workshop:{skills}/"));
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let from = |s: &str| w.skills.join(s).display().to_string();
    let deploy = from("deploy");
    let pushes: Vec<&String> = ran.iter().filter(|l| l.contains(&deploy)).collect();
    assert_eq!(
        pushes,
        [&format!("push tree {deploy} workshop:{REPO_SKILLS}/")],
        "root's own, and never the user's"
    );
    position(
        &ran,
        &format!("install -d -m 0755 -o root -g root {REPO_SKILLS}"),
    );
    // The release's skills stay the millwright's, as they were.
    position(
        &ran,
        &format!(
            "push tree as millwright {} workshop:/home/millwright/.pi/agent/skills/",
            from("millwright")
        ),
    );
}

#[test]
fn without_skills_repositories_the_containers_record_is_cleared_and_none_pushed() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    position(&ran, "rm -f -- /home/millwright/.pi/agent/skills/REPOS");
    assert!(!ran.iter().any(|l| l.contains("skills/REPOS workshop:")));
}

#[test]
fn a_skill_a_repository_dropped_is_cleared_from_the_container() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.seed(
        ON,
        "/home/millwright/.pi/agent/skills/REPOS",
        &format!("acme/skills {SKILLS_COMMIT} v0.9.0 deploy gone millwright\n"),
    );
    run(&f, &w).unwrap();
    let ran = f.ran();
    position(&ran, "clear /home/millwright/.pi/agent/skills gone");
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
    let f = fake();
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
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, w);
        run(&f, w).unwrap();
        f.input_of("/var/lib/industry-workshop.applied")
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
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, w);
        run(&f, w).unwrap();
        f.input_of("/var/lib/industry-workshop.applied")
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

/// Root reads the files the workshop starts with from its own copy of the
/// settings, never from the checkout the industry user can change: a change
/// to the checkout after the load is not among them (#2357).
#[test]
fn the_files_the_workshop_starts_with_are_read_from_roots_copy() {
    let w = full_world();
    let applied = |f: &Fake| {
        f.input_of("/var/lib/industry-workshop.applied")
            .expect("the digest is written")
    };
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let as_loaded = applied(&f);
    let loaded = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
    assert_ne!(loaded.dir(), w.repo, "root loads from a copy");
    let toml = w.repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("# written in the checkout after the copy\n");
    std::fs::write(&toml, text).unwrap();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    create(&f, &w, &loaded, &mut |_| {}).unwrap();
    assert_eq!(
        applied(&f),
        as_loaded,
        "the checkout was read after the copy"
    );
}

#[test]
fn a_factory_file_that_cannot_be_read_stops_the_verb() {
    let w = full_world();
    let dir = w.repo.join("factories/acme-web");
    let got = settings::workshop_files(&w.repo, [("acme-web", dir.as_path())]).unwrap();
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
    let got = settings::workshop_files(&w.repo, [("acme-web", dir.as_path())]).unwrap();
    assert_eq!(got[3].0, "factories/acme-web/millwright.env (none)");
    std::fs::remove_file(dir.join("instance.env")).unwrap();
    let err = settings::workshop_files(&w.repo, [("acme-web", dir.as_path())]).unwrap_err();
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
    let f = fake();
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

#[test]
fn the_app_key_under_the_industrys_name_alone_starts_the_workshop() {
    let mut s = all_secrets();
    s[0].0 = "INDUSTRY_GITHUB_APP_KEY";
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let pem = f
        .input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
        .expect("the container's copy is handed the industry's name");
    assert_eq!(pem.trim_end(), APP_KEY.trim_end());
}

/// The names from before the workshop rename, and the per-role apps'
/// secrets, are read by nothing: a host that still holds one starts the
/// workshop, and neither its name nor its
/// value reaches any command line, environment or input.
#[test]
fn a_secret_under_an_old_name_is_handed_to_no_one() {
    let old = [
        ("INDUSTRY_FOREMAN_APP_KEY", "foreman-sentinel-6d1f"),
        ("INDUSTRY_CHAT_APP_KEY", "chat-sentinel-93ab"),
        ("INDUSTRY_WORKSHOP_APP_KEY", "workshop-key-sentinel-4c2e"),
        ("INDUSTRY_WORKSHOP_CLIENT_ID", "workshop-id-sentinel-81fa"),
        (
            "INDUSTRY_WORKSHOP_CLIENT_SECRET",
            "workshop-secret-sentinel-0b7d",
        ),
        (
            "INDUSTRY_GITHUB_APP_INSTALLATION",
            "installation-sentinel-5e90",
        ),
        ("INDUSTRY_CONCIERGE_APP_KEY", "concierge-sentinel-a6f3"),
        ("INDUSTRY_OAUTH_CLIENT_SECRET", "oauth-sentinel-27c4"),
        ("INDUSTRY_MILLWRIGHT_TOKEN", "millwright-sentinel-d3a1"),
    ];
    let mut s = all_secrets();
    s.extend(old.iter().map(|(k, v)| (*k, (*v).to_owned())));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let mut seen = f.every_line();
    for (line, text) in f.inputs() {
        seen.push(line);
        seen.push(text);
    }
    for (name, value) in old {
        for text in &seen {
            assert!(!text.contains(name), "{name}: {text}");
            assert!(!text.contains(value), "{name}'s value: {text}");
        }
    }
}

#[test]
fn the_container_gets_the_sign_in_under_the_apps_names() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    // Root's folder, not the secrets: serve reads these as root, before it
    // becomes millwright.
    let dir = workshop::KEYS;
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
}

#[test]
fn the_first_clone_reads_the_settings_with_its_own_gh_and_leaves_pis_alone() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    // The token is minted as the App for the settings repository alone,
    // to read its code only.
    assert_eq!(*f.reaches.borrow(), ["app"]);
    assert_eq!(f.code().sent(), 1, "one mint for the clone");
    assert_eq!(f.code().sent_by(&Actor::Ours(Scope::Files)), 1);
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
        clone.contains("with GH_CONFIG_DIR=/var/lib/industry-workshop/pull-gh:"),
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
        f.ran().contains(&as_millwright(
            "install -d -m 0700 -- /var/lib/industry-workshop/pull-gh"
        )),
        "the pull's directory is made"
    );
}

/// The app's ID is `[github] app_id` alone: without it the workshop is not
/// made, whatever 1.0's secret holds, and no copy of the secret is handed
/// to it.
#[test]
fn without_github_the_old_app_id_secret_makes_no_workshop() {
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
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let e = format!("{:?}", run(&f, &w).unwrap_err());
    assert!(e.contains("industry github setup"), "{e}");
    assert!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_ID")
            .is_none()
    );
}

#[test]
fn with_github_the_workshop_gets_no_old_app_id() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    assert!(
        f.input_of("/var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_ID")
            .is_none()
    );
}

/// A host whose machines cannot be reached: the run stops at the first
/// step on the container, in its words, and nothing is written there or
/// on the host's gate.
#[test]
fn a_workshop_that_cannot_be_reached_stops_at_its_first_step() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.port().unreachable();
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the run must stop");
    };
    assert!(e.starts_with("make the container workshop: "), "{e}");
    assert!(f.port().bodies().is_empty());
    assert!(
        !f.ran().iter().any(|l| l.contains("sudoers")),
        "{:#?}",
        f.ran()
    );
}

/// A container that has the mark of an earlier release alone has applied
/// nothing this release knows of: all is applied once more, and the old mark
/// is taken away by the user whose folder it is in. Last the new mark is
/// written, and after it that user's word where the old one stood. The run
/// after it changes nothing.
#[test]
fn a_container_with_the_mark_of_before_is_applied_once_more() {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let digest = first.input_of(APPLIED).unwrap();
    written_on_the_host(&first, &w);
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    again.seed(ON, APPLIED_BEFORE, &digest);
    run(&again, &w).unwrap();
    assert_eq!(again.input_of(APPLIED).unwrap(), digest);
    let ran = again.ran();
    let old = as_millwright(&format!("rm -f -- {APPLIED_BEFORE}"));
    let written = position(&ran, &format!("put workshop:{APPLIED} root:root 0600"));
    assert!(position(&ran, &old) < written, "{ran:#?}");
    let word = format!("put workshop:{APPLIED_BEFORE} millwright:millwright 0600");
    assert_eq!(again.input_of(&word).as_deref(), Some(MOVED));
    let last = [written, position(&ran, &word)];
    assert_eq!(last, [ran.len() - 2, ran.len() - 1], "{ran:#?}");
    let third = fake();
    host_answers(&third);
    fix_repo_answers(&third, &w);
    made(&third);
    applied_is(&third, &digest);
    run(&third, &w).unwrap();
    assert!(third.ran().is_empty(), "{:#?}", third.ran());
}

/// A run with the same settings over a container that a whole run left, and
/// in which `before` stands now where an earlier release keeps its mark.
/// What it said, and what it ran.
fn over_what_stands_before(before: Option<&str>) -> (Vec<String>, Vec<String>) {
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    written_on_the_host(&first, &w);
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    again.seed(ON, APPLIED, &first.input_of(APPLIED).unwrap());
    if let Some(text) = before {
        again.seed(ON, APPLIED_BEFORE, text);
    }
    (run(&again, &w).unwrap(), again.ran())
}

/// Everything is applied again, the programs and the last two marks too.
fn applies_everything((said, ran): (Vec<String>, Vec<String>)) {
    assert!(
        !said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let order = [
        format!("rm -f -- {APPLIED}"),
        "as workshop:/usr/local/bin/industry-workshop".to_owned(),
        "systemctl restart industry-workshop.service".to_owned(),
        format!("put workshop:{APPLIED} "),
        format!("put workshop:{APPLIED_BEFORE} "),
    ];
    let at = order.map(|step| position(&ran, &step));
    assert!(at.is_sorted(), "{at:?}: {ran:#?}");
}

/// An earlier release ends its run with its own digest at the one place it
/// knows, and leaves the mark of this one as it is.
#[test]
fn after_a_whole_run_of_an_earlier_release_everything_is_applied() {
    applies_everything(over_what_stands_before(Some(&format!(
        "{}\n",
        "ab".repeat(32)
    ))));
}

/// An earlier release takes its mark away before its first file, so one that
/// was cut leaves nothing there. The same stands where a run of this release
/// was cut between its last two writes.
#[test]
fn after_a_cut_run_of_an_earlier_release_everything_is_applied() {
    applies_everything(over_what_stands_before(None));
}

/// The word of the last run alone makes its mark count, and a container that
/// does not say whether it stands stops the run before it writes anything.
#[test]
fn the_mark_counts_while_the_word_stands() {
    let (said, ran) = over_what_stands_before(Some(MOVED));
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(ran.is_empty(), "{ran:#?}");
    let w = full_world();
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    made(&f);
    applied_is(&f, "of before");
    f.answer(&["sh -c", APPLIED_BEFORE], 1, "");
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the run went on");
    };
    assert!(e.contains(APPLIED_BEFORE), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

/// Another release that keeps its mark at the same two places has a digest of
/// its own: what it wrote is no more taken as applied than what an older one
/// wrote.
#[test]
fn after_a_run_of_a_release_with_the_same_marks_everything_is_applied() {
    let w = full_world();
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    made(&f);
    applied_is(&f, &format!("{}\n", "cd".repeat(32)));
    applies_everything((run(&f, &w).unwrap(), f.ran()));
}

/// Files of a user are written as that user: asked of every step of a create
/// with a skill from another repository, the first time and over what stands
/// in the container.
#[test]
fn files_of_a_user_are_written_as_that_user() {
    let w = full_world();
    with_repo_skill(&w, "deploy");
    std::fs::write(w.skills.join("COMMIT"), "abc\n").unwrap();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    written_on_the_host(&first, &w);
    let lines = first.guest_lines();
    let mut owned = provision::users_folders(&lines);
    owned.sort();
    assert_eq!(
        owned,
        [workshop::HOME, workshop::STATE, workshop::RELAY_HOME],
        "the folders that root makes for a user"
    );
    // Every file is written again.
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, &w);
    made(&again);
    applied_is(&again, "of before");
    again.seed(
        ON,
        "/home/millwright/.pi/agent/skills/REPOS",
        &format!("acme/skills {SKILLS_COMMIT} v0.9.0 deploy gone\n"),
    );
    run(&again, &w).unwrap();
    assert!(again.input_of(APPLIED).is_some(), "the run wrote nothing");
    for (what, lines) in [("made", lines), ("again", again.guest_lines())] {
        let clear = provision::create::CLEAR_SH;
        let roots = provision::roots_in(&lines, &owned, &[clear]);
        assert!(roots.is_empty(), "{what}: {roots:#?}");
    }
}
