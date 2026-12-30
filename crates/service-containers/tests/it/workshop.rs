//! `industry workshop create` against a fake runner, as `tests/it/create.rs` runs
//! `factory create`: which commands it runs, in what order, what a second
//! run leaves alone, and that no secret is on a command line.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common::Fake;
use crate::common::fake::APPLIED_BEFORE;

use base64::Engine;
use provision::layout::Layout;
use provision::{BootStep, Fault, Op, Presence, Refusal, Said, Service, Target, Times, times_out};
use service_containers::toolchain;
use service_containers::workshop::{self, AGENT_USER, PROGRAM, PROGRAM_USER, Stop, USERS_APART_SH};

const APP_KEY: &str = include_str!("../../fixtures/test-app-key.pem");
const GATEWAY_KEY: &str = "gwkey0123456789abcdefghijklmnopqrstuvwxyz";
const MCP_KEY: &str = "mcpkey-acme-web-0123456789abcdef";
const GATE_PUBLIC: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGatePublicKeyOfTheChat industry-workshop-gate";
/// pi-rukas's extension/package.json at the pinned release, as far as the
/// engines go.
const RUKAS_PACKAGE: &str =
    r#"{"name":"@trail-openers/pi-rukas","engines":{"bun":">=1.2.20","npm":">=11.10.0"}}"#;
/// The commit of the newest pi-rukas release of line 0 in [`RUKAS_TAGS`].
const RUKAS_COMMIT: &str = "1111111111111111111111111111111111111111";
/// The commit of the newest pi-rukas release of line 1.0 in
/// [`RUKAS_TAGS`], the line the vendored pin follows at this writing.
const RUKAS_COMMIT_1_0: &str = "5555555555555555555555555555555555555555";
/// pi-rukas's `git ls-remote --tags`: the newest of line 0, and of line
/// 0.15, is v0.15.50, an annotated tag. Line 1.0, which the vendored pin
/// follows, ends at v1.0.0. Line 0.14 stops at v0.14.9, and no release
/// candidate of line 0.16 is taken.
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
/// v2 branch `release:1.0`.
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

/// A host of the example's shape: no container yet, its answers each test
/// completes.
pub(crate) fn fake() -> Fake {
    Fake::new(None)
}

const ON: Service = Service::Workshop;

/// The workshop's container as a first run leaves it: running, on its own
/// isolated device, held to its address.
pub(crate) fn made(f: &Fake) {
    let held = provision::Nic {
        ipv4: Some([192, 0, 2, 9].into()),
        ipv4_filtered: true,
        ..provision::create::ISOLATED
    };
    f.made(ON, held);
}

/// A container that is there and runs is shown how the factories are read, as an
/// earlier run of `w` left it.
pub(crate) fn as_it_was_left(f: &Fake, w: &World) {
    let on = Target::Service(ON);
    if f.port().presence(&on) == Presence::Running {
        let from = provision::HostPath::new(&w.l.read_records()).unwrap();
        let at = provision::GuestPath::new(service_containers::READ_SHOWN).unwrap();
        f.port().with_shown(&on, from, at);
    }
}

/// The digest the container says it has applied, as a whole run leaves it.
pub(crate) fn applied_is(f: &Fake, digest: &str) {
    f.seed(ON, APPLIED, digest);
    f.seed(ON, APPLIED_BEFORE, MOVED);
}

use testing::copy_tree as copy;

fn write_mode(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A host under a directory of its own: the example settings with a
/// `[workshop]`, the programs, the skills, its host key and industry's secrets.
pub(crate) struct World {
    root: testing::TestDir,
    pub(crate) l: Layout,
    pub(crate) repo: PathBuf,
    pub(crate) secrets: PathBuf,
    pub(crate) skills: PathBuf,
    /// The skills repositories main.rs would pass in, read from the host's
    /// record; none until [`with_repo_skill`] puts one there.
    pub(crate) installed: std::cell::RefCell<Vec<settings::InstalledSkillRepo>>,
    /// Whether the run is asked for a new key pair of the gate.
    new_gate_key: std::cell::Cell<bool>,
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
    let programs = service_containers::workshop::PROGRAMS;
    for p in programs.into_iter().chain([PROGRAM]) {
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
        new_gate_key: std::cell::Cell::new(false),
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
    ]
}

pub(crate) fn full_world() -> World {
    let s = all_secrets();
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    world(true, &pairs)
}

/// What a container made from scratch answers: nothing is there yet.
pub(crate) fn fresh(f: &Fake) {
    f.answer(&["exec workshop"], 1, "");
    f.answer(&["sh -c test"], 1, "");
    f.answer(&["test -d"], 1, "");
    f.answer(&["grep -qxF"], 1, "");
    f.answer(
        &["runuser -u industry -- git -C", "rev-parse HEAD"],
        0,
        "aaaa\n",
    );
    f.answer_after(&clone_in_place(), &[&checkout_head()], "aaaa\n");
    f.answer(&["for f; do if [ -e"], 0, "");
    f.answer(&["for d; do if [ -d"], 0, "");
    f.answer(&["exec workshop: hostname -I"], 0, "192.0.2.9 \n");
    host_answers(f);
}

/// What the host and the container answer on every run.
pub(crate) fn host_answers(f: &Fake) {
    f.answer(
        &["getent passwd industry-gate"],
        0,
        "industry-gate:x:997:997::/var/lib/industry-gate:/bin/sh\n",
    );
    f.answer(&["id -nG industry-gate"], 0, "industry-gate\n");
    f.answer(
        &["exec workshop: getent passwd workshop-agent"],
        0,
        "workshop-agent:x:991:991::/var/lib/industry-workshop-agent/home:/usr/sbin/nologin\n",
    );
    let mut all = "root:x:0:0:root:/root:/bin/bash\n\
                   workshop-agent:x:991:991::/nonexistent:/usr/sbin/nologin\n"
        .to_owned();
    for (id, uid) in [("96de3724", 3001), ("e3ac557f", 3002)] {
        let row = format!(
            "mill-{id}:x:{uid}:{uid}::/var/lib/industry-mills/{id}/home:/usr/sbin/nologin\n"
        );
        f.answer(&[&format!("getent passwd mill-{id}")], 0, &row);
        all.push_str(&row);
    }
    f.answer(&["getent passwd"], 0, &all);
    f.answer(
        &["exec workshop: getent ahostsv4"],
        0,
        "192.0.2.1       STREAM x\n192.0.2.1       DGRAM\n",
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

pub(crate) fn fix_repo_answers(f: &Fake, w: &World) {
    let r = w.repo.display().to_string();
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {r} rev-parse --show-prefix"
        )],
        0,
        "\n",
    );
    origin_is(f, w, "git@github.com:acme/settings.git");
}

/// The address the host's settings checkout was cloned from.
fn origin_is(f: &Fake, w: &World, origin: &str) {
    let r = w.repo.display();
    f.answer(
        &[&format!(
            "runuser -u industry -- git -C {r} remote get-url origin"
        )],
        0,
        &format!("{origin}\n"),
    );
}

/// The commits of the host's settings checkout and of the container's.
fn heads_are(f: &Fake, w: &World, host: &str, container: &str) {
    let r = w.repo.display();
    f.answer(
        &[&format!("runuser -u industry -- git -C {r} rev-parse HEAD")],
        0,
        &format!("{host}\n"),
    );
    f.answer(&[&checkout_head()], 0, &format!("{container}\n"));
}

/// The question which commit the container's checkout is at.
fn checkout_head() -> String {
    as_millwright(&format!("git -C {CHECKOUT} rev-parse HEAD"))
}

/// The last step of a clone, which makes it the checkout.
fn clone_in_place() -> String {
    format!("mv -T -- {CHECKOUT}.new {CHECKOUT}")
}

/// The container's checkout of the settings.
const CHECKOUT: &str = "/var/lib/industry-workshop/settings";
/// How git runs there when it is given the settings' token.
const WITH_HELPER: &str = "exec workshop as millwright in /home/millwright \
     with HOME=/home/millwright with USER=millwright \
     with TEHAS_CREDENTIAL_DIR=/var/lib/industry-workshop/pull-adapter \
     with GIT_TERMINAL_PROMPT=0: git -c credential.helper= \
     -c credential.helper=!/usr/local/bin/tehas-git-credential https://github.com";
/// The start of the token the fake world mints for the settings' files.
const FILES_TOKEN: &str = "fake-files-acme/settings-";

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
    let alone = workshop::alone(&w.l, "workshop create")?;
    let read = || provision::create::tokens(&w.secrets, &w.repo, settings::MILLWRIGHT);
    let host = workshop::FromHost {
        l: &w.l,
        loaded: s,
        repo: &w.repo,
        keys: workshop::Keys::under(&alone, &read),
        skills,
        new_gate_key: w.new_gate_key.get(),
    };
    as_it_was_left(f, w);
    workshop::create(f, &host, say)
}

pub(crate) fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    let s = provision::layout::load_settings(&w.l, &w.repo);
    let s = match s {
        Ok(s) => s,
        Err(p) => panic!("{p}"),
    };
    create(f, w, &s, &mut |l: &str| said.push(l.to_owned())).map(|()| said)
}

/// The run made and changed nothing. It asked, once, whether the users are apart, which writes nothing.
fn changed_nothing(ran: &[String]) {
    let asks = format!(
        "exec workshop: sh -c {USERS_APART_SH} apart {PROGRAM_USER} {AGENT_USER} millwright"
    );
    assert_eq!(ran, [asks], "a run made or changed");
}

pub(crate) fn position(lines: &[String], contains: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(contains))
        .unwrap_or_else(|| panic!("no line with {contains:?} in {lines:#?}"))
}

/// The settings pull's own folder and the word its unit is called with.
const PULL: &str = "pull-adapter";

/// The words of [`settings::bridge::CALLER_WORD`] in these laws: the file
/// Caddy reads it from, and the workshop's.
pub(crate) const CADDYS: &str = "etc/caddy/industry-workshop.word";
pub(crate) const WORKSHOPS: &str = "/var/lib/industry-workshop/secrets/x-industry-caller-word";
const WORKSHOPS_PUT: &str =
    "put workshop:/var/lib/industry-workshop/secrets/x-industry-caller-word";

/// A host with names and a Caddyfile of an older release, and its machines.
pub(crate) fn older_names() -> (World, Fake) {
    let w = full_world();
    let answers = provision::layout::Answers {
        settings_url: "git@github.com:acme/settings.git".to_owned(),
        settings_dir: None,
        names: Some("tehas".to_owned()),
    };
    provision::layout::save(&w.l, &answers).unwrap();
    std::fs::create_dir_all(w.l.root.join("etc/caddy")).unwrap();
    let caddy = w.l.root.join("etc/caddy/Caddyfile");
    std::fs::write(caddy, "# of an older release\n").unwrap();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    vendored_rukas(&f);
    (w, f)
}

/// The word in a line of Caddy's file.
fn word_in(text: &str) -> &str {
    let word = text.strip_prefix(NEVER_LOGGED).expect("the word is new");
    let word = word.strip_prefix("header_up x-industry-caller-word ");
    word.expect("the header's line").trim_end()
}

/// An upgrade runs this same create, so its host needs no init for it. Caddy
/// sends the word before the workshop asks for it, and no line says it.
#[test]
fn create_writes_an_older_caddyfile_again() {
    let (w, f) = older_names();
    // Not a word as industry writes it, so a new one is made.
    let odd = "header_up x-industry-caller-word 5ecre7 {\n";
    std::fs::write(w.l.root.join(CADDYS), odd).unwrap();
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let text = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    let told = format!(
        "header_up {} {{remote_host}}",
        settings::bridge::CALLER_HEADER
    );
    assert!(text.contains(&told), "{text}");
    let ran = f.ran();
    let put = position(&ran, CADDYS);
    assert!(ran[put].contains(" root:caddy 0640 "), "{}", ran[put]);
    let order = [
        put,
        position(&ran, "systemctl restart caddy"),
        position(&ran, WORKSHOPS_PUT),
        position(&ran, "systemctl restart industry-workshop.service"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    assert!(ran[order[2]].ends_with("millwright:millwright 0600"));
    let line = f.input_of(CADDYS).unwrap();
    let word = word_in(&line);
    assert_eq!(word.len(), 64);
    assert_eq!(f.input_of(WORKSHOPS_PUT).unwrap().trim_end(), word);
    for out in [&said, &ran, &f.asked()] {
        assert!(out.iter().all(|l| !l.contains(word)));
    }
    assert!(
        !text.contains(word),
        "the Caddyfile, which everyone may read"
    );
}

/// Both keep a word that no Caddy ever sent without the log that leaves it out,
/// as its file says. Any other is made new, by the upgrade's own create, and the
/// old one stands nowhere after it: one of a release before, one that is not
/// what the workshop goes by, one that somebody wrote, and one whose file is
/// gone.
#[test]
fn a_word_that_a_log_may_have_is_made_new() {
    let older = |word: &str| format!("header_up x-industry-caller-word {word}\n");
    for (caddys, gets) in [
        (Some(line_of(KEPT)), Some(KEPT)),
        (Some(line_of(OTHER)), Some(OTHER)),
        (Some(older(KEPT)), None),
        (Some(older(OTHER)), None),
        (Some(older("5ecre7 {")), None),
        (Some(line_of("5ecre7 {")), None),
        (None, None),
    ] {
        let (w, f) = older_names();
        let caddy = w.l.root.join("etc/caddy/Caddyfile");
        std::fs::write(caddy, "import industry-workshop.word\n").unwrap();
        if let Some(text) = &caddys {
            std::fs::write(w.l.root.join(CADDYS), text).unwrap();
        }
        f.made(ON, provision::create::ISOLATED);
        f.seed(ON, WORKSHOPS, &format!("{KEPT}\n"));
        let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
        let file = f.input_of(CADDYS).or_else(|| caddys.clone()).unwrap();
        let word = word_in(&file);
        let given = f.input_of(WORKSHOPS_PUT);
        let given = given.as_deref().map_or(KEPT, str::trim_end);
        assert_eq!(given, word, "{caddys:?}");
        match gets {
            Some(gets) => assert_eq!(word, gets, "{caddys:?}"),
            None => assert!(word.len() == 64 && ![KEPT, OTHER].contains(&word), "{word}"),
        }
        let ran = f.ran();
        for out in [&said, &ran, &f.asked()] {
            assert!(out.iter().all(|l| !l.contains(word) && !l.contains(KEPT)));
        }
    }
}

/// Caddy may start between two writes of a run. So the file whose log leaves
/// the word out comes before a new word, and the word's file before a file that
/// first sends it, as Caddy does not start without it.
#[test]
fn the_log_comes_before_a_new_word_and_a_first_word_before_its_line() {
    for (names, word) in [
        ("import industry-workshop.word\n", Some(KEPT)),
        ("# of an older release\n", None),
    ] {
        let (w, f) = with_words(None, word);
        let caddy = w.l.root.join("etc/caddy/Caddyfile");
        std::fs::write(&caddy, names).unwrap();
        if let Some(word) = word {
            let older = format!("header_up x-industry-caller-word {word}\n");
            std::fs::write(w.l.root.join(CADDYS), older).unwrap();
        }
        f.made(ON, provision::create::ISOLATED);
        f.fail(CADDYS);
        run(&f, &w).unwrap_err();
        let names = std::fs::read_to_string(caddy).unwrap();
        let logs_none = has_all_of_now(&names);
        assert_eq!(logs_none, word.is_some(), "{names}");
        assert!(!f.ran().iter().any(|l| l.contains("restart caddy")));
    }
}

/// The word's file goes into Caddy's folder. Where that is not there the run
/// makes it first, open to Caddy, and Caddy's own file only after the word.
#[test]
fn a_first_word_finds_caddys_folder() {
    let (w, f) = with_words(None, None);
    let etc = w.l.root.join("etc/caddy");
    std::fs::remove_dir_all(&etc).unwrap();
    f.fail(CADDYS);
    run(&f, &w).unwrap_err();
    position(&f.ran(), CADDYS);
    let folder = std::fs::metadata(&etc).expect("no folder for the word");
    assert_eq!(folder.permissions().mode() & 0o777, 0o755);
    assert!(
        !etc.join("Caddyfile").exists(),
        "Caddy's file has no word yet"
    );
}

/// Where the word's file is lost and the workshop still has the word, the run
/// that puts it back starts Caddy too, though the Caddyfile and the word are
/// those it started with. The next run starts nothing.
#[test]
fn a_lost_word_comes_back_and_caddy_starts_in_the_same_run() {
    let (w, f) = with_words(Some(KEPT), Some(KEPT));
    f.made(ON, provision::create::ISOLATED);
    apply(&f, &w).unwrap();
    let record = std::fs::read_to_string(w.l.caddy_started()).unwrap();
    std::fs::remove_file(w.l.root.join(CADDYS)).unwrap();
    for lost in [true, false] {
        let f = fake();
        f.made(ON, provision::create::ISOLATED);
        f.seed(ON, WORKSHOPS, &format!("{KEPT}\n"));
        assert_eq!(apply(&f, &w).unwrap(), lost, "lost: {lost}");
        let back = f.input_of(CADDYS);
        assert_eq!(back.is_some(), lost, "lost: {lost}: the word's file");
        let starts = f.ran().iter().any(|l| l == "systemctl restart caddy");
        assert_eq!(starts, lost, "lost: {lost}: Caddy's start");
        if let Some(line) = back {
            assert!(line.ends_with(&format!(" {KEPT}\n")), "another word");
            std::fs::write(w.l.root.join(CADDYS), line).unwrap();
        }
        let now = std::fs::read_to_string(w.l.caddy_started()).unwrap();
        assert_eq!(now, record, "lost: {lost}: the record of the start");
    }
}

/// A Caddyfile that is not there is whole and open to Caddy from the first
/// moment, under a strict umask too: so it is where the run ends right after
/// it, at the word.
#[test]
fn a_missing_caddyfile_is_whole_and_open_where_the_run_ends_after_it() {
    let name = "workshop::a_missing_caddyfile_is_whole_and_open_where_the_run_ends_after_it";
    if !testing::under_umask("077", name) {
        return;
    }
    let (w, f) = with_words(None, None);
    let older = format!("header_up x-industry-caller-word {KEPT}\n");
    std::fs::write(w.l.root.join(CADDYS), older).unwrap();
    let caddyfile = w.l.root.join("etc/caddy/Caddyfile");
    std::fs::remove_file(&caddyfile).unwrap();
    f.fail(CADDYS);
    run(&f, &w).unwrap_err();
    position(&f.ran(), CADDYS);
    let cut = std::fs::read_to_string(&caddyfile).expect("no Caddyfile before the word");
    let mode = std::fs::metadata(&caddyfile).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        format!("{mode:o}"),
        "644",
        "the mode before anything opens it"
    );
    assert!(cut.contains("import industry-workshop.word"), "{cut}");
    assert!(cut.ends_with("\n}\n"), "the file has no end: {cut}");
}

/// A run that gives the workshop no word, such as the init of an upgrade,
/// leaves the word of a release before as it is. Its file still says that it is
/// to be made new, though Caddy's log leaves it out from here on, and `doctor`
/// says so too. The create after it makes it.
#[test]
fn an_init_between_does_not_hide_a_word_that_is_to_be_made_new() {
    let (w, f) = with_words(None, None);
    let older = format!("header_up x-industry-caller-word {KEPT}\n");
    std::fs::write(w.l.root.join(CADDYS), &older).unwrap();
    f.made(ON, provision::create::ISOLATED);
    f.seed(ON, WORKSHOPS, &format!("{KEPT}\n"));
    apply(&f, &w).unwrap();
    assert_eq!(f.input_of(CADDYS), None);
    let names = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    assert!(has_all_of_now(&names), "{names}");
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
    let said = service_containers::names::word_off(&f, &w.l, &s.settings).unwrap();
    assert!(said.contains("is to be made new"), "{said}");

    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let file = f.input_of(CADDYS).unwrap();
    let word = word_in(&file);
    assert_ne!(word, KEPT);
    assert_eq!(f.input_of(WORKSHOPS_PUT).unwrap().trim_end(), word);
}

/// A host that ran this release already: its Caddyfile sends a word. With
/// `word` in Caddy's file and `theirs` in the workshop's.
pub(crate) fn with_words(word: Option<&str>, theirs: Option<&str>) -> (World, Fake) {
    let (w, f) = older_names();
    let caddy = w.l.root.join("etc/caddy/Caddyfile");
    std::fs::write(caddy, "import industry-workshop.word\n").unwrap();
    if let Some(word) = word {
        std::fs::write(w.l.root.join(CADDYS), line_of(word)).unwrap();
    }
    if let Some(theirs) = theirs {
        f.seed(ON, WORKSHOPS, &format!("{theirs}\n"));
    }
    (w, f)
}

/// Caddy's file with `word`.
pub(crate) fn line_of(word: &str) -> String {
    format!("{NEVER_LOGGED}header_up x-industry-caller-word {word}\n")
}

/// What Caddy's file begins with where no log ever had its word.
pub(crate) const NEVER_LOGGED: &str = "# Caddy's log leaves this word out.\n";

/// The lines by which Caddy's log leaves out every header and the address
/// behind the host.
pub(crate) const LEFT_OUT: [&str; 5] = [
    "request>headers delete",
    "request>uri delete",
    "uri delete",
    "headers delete",
    "resp_headers delete",
];

/// The line that leaves out the word and no other header.
pub(crate) const WORD_LEFT_OUT: &str = "request>headers>X-Industry-Caller-Word delete";

/// Whether Caddy's file `text` has all that this release writes for [`LEFT_OUT`].
pub(crate) fn has_all_of_now(text: &str) -> bool {
    LEFT_OUT
        .iter()
        .all(|line| text.lines().any(|l| l.trim() == *line))
}

/// Caddy's file `names` with a log that leaves out the word alone.
pub(crate) fn the_word_alone(names: &str) -> String {
    let fields = LEFT_OUT.join("\n                ");
    assert!(names.contains(&fields), "{names}");
    names.replacen(&fields, WORD_LEFT_OUT, 1)
}

/// The names written as `init` writes them, which gives the workshop nothing.
pub(crate) fn apply(f: &Fake, w: &World) -> Result<bool, String> {
    let sites = settings::view::Sites {
        chat: Some(settings::view::WorkshopNames {
            port: 8490,
            factories: vec!["acme-web".into()],
            host_sites: false,
        }),
        ..settings::view::Sites::default()
    };
    let bridge = (std::net::Ipv4Addr::new(192, 0, 2, 1), 24);
    service_containers::names::apply(f, &w.l, "tehas", bridge, &sites, &mut |_| {})
}

/// A host whose Caddy's log leaves out the word and nothing else gets the log
/// that leaves out all, from an `init` and from a `create`. Its word is one that
/// no log had, so both keep it and the workshop goes on with it.
#[test]
fn a_log_that_leaves_out_the_word_alone_is_written_again_and_the_word_stays() {
    for creates in [false, true] {
        let (w, f) = with_words(Some(KEPT), Some(KEPT));
        f.made(ON, provision::create::ISOLATED);
        apply(&f, &w).unwrap();
        let caddy = w.l.root.join("etc/caddy/Caddyfile");
        let whole = std::fs::read_to_string(&caddy).unwrap();
        std::fs::write(&caddy, the_word_alone(&whole)).unwrap();

        match creates {
            false => assert_eq!(apply(&f, &w), Ok(true)),
            true => drop(run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"))),
        }
        let names = std::fs::read_to_string(&caddy).unwrap();
        assert!(has_all_of_now(&names), "create {creates}: {names}");
        assert!(!names.contains(WORD_LEFT_OUT), "create {creates}: {names}");
        assert_eq!(f.input_of(CADDYS), None, "create {creates}: a new word");
        let given = f.input_of(WORKSHOPS_PUT);
        let given = given.as_deref().map_or(KEPT, str::trim_end);
        assert_eq!(given, KEPT, "create {creates}");
        let word = std::fs::read_to_string(w.l.root.join(CADDYS)).unwrap();
        assert_eq!(word, line_of(KEPT), "create {creates}");
    }
}

/// A way back to a release whose Caddy logs the word, and this release again.
/// The earlier one keeps the word and writes its file and Caddy's its own way,
/// without the line and without the log: the word is made new by the next
/// `create`, as a log may have it, and by none after that.
#[test]
fn a_word_is_made_new_again_after_a_way_back() {
    let (w, f) = older_names();
    f.made(ON, provision::create::ISOLATED);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let first = f.input_of(CADDYS).unwrap();
    let first = word_in(&first).to_owned();

    let caddy = w.l.root.join("etc/caddy/Caddyfile");
    let names = std::fs::read_to_string(&caddy).unwrap();
    let log = names.find("    log {\n").unwrap();
    let end = log + names[log..].find("\n}\n").unwrap() + 1;
    let names = format!("{}{}", &names[..log], &names[end..]);
    assert!(!names.contains(LEFT_OUT[0]), "{names}");
    std::fs::write(&caddy, names).unwrap();
    let theirs = format!("header_up x-industry-caller-word {first}\n");
    std::fs::write(w.l.root.join(CADDYS), theirs).unwrap();

    let again = |has: &str| {
        let f = fake();
        host_answers(&f);
        fix_repo_answers(&f, &w);
        made(&f);
        f.made(ON, provision::create::ISOLATED);
        f.seed(ON, WORKSHOPS, &format!("{has}\n"));
        run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
        the_two_agree(&f, [Some(has); 2], [Some(has); 2]);
        f.input_of(CADDYS)
    };
    let second = again(&first).expect("a new word");
    let second = word_in(&second);
    assert_ne!(second, first);
    assert_eq!(again(second), None, "and that one is kept");
}

/// The same host at its next run, with nothing else to do: `f` applied all.
fn next_run(w: &World, f: &Fake, theirs: Option<&str>) -> Vec<String> {
    let applied = f.input_of("/var/lib/industry-workshop.applied").unwrap();
    written_on_the_host(f, w);
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, w);
    made(&again);
    applied_is(&again, &applied);
    if let Some(theirs) = theirs {
        again.seed(ON, WORKSHOPS, &format!("{theirs}\n"));
    }
    run(&again, w).unwrap_or_else(|e| panic!("{e:?}"));
    the_two_agree(&again, [Some(KEPT); 2], [Some(KEPT), theirs]);
    again.ran()
}

/// The word these hosts keep, and another.
pub(crate) const KEPT: &str = "abababababababababababababababababababababababababababababababab";
pub(crate) const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

/// Walks a run's steps. `caddy` is the word Caddy sends before it and the one
/// in its file, and
/// `workshop` the one the program asks for and the one in its file. At every
/// step the workshop asks for the word that Caddy sends, or for none, and at
/// the end the two have one. A start of a container that runs changes nothing.
fn the_two_agree(f: &Fake, caddy: [Option<&str>; 2], workshop: [Option<&str>; 2]) {
    let [mut sends, mut sent_file] = caddy.map(|w| w.map(str::to_owned));
    let [mut asks, mut asked_file] = workshop.map(|w| w.map(str::to_owned));
    let last = |text: String| text.split_whitespace().last().map(str::to_owned);
    for line in f.ran() {
        if line.contains(CADDYS) {
            sent_file = f.input_of(CADDYS).and_then(last);
        }
        if line.contains(&format!("rm -f -- {WORKSHOPS}")) {
            asked_file = None;
        }
        if line.contains(WORKSHOPS_PUT) {
            asked_file = f.input_of(WORKSHOPS_PUT).and_then(last);
        }
        if line.contains("systemctl restart caddy") {
            sends.clone_from(&sent_file);
        }
        if (line == "start workshop" && asks.is_none())
            || line.contains("systemctl restart industry-workshop.service")
        {
            asks.clone_from(&asked_file);
        }
        assert!(asks.is_none() || asks == sends, "after {line}");
    }
    assert!(asks.is_some() && asks == sends, "at the end");
}

/// A first word, one that is put back and a new one never leave the workshop
/// asking for another than Caddy sends: everyone would count as one address
/// then.
#[test]
fn at_every_step_the_workshop_asks_for_what_caddy_sends() {
    // The first word, for a workshop of an older release.
    let (w, f) = older_names();
    f.made(ON, provision::create::ISOLATED);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    the_two_agree(&f, [None; 2], [None; 2]);

    // What Caddy's file holds, whether the container runs, and what the
    // workshop's holds. Both programs still go by the kept word.
    for (caddys, runs, theirs) in [
        (None, true, Some(KEPT)),
        (Some(OTHER), true, Some(KEPT)),
        (Some(KEPT), true, None),
        (None, true, None),
        (None, false, Some(KEPT)),
        (Some(OTHER), false, Some(KEPT)),
        (Some(KEPT), false, None),
        (None, false, None),
    ] {
        let (w, f) = with_words(caddys, theirs);
        if runs {
            f.made(ON, provision::create::ISOLATED);
        } else {
            f.there(ON, Presence::Stopped);
        }
        run(&f, &w).unwrap_or_else(|e| panic!("{caddys:?} {runs} {theirs:?}: {e:?}"));
        the_two_agree(&f, [Some(KEPT), caddys], [runs.then_some(KEPT), theirs]);
    }
}

/// With nothing else to do: where the workshop's file is lost it is given the
/// word again, though the record says all is applied. Then a run changes
/// nothing.
/// With the program in the people's address the run also asks, each time, whether
/// the users are apart, which writes nothing: that one line and no other.
#[test]
fn a_file_that_is_lost_is_put_back_and_then_nothing_changes() {
    let (w, f) = with_words(Some(KEPT), Some(KEPT));
    f.made(ON, provision::create::ISOLATED);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));

    let ran = next_run(&w, &f, None);
    position(&ran, WORKSHOPS_PUT);
    let ran = next_run(&w, &f, Some(KEPT));
    changed_nothing(&ran);
}

/// A workshop that cannot say its word stops the run before Caddy changes,
/// and the sentence says what to do.
#[test]
fn a_workshop_that_does_not_say_its_word_leaves_caddy_as_it_is() {
    let (w, f) = with_words(None, Some(KEPT));
    f.made(ON, provision::create::ISOLATED);
    f.port().fail(Op::Read, Times::Always, times_out(Op::Read));
    let e = format!("{:?}", run(&f, &w).unwrap_err());
    assert!(
        e.contains("stays as it is") && e.contains("Start it with"),
        "{e}"
    );
    assert!(!f.ran().iter().any(|l| l.contains("restart caddy")));
    assert_eq!(f.input_of(CADDYS), None);
}

/// A run that gives the workshop no files, such as init's, makes no new word
/// beside a workshop that stands and may ask for the old one. It names the
/// command that does. With Caddy's file in place it goes on, whether the
/// workshop answers or not.
#[test]
fn a_run_without_the_workshops_files_makes_no_new_word_beside_it() {
    let (w, f) = with_words(None, None);
    f.made(ON, provision::create::ISOLATED);
    let e = apply(&f, &w).unwrap_err();
    assert!(e.contains("sudo industry workshop create"), "{e}");
    assert!(!f.ran().iter().any(|l| l.contains("restart caddy")));

    let (w, f) = with_words(None, Some(KEPT));
    f.there(ON, Presence::Stopped);
    let e = apply(&f, &w).unwrap_err();
    assert!(
        e.contains("stays as it is") && e.contains("Start it with"),
        "{e}"
    );
    assert!(!f.ran().iter().any(|l| l.contains("restart caddy")));

    let (w, f) = with_words(Some(KEPT), Some(KEPT));
    f.there(ON, Presence::Stopped);
    apply(&f, &w).unwrap();
    assert_eq!(f.input_of(CADDYS), None);

    // No container yet, as at a host's first init.
    let (w, f) = with_words(None, None);
    apply(&f, &w).unwrap();
    assert_eq!(word_in(&f.input_of(CADDYS).unwrap()).len(), 64);
}

/// Where Caddy does not start with the word, the workshop is not given it.
/// The next run starts Caddy again first, though its files stand already.
#[test]
fn a_caddy_that_does_not_restart_leaves_the_workshop_as_it_was() {
    let (w, f) = older_names();
    f.fail("systemctl restart caddy");
    assert!(run(&f, &w).is_err());
    assert_eq!(f.input_of(WORKSHOPS_PUT), None);
    let line = f.input_of(CADDYS).unwrap();
    // The fake host writes no file: the word stands as the run left it.
    std::fs::write(w.l.root.join(CADDYS), &line).unwrap();
    let again = fake();
    fresh(&again);
    fix_repo_answers(&again, &w);
    vendored_rukas(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again.input_of(CADDYS), None);
    let ran = again.ran();
    assert!(position(&ran, "systemctl restart caddy") < position(&ran, WORKSHOPS_PUT));
    let given = again.input_of(WORKSHOPS_PUT).unwrap();
    assert_eq!(given.trim_end(), word_in(&line));
}

/// The word's file written and the start cut off: the next run starts Caddy
/// with it, and the one after does not. So also for another word. The record
/// of the start tells no word.
#[test]
fn caddy_starts_with_a_word_it_has_not_started_with() {
    let (w, f) = with_words(None, None);
    f.made(ON, provision::create::ISOLATED);
    let bridge = (std::net::Ipv4Addr::new(192, 0, 2, 1), 24);
    let chat = settings::view::WorkshopNames {
        port: 8800,
        factories: Vec::new(),
        host_sites: false,
    };
    let sites = settings::view::Sites {
        chat: Some(chat),
        ..Default::default()
    };
    // Its container answers and Caddy starts, or does not. Whether it was
    // started at all.
    let runs = |theirs: &str, starts: bool| {
        let f = fake();
        f.made(ON, provision::create::ISOLATED);
        f.seed(ON, WORKSHOPS, &format!("{theirs}\n"));
        if !starts {
            f.fail("systemctl restart caddy");
        }
        let mut say = |line: &str| assert!(!line.contains(theirs), "the word is a secret: {line}");
        let got = service_containers::names::apply(&f, &w.l, "tehas", bridge, &sites, &mut say);
        // The fake host writes no file.
        if let Some(line) = f.input_of(CADDYS) {
            std::fs::write(w.l.root.join(CADDYS), line).unwrap();
        }
        match got {
            Err(e) => {
                assert!(!starts && e.contains("journalctl -u caddy"), "{e}");
                assert!(!e.contains(theirs), "{e}");
            }
            Ok(_) => assert!(starts),
        }
        f.ran()
            .iter()
            .any(|l| l.contains("systemctl restart caddy"))
    };
    for word in ["ab".repeat(32), "cd".repeat(32)] {
        assert!(runs(&word, false), "a word written anew");
        assert!(!w.l.caddy_started().exists());
        assert!(runs(&word, true), "the start was cut off");
        assert!(!runs(&word, true), "nothing is new");
        let record = std::fs::read_to_string(w.l.caddy_started()).unwrap();
        assert!(!record.contains(&word), "{record}");
    }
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
    // The pull's own directory: the step makes the one the units name.
    let pull_dir = format!("install -d -m 0700 -- /var/lib/industry-workshop/{}", PULL);
    let order = [
        "launch workshop",
        "apt-get install",
        "nft -c -f -",
        "useradd --create-home --shell /bin/bash millwright",
        "install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop",
        pull_dir.as_str(),
        "install -d -m 0700 -- /var/lib/industry-workshop/tmp",
        "install -d -m 0700 -o root -g root /var/lib/industry-workshop-keys",
        node.as_str(),
        bun.as_str(),
        pi.as_str(),
        rukas.as_str(),
        "put workshop:/usr/local/bin/tehas-git-credential root:root 0755",
        "put workshop:/var/lib/industry-workshop/pull-adapter/token millwright:millwright 0600",
        "clone --quiet --config remote.origin.pushurl=read-only",
        checkout.as_str(),
        RUKAS_BUILDS,
        "ssh-keygen",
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
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_ADAPTER_APP_KEY",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY",
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID",
        "as workshop:/usr/local/bin/industry-workshop",
        "put workshop:/etc/systemd/system/industry-workshop.service root:root 0644",
        "systemctl daemon-reload",
        "systemctl enable industry-fence.service",
        "systemctl restart industry-fence.service",
        "fence --refused 192.0.2.1",
        "systemctl enable --now industry-workshop-pull.timer",
        "systemctl start industry-workshop-pull.service",
        "systemctl enable industry-workshop-relay.service",
        "systemctl restart industry-workshop-relay.service",
        "systemctl enable industry-workshop.service",
        "systemctl restart industry-workshop.service",
        "put workshop:/var/lib/industry-workshop.applied",
    ];
    let mut at: Vec<usize> = order.iter().map(|o| position(&ran, o)).collect();
    // The mark is out before the secrets are written, whatever took it out
    // earlier in the run.
    let mark = "rm -f -- /var/lib/industry-workshop.applied";
    let there = order.iter().position(|o| *o == mark).unwrap();
    at[there] = ran.iter().rposition(|l| l.contains(mark)).unwrap();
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
    let hosts = again.input_of("put workshop:/etc/hosts").unwrap();
    third.seed(ON, "/etc/hosts", &hosts);
    run(&third, &w).unwrap();
    changed_nothing(&third.ran());
}

/// The host after a first run of `w`, as the next run meets it.
fn applied_once(w: &World) -> Fake {
    applied_again(w, &first_run(w))
}

/// A first run of `w`: the digest it records in the container.
fn first_run(w: &World) -> String {
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, w);
    run(&first, w).unwrap();
    written_on_the_host(&first, w);
    first
        .input_of("/var/lib/industry-workshop.applied")
        .expect("the run records what it applied")
}

/// A host that has applied what `applied` names, at its next run.
fn applied_again(w: &World, applied: &str) -> Fake {
    let again = fake();
    host_answers(&again);
    fix_repo_answers(&again, w);
    made(&again);
    applied_is(&again, applied);
    again
}

#[test]
fn second_run_changes_nothing() {
    let w = full_world();
    let again = applied_once(&w);
    let said = run(&again, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    changed_nothing(&again.ran());
}

/// `--new-gate-key`, where nothing else changed: the pair goes in the
/// container, then the old key's line on the host, and the pair made anew is
/// let in alone. Stopped at any place, the run says so where the old key still
/// opens the gate. Once the old pair is gone every later run, without the word
/// too, makes what is missing and lets the new key in, and never the old one.
#[test]
fn a_new_gate_key_ends_the_old_one_wherever_the_run_stops() {
    const NEW: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIAnotherKeyMadeAfterIt";
    let w = full_world();
    let first = fake();
    fresh(&first);
    fix_repo_answers(&first, &w);
    run(&first, &w).unwrap();
    let applied = first
        .input_of("/var/lib/industry-workshop.applied")
        .unwrap();
    written_on_the_host(&first, &w);
    let line = w.l.gate_home().join(".ssh/authorized_keys");
    let old = std::fs::read_to_string(&line).unwrap();
    let at = line.display().to_string();
    let key = "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY";
    let new_pair = |f: &Fake| {
        let public = format!("ssh-ed25519 {NEW} industry-workshop-gate\n");
        f.seed(ON, &format!("{key}.pub"), &public);
    };
    // The host at the next run: the old pair in the container, none, so that
    // this run makes one, or the new one.
    let next = |pair: &str| {
        let f = fake();
        host_answers(&f);
        fix_repo_answers(&f, &w);
        made(&f);
        applied_is(&f, &applied);
        if pair != "old" {
            new_pair(&f);
        }
        if pair == "none" {
            f.answer(&["test -s", "INDUSTRY_WORKSHOP_GATE_KEY"], 1, "");
        }
        f
    };
    let let_in = |f: &Fake| f.input_of(&format!("put {at} "));
    let is_new = |f: &Fake| {
        let text = let_in(f).unwrap();
        assert!(text.contains(NEW) && text.lines().count() == 1, "{text}");
    };
    let pair_goes = format!("rm -f -- {key} {key}.pub");
    let line_goes = format!("rm -f -- {at}");

    w.new_gate_key.set(true);
    let f = next("none");
    run(&f, &w).unwrap();
    let ran = f.ran();
    let steps = [&pair_goes, &line_goes, "ssh-keygen", &format!("put {at} ")];
    let places = steps.map(|step| position(&ran, step));
    assert!(places.is_sorted(), "{places:?}: {ran:#?}");
    is_new(&f);
    assert!(!ran.iter().any(|l| l.contains("systemctl")), "{ran:#?}");

    // Each step the run may stop at; whether the old key opens the gate then,
    // and the pair and whether the line stand after it.
    for (stops_at, opens, pair, line_there) in [
        (pair_goes.as_str(), true, "old", true),
        (&line_goes, true, "none", true),
        ("ssh-keygen", false, "none", false),
        (&format!("put {at} "), false, "new", false),
    ] {
        std::fs::write(&line, &old).unwrap();
        w.new_gate_key.set(true);
        let f = next("none");
        f.fail(stops_at);
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("{stops_at}: the run did not stop");
        };
        for word in ["old key still opens the gate", "create --new-gate-key"] {
            assert_eq!(why.contains(word), opens, "{stops_at}: {why}");
        }
        let gone = f.ran().iter().any(|l| l.contains(&line_goes));
        assert_eq!(gone, stops_at != pair_goes, "{stops_at}");

        for word in [false, true] {
            w.new_gate_key.set(word);
            std::fs::write(&line, &old).unwrap();
            if !line_there {
                std::fs::remove_file(&line).unwrap();
            }
            // With the word the pair that stands goes, whichever it is.
            let f = next(if word { "none" } else { pair });
            run(&f, &w).unwrap();
            if pair == "old" && !word {
                assert_eq!(let_in(&f), None, "{stops_at}: nothing was changed");
                continue;
            }
            is_new(&f);
            let makes = f.ran().iter().any(|l| l.contains("ssh-keygen"));
            assert_eq!(makes, word || pair == "none", "{stops_at}");
        }
    }
}

/// `--new-gate-key` where all else is applied takes the old pair away, makes
/// and lets in a new one, and does nothing more: no program starts again and
/// nothing else is written. The workshop keeps its sign-ins in memory alone, so
/// they last as long as its program runs. The same holds for the run after one
/// that stopped once the old key had ended.
#[test]
fn a_new_gate_key_alone_leaves_the_workshop_running() {
    let w = full_world();
    let digest = first_run(&w);
    let again = applied_again(&w, &digest);
    let line = w.l.gate_home().join(".ssh/authorized_keys");
    let at = line.display().to_string();
    let key = "/var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY";
    let no_pair = |f: &Fake| f.answer(&["test -s", "INDUSTRY_WORKSHOP_GATE_KEY"], 1, "");
    let applied = |said: &[String]| {
        let whole = "workshop's files, programs and skills: already applied";
        assert!(said.iter().any(|l| l == whole), "{said:#?}");
    };
    // The one question that `ran` has of a run that changes nothing.
    let changes = |f: &Fake| -> Vec<String> {
        let ran = f.ran().into_iter();
        ran.filter(|l| !l.contains(USERS_APART_SH)).collect()
    };

    w.new_gate_key.set(true);
    no_pair(&again);
    let said = run(&again, &w).unwrap();
    applied(&said);
    let whole = changes(&again);
    let steps = [
        format!("exec workshop: rm -f -- {key} {key}.pub"),
        format!("rm -f -- {at}"),
        "ssh-keygen".to_owned(),
        format!("put {at} "),
    ];
    assert_eq!(whole.len(), steps.len(), "{whole:#?}");
    for (ran, step) in whole.iter().zip(&steps) {
        assert!(ran.contains(step), "{step}: {whole:#?}");
    }

    std::fs::remove_file(&line).unwrap();
    w.new_gate_key.set(false);
    let next = applied_again(&w, &digest);
    no_pair(&next);
    let said = run(&next, &w).unwrap();
    applied(&said);
    assert_eq!(changes(&next), whole[2..], "only what was missing");
}

/// The service does not start beside a sign-in file in the secrets, so the
/// same digest does not count as applied then: the run writes everything
/// again, and takes the file away with the name a put writes first.
#[test]
fn a_sign_in_file_in_the_secrets_is_taken_out_though_the_digest_is_the_same() {
    let w = full_world();
    let again = applied_once(&w);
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
    let again = applied_once(&w);
    again.answer(&["for f; do if [ -e"], 1, "");
    let Err(Stop::Failed(e)) = run(&again, &w) else {
        panic!("the run went on");
    };
    assert!(e.contains("/var/lib/industry-workshop/secrets"), "{e}");
    changed_nothing(&again.ran());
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

/// Nothing in the container runs gh: no line of a create from nothing and no
/// file it puts there names it, but for the two lines that take the folders of
/// older releases away.
#[test]
fn no_line_of_a_create_names_gh() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let state = "/var/lib/industry-workshop";
    let old = [
        format!("{state}/patrol-gh"),
        format!("{state}/gh {state}/pull-gh"),
    ]
    .map(|d| as_millwright(&format!("rm -rf -- {d}")));
    let mut texts = f.every_line();
    texts.retain(|l| !old.contains(l));
    texts.extend(f.inputs().into_iter().map(|(_, body)| body));
    assert!(texts.iter().any(|t| t.contains("apt-get install")));
    for t in &texts {
        let mut words = t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        assert!(
            words.all(|w| w != "gh" && w != "hosts.yml" && !w.starts_with("GH_")),
            "{t}"
        );
    }
}

/// pi has no login of the code host: no run makes a folder for one, and the
/// one of 2.1 goes after the restart, since until then a workshop of 2.1
/// writes its token there again. So does the one 2.1 kept for the settings
/// pull.
#[test]
fn the_old_logins_go_after_the_restart() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let gone =
        as_millwright("rm -rf -- /var/lib/industry-workshop/gh /var/lib/industry-workshop/pull-gh");
    let restart = position(&ran, "systemctl restart industry-workshop.service");
    assert!(
        ran.iter()
            .position(|l| *l == gone)
            .is_some_and(|at| restart < at),
        "{ran:#?}"
    );
    let named =
        |l: &&String| l.split([' ', '/']).any(|w| w == "gh") && l.contains("industry-workshop");
    let lines = f.every_line();
    assert_eq!(lines.iter().filter(named).count(), 1, "{lines:#?}");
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
    // The fourth read: pi-rukas's package.json, the hosts file and the
    // gate's key come first.
    f.port().fail(Op::Read, Times::Nth(3), fault);
    host_answers(f);
    fix_repo_answers(f, w);
    let Err(Stop::Failed(e)) = run(f, w) else {
        panic!("the run must stop");
    };
    assert!(e.contains("/var/lib/industry-workshop.applied"), "{e}");
    changed_nothing(&f.ran());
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
    fix_repo_answers(&f, &w);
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
    assert_eq!(
        f.input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
            .unwrap()
            .trim_end(),
        app_key_b64(),
        "the container is given the industry's key as its secret holds it"
    );
}

/// The App's sign-in: its key and client id are root's files of mode 0600
/// under their own folder, which is root's and 0700, beside the other
/// folders. The workshop asks no client secret and holds none (I-P15b): no
/// put carries its name at all. No put owned by the user carries one of
/// the two names, and every apply takes the two files out of the secrets.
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
    for name in ["INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_GITHUB_CLIENT_ID"] {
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
    // The secret of the pair is the gateway's to hold: the workshop gets
    // no word of it, under either spelling (I-P15b).
    for name in [
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
    ] {
        for l in &ran {
            assert!(!l.contains(name), "the {name} is handed about: {l}");
        }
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

/// pi runs as a user of its own, in a unit of its own: the workshop asks
/// the agent's socket, which its user alone may open, and systemd starts
/// `industry-workshop agent` on the connection as `mill-96de3724`, which
/// is in no group of the workshop's. The unit's fences are said again in a
/// drop-in that sorts after the image's, and pi's key is a copy of its own.
#[test]
fn pi_runs_as_its_own_user() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let has = |part: &str| ran.iter().any(|l| l.contains(part));
    assert!(
        has("useradd --system --user-group --no-create-home \
             --home-dir /var/lib/industry-mills/96de3724/home --shell /usr/sbin/nologin mill-96de3724"),
        "{ran:#?}"
    );
    assert!(
        !ran.iter().any(|l| l.contains("mill-96de3724")
            && (l.contains("usermod") || l.contains(" -G ") || l.contains("--groups"))),
        "{ran:#?}"
    );
    for dir in [
        "install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724",
        "install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/home",
        "install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/tmp",
        "install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/keys",
    ] {
        assert!(has(dir), "{dir}: {ran:#?}");
    }
    let lines = |path: &str| -> Vec<String> {
        f.input_of(path)
            .unwrap_or_else(|| panic!("{path} was not written"))
            .lines()
            .map(str::to_owned)
            .collect()
    };
    let socket = lines("/etc/systemd/system/industry-agent-96de3724.socket");
    for line in [
        "ListenStream=/run/industry-agent-96de3724.sock",
        "SocketUser=millwright",
        "SocketGroup=millwright",
        "SocketMode=0600",
        "Accept=yes",
    ] {
        assert!(socket.iter().any(|l| l == line), "{line}: {socket:#?}");
    }
    let unit = lines("/etc/systemd/system/industry-agent-96de3724@.service");
    for line in [
        "User=mill-96de3724",
        "Group=mill-96de3724",
        "StandardInput=socket",
        "StandardOutput=socket",
        "NoNewPrivileges=yes",
        "ProtectProc=invisible",
        "KillMode=control-group",
        "ExecStart=/usr/local/bin/industry-workshop agent --factory acme-web --pi /usr/local/bin/pi \
         --home /var/lib/industry-mills/96de3724/home --scratch /var/lib/industry-mills/96de3724/tmp \
         --keys /var/lib/industry-mills/96de3724/keys \
         --read-records /var/lib/industry-read/records \
         --read-keys /var/lib/industry-mills/96de3724/read-keys \
         --shared /home/millwright/.pi/agent \
         --memory /var/lib/industry-mills/96de3724/memory/memory.db --refused 192.0.2.1",
    ] {
        assert!(unit.iter().any(|l| l == line), "{line}: {unit:#?}");
    }
    // The workshop's state and keys are hidden; the rows file, which the
    // verbs read to find each project's agent socket, is not.
    let hidden = unit
        .iter()
        .find_map(|l| l.strip_prefix("InaccessiblePaths="))
        .expect("the unit hides the workshop's folders");
    assert!(hidden.contains("-/var/lib/industry-workshop "), "{hidden}");
    assert!(
        hidden.contains("-/var/lib/industry-workshop-keys"),
        "{hidden}"
    );
    assert!(!hidden.contains("/etc/industry"), "{hidden}");
    let again = lines("/etc/systemd/system/industry-agent-96de3724@.service.d/zzzz-agent.conf");
    for line in ["NoNewPrivileges=yes", "ProtectProc=invisible"] {
        assert!(again.iter().any(|l| l == line), "{line}: {again:#?}");
    }
    let serve = f
        .input_of("/etc/systemd/system/industry-workshop.service")
        .unwrap();
    assert!(
        serve.contains(" --agent /run/industry-agent-{mill}.sock"),
        "{serve}"
    );
    for put in [
        "put workshop:/var/lib/industry-mills/96de3724/keys/INDUSTRY_MCP_KEY_ACME_WEB \
         mill-96de3724:mill-96de3724 0600",
        "put workshop:/var/lib/industry-mills/96de3724/home/.pi/agent/models.json \
         mill-96de3724:mill-96de3724 0600",
    ] {
        assert!(has(put), "{put}: {ran:#?}");
    }
    let listen = ran
        .iter()
        .position(|l| l.contains("systemctl restart industry-agent-96de3724.socket"))
        .expect("the agent's socket listens");
    let serves = ran
        .iter()
        .position(|l| l.contains("systemctl restart industry-workshop.service"))
        .expect("the workshop starts");
    assert!(listen < serves, "{ran:#?}");
}

/// The agent's unit refuses new user namespaces, and its drop-in says it
/// again, so that no drop-in of the image's takes the line back. In each the
/// last such line counts, as systemd reads it (tehas-app/tehas-industry#3151).
#[test]
fn the_agents_unit_lets_no_session_make_a_user_namespace() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    for name in [
        "industry-agent-96de3724@.service",
        "industry-agent-96de3724@.service.d/zzzz-agent.conf",
    ] {
        let text = f.input_of(&format!("/etc/systemd/system/{name}")).unwrap();
        let last = text
            .lines()
            .filter_map(|l| l.split_once('='))
            .rfind(|(key, _)| key.trim() == "RestrictNamespaces");
        let value = last.map(|(_, value)| value.trim());
        assert_eq!(value, Some("yes"), "{name}: {text}");
    }
}

/// The agent's sessions get the settings their verbs need and nothing of
/// the workshop's: for each factory a file of the agent's own, mode 600, at
/// the place the skill's scripts read under the agent's home, which names
/// the factory's settings where the agent's unit shows them, the agent's
/// own copy of the factory's key, and no gate. The unit shows the
/// settings of the workshop's own factories read only, and the workshop's clone itself
/// stays hidden.
#[test]
fn the_agents_settings_are_its_own_and_hold_no_gate() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let has = |part: &str| ran.iter().any(|l| l.contains(part));
    let path = "/var/lib/industry-mills/96de3724/home/.config/millwright/acme-web.env";
    assert!(
        has(&format!(
            "put workshop:{path} mill-96de3724:mill-96de3724 0600"
        )),
        "{ran:#?}"
    );
    let text = f.input_of(&format!("put workshop:{path} ")).unwrap();
    assert_eq!(
        text,
        workshop::agent_factory_env(
            "acme-web",
            "/var/lib/industry-mills/96de3724/settings",
            "/var/lib/industry-mills/96de3724/keys",
            "/var/lib/industry-mills/96de3724/read-keys"
        )
    );
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        lines,
        [
            "MW_SETTINGS_DIR=/var/lib/industry-mills/96de3724/settings/acme-web",
            "MW_REACH=mcp",
            "MW_MCP_KEY_FILE=/var/lib/industry-mills/96de3724/keys/INDUSTRY_MCP_KEY_ACME_WEB",
            "MW_READ_RECORDS=/var/lib/industry-read/records",
            "MW_READ_KEYS=/var/lib/industry-mills/96de3724/read-keys",
            "MW_GATE=",
        ]
    );
    let ends = |tail: &str| ran.iter().any(|l| l.ends_with(tail));
    for folder in [".config", ".config/millwright"] {
        let made = format!(
            "with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/{folder}"
        );
        assert!(ends(&made), "{made}: {ran:#?}");
    }
    assert!(
        ends(": install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724/settings"),
        "{ran:#?}"
    );
    let unit = f
        .input_of("/etc/systemd/system/industry-agent-96de3724@.service.d/settings.conf")
        .unwrap();
    assert!(
        unit.lines().any(|l| l
            == "BindReadOnlyPaths=-/var/lib/industry-workshop/settings/factories/acme-web:\
                /var/lib/industry-mills/96de3724/settings/acme-web"),
        "{unit}"
    );
}

/// The agent's unit hides the workshop's home whole and shows of it pi's
/// skills and extensions alone, read only, with the pi-rukas checkout they
/// point into: no step opens the workshop's home to other users.
#[test]
fn the_agents_unit_hides_the_workshops_home_but_skills_and_extensions() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.contains(": chmod ") && l.contains("/home/millwright")),
        "{ran:#?}"
    );
    let unit = f
        .input_of("/etc/systemd/system/industry-agent-96de3724@.service")
        .unwrap();
    let said = |key: &str| -> Vec<String> {
        unit.lines()
            .filter_map(|l| l.strip_prefix(key))
            .flat_map(|v| v.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .collect()
    };
    assert_eq!(said("ProtectHome="), ["tmpfs"], "{unit}");
    assert_eq!(
        said("BindReadOnlyPaths="),
        [
            "/home/millwright/.pi/agent/skills",
            "-/home/millwright/.pi/agent/extensions",
            "-/home/millwright/pi-rukas",
            "-/etc/industry-mills/96de3724/rows.json:/etc/industry/adapter/rows.json",
            "/etc/industry-mills/96de3724/hosts:/etc/hosts",
            "-/var/lib/industry-read/records/acme-web",
        ],
        "{unit}"
    );
    assert_eq!(
        said("InaccessiblePaths="),
        [
            "-/var/lib/industry-workshop",
            "-/var/lib/industry-workshop-keys",
            "-/var/lib/industry-workshop-relay",
            "-/var/lib/industry-workshop-agent",
            "-/run/systemd/resolve",
            "-/run/dbus",
            "-/etc/systemd/system",
            "-/run/systemd/io.systemd.Manager",
        ],
        "{unit}"
    );
    assert_eq!(
        said("ReadWritePaths="),
        ["/var/lib/industry-mills/96de3724"]
    );
}

/// The millwright's memory, where holds, lessons and asks are kept, is one
/// file in a folder of the agent's own whose group is the workshop's: the
/// agent's sessions write it, and the workshop reads it for the landing
/// page's activity, by its group alone. Both are told its place. What 2.1's
/// sessions kept as the workshop's user, the memory and beside it the
/// approvals' records, the pseudonyms' table and salt, is carried to the
/// agent's places once, with the workshop stopped, before the agent's socket
/// listens: the workshop's user hands it over in a folder of its own that
/// the agent's group reads, the agent's user takes it, and root writes in
/// neither's folder. Root marks the carry done in its own folder, which the
/// agent can not change, and a run that finds the mark, or nothing of 2.1,
/// carries nothing.
#[test]
fn the_millwrights_memory_is_the_agents_and_the_workshop_reads_it() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.every_line();
    let at = |part: &str| {
        ran.iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("{part}: {ran:#?}"))
    };
    at(
        "install -d -m 2750 -o workshop-agent -g millwright /var/lib/industry-workshop-agent/memory",
    );
    at("install -d -m 2750 -o millwright -g workshop-agent /var/lib/industry-workshop-agent/carry");
    let folders: Vec<usize> = [".local", ".local/share", ".local/share/millwright"]
        .iter()
        .map(|folder| {
            at(&format!(
                "with USER=workshop-agent: install -d -m 0700 -- \
                 /var/lib/industry-workshop-agent/home/{folder}"
            ))
        })
        .collect();
    assert_eq!(
        workshop::AGENT_DATA,
        format!("{}/.local/share/millwright", workshop::AGENT_HOME)
    );
    assert_eq!(
        workshop::AGENT_CONFIG,
        format!("{}/.config/millwright", workshop::AGENT_HOME)
    );
    assert_eq!(
        workshop::MEMORY_2_1,
        format!("{}/memory.db", workshop::DATA_2_1)
    );
    let carried = format!(
        "sh -c {} carried {} {} {d}/approvals {d}/pseudonyms.tsv {}/pseudonym.salt",
        workshop::CARRY_PROBE_SH,
        workshop::CARRIED,
        workshop::MEMORY_2_1,
        workshop::CONFIG_2_1,
        d = workshop::DATA_2_1,
    );
    let probes: Vec<usize> = ran
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(&carried))
        .map(|(i, _)| i)
        .collect();
    // The run asks it once before its steps, for the keys that are to be renewed.
    assert_eq!(probes.len(), 5, "each step of the carry asks it: {ran:#?}");
    let (_, probes) = probes.split_first().unwrap();
    let stop = at("systemctl stop industry-workshop.service");
    let hand = at(&format!(
        "with USER=millwright: sh -c {} hand {} {} {}",
        workshop::CARRY_HAND_SH,
        workshop::HANDOVER_DIR,
        workshop::DATA_2_1,
        workshop::CONFIG_2_1
    ));
    let take = at(&format!(
        "with USER=workshop-agent: sh -c {} take {} {} {} {}",
        workshop::CARRY_TAKE_SH,
        workshop::HANDOVER_DIR,
        workshop::AGENT_MEMORY_DIR,
        workshop::AGENT_DATA,
        workshop::AGENT_CONFIG
    ));
    let cleared = at(&format!(
        "with USER=millwright: rm -rf -- {0}/memory.db {0}/memory.db-journal \
         {0}/pseudonyms.tsv {0}/pseudonym.salt {0}/approvals",
        workshop::HANDOVER_DIR
    ));
    let marked = at("put workshop:/var/lib/industry-workshop-agent/carried root:root 0644");
    assert!(
        folders.iter().all(|&made| made < take),
        "the agent's folders stand before it takes: {ran:#?}"
    );
    assert!(
        probes[0] < stop
            && stop < probes[1]
            && probes[1] < hand
            && hand < probes[2]
            && probes[2] < take
            && take < cleared
            && cleared < probes[3]
            && probes[3] < marked,
        "{ran:#?}"
    );
    assert!(
        marked < at("systemctl restart industry-agent-96de3724.socket"),
        "{ran:#?}"
    );
    let serve = f
        .input_of("/etc/systemd/system/industry-workshop.service")
        .unwrap();
    let memory = "--memory /var/lib/industry-mills/{mill}/memory/memory.db";
    assert!(serve.contains(memory), "{serve}");
    let unit = f
        .input_of("/etc/systemd/system/industry-agent-96de3724@.service")
        .unwrap();
    assert!(unit.lines().any(|l| l == "UMask=0027"), "{unit}");
}

/// The carry of 2.1's records, run as its steps run it. The memory and a
/// journal beside it, the approvals' records, and the pseudonyms' table and
/// salt are handed over and taken whole to the agent's places: the memory
/// and the records readable by the folder's group, the table and the salt
/// the agent's alone. A link, a file with another name, a folder that is a
/// link and a file of a half write are not carried, so nothing 2.1's
/// sessions could plant hands the agent a file of the workshop's. What the
/// agent already has is never written over, a handover of before is not
/// taken for this one, and with nothing of 2.1 nothing is made. The probe
/// says carried once root's mark stands, or when there is nothing of 2.1.
#[test]
fn the_records_of_2_1_are_carried_once_as_each_user() {
    let d = testing::TestDir::new("records-carry");
    let at = |p: &str| d.join(p);
    for dir in [
        "old/share",
        "old/config",
        "carry",
        "new/memory",
        "new/share",
        "new/config",
        "outside/dir",
    ] {
        std::fs::create_dir_all(at(dir)).unwrap();
    }
    let sh = |script: &str, verb: &str, args: &[PathBuf]| {
        std::process::Command::new("sh")
            .args(["-c", script, verb])
            .args(args)
            .status()
            .unwrap()
            .code()
    };
    let places = || {
        vec![
            at("marker"),
            at("old/share/memory.db"),
            at("old/share/approvals"),
            at("old/share/pseudonyms.tsv"),
            at("old/config/pseudonym.salt"),
        ]
    };
    let carried = |want: i32| {
        assert_eq!(
            sh(workshop::CARRY_PROBE_SH, "carried", &places()),
            Some(want),
            "probe"
        );
    };
    // The hand step's lines, one for each file it does not hand over.
    let carry = || {
        let hand = std::process::Command::new("sh")
            .args(["-c", workshop::CARRY_HAND_SH, "hand"])
            .args([at("carry"), at("old/share"), at("old/config")])
            .output()
            .unwrap();
        assert_eq!(hand.status.code(), Some(0));
        assert!(hand.stdout.is_empty());
        let take = [
            at("carry"),
            at("new/memory"),
            at("new/share"),
            at("new/config"),
        ];
        assert_eq!(sh(workshop::CARRY_TAKE_SH, "take", &take), Some(0));
        String::from_utf8(hand.stderr).unwrap()
    };
    let mode = |p: &str| std::fs::metadata(at(p)).unwrap().permissions().mode() & 0o777;
    let write = |p: &str, text: &str, mode: u32| {
        std::fs::write(at(p), text).unwrap();
        std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // Nothing of 2.1: carried, and a carry makes nothing.
    carried(0);
    std::fs::write(at("carry/memory.db-journal"), b"of before").unwrap();
    assert_eq!(carry(), "", "nothing is there to skip");
    for p in [
        "new/memory/memory.db",
        "new/memory/memory.db-journal",
        "new/memory/approvals",
        "new/share/pseudonyms.tsv",
        "new/config/pseudonym.salt",
    ] {
        assert!(!at(p).exists(), "{p}");
    }
    // What 2.1's sessions kept, and what they could have planted beside it.
    std::fs::create_dir_all(at("old/share/approvals/i1")).unwrap();
    write("old/share/memory.db", "the 2.1 memory", 0o600);
    write("old/share/memory.db-journal", "its journal", 0o600);
    write("old/share/pseudonyms.tsv", "acme\tjolly-otter\n", 0o600);
    write("old/config/pseudonym.salt", "the salt", 0o600);
    write("old/share/approvals/i1/acme-web", "21 2026-12-01\n", 0o640);
    write("old/share/approvals/i1/.acme-web.new", "half", 0o640);
    write("outside/secret", "the workshop's", 0o600);
    write("outside/dir/acme-api", "the workshop's", 0o600);
    std::os::unix::fs::symlink(at("outside/secret"), at("old/share/approvals/i1/linked")).unwrap();
    std::fs::hard_link(at("outside/secret"), at("old/share/approvals/i1/named")).unwrap();
    std::os::unix::fs::symlink(at("outside/dir"), at("old/share/approvals/i2")).unwrap();
    carried(1);
    let said = carry();
    for name in ["i1/linked", "i1/named", "approvals/i2"] {
        assert_eq!(
            said.lines().filter(|l| l.contains(name)).count(),
            1,
            "one line says {name} is not carried: {said}"
        );
    }
    assert_eq!(said.lines().count(), 3, "{said}");
    for (p, text, want) in [
        ("new/memory/memory.db", "the 2.1 memory", 0o640),
        ("new/memory/memory.db-journal", "its journal", 0o640),
        ("new/memory/approvals/i1/acme-web", "21 2026-12-01\n", 0o640),
        ("new/share/pseudonyms.tsv", "acme\tjolly-otter\n", 0o600),
        ("new/config/pseudonym.salt", "the salt", 0o600),
    ] {
        assert_eq!(std::fs::read_to_string(at(p)).unwrap(), text, "{p}");
        assert_eq!(mode(p), want, "{p}");
    }
    for p in [
        "new/memory/approvals/i1/linked",
        "new/memory/approvals/i1/named",
        "new/memory/approvals/i1/.acme-web.new",
        "new/memory/approvals/i2",
    ] {
        assert!(
            std::fs::symlink_metadata(at(p)).is_err(),
            "not carried: {p}"
        );
    }
    for p in [
        "carry/memory.db",
        "carry/memory.db-journal",
        "carry/pseudonyms.tsv",
        "carry/pseudonym.salt",
        "carry/approvals/i1/acme-web",
    ] {
        assert_eq!(mode(p) & 0o077, 0o040, "the group's to read: {p}");
    }
    for p in ["carry/approvals", "carry/approvals/i1"] {
        assert_eq!(mode(p) & 0o077, 0o050, "the group's to enter: {p}");
    }
    // Carried, but not marked: the probe still asks for the carry.
    carried(1);
    std::fs::write(at("marker"), "carried\n").unwrap();
    carried(0);
    // What the agent has is its own.
    std::fs::remove_file(at("marker")).unwrap();
    for p in [
        "new/memory/memory.db",
        "new/memory/approvals/i1/acme-web",
        "new/share/pseudonyms.tsv",
        "new/config/pseudonym.salt",
    ] {
        std::fs::write(at(p), "the agent's own").unwrap();
    }
    carry();
    for p in [
        "new/memory/memory.db",
        "new/memory/approvals/i1/acme-web",
        "new/share/pseudonyms.tsv",
        "new/config/pseudonym.salt",
    ] {
        assert_eq!(
            std::fs::read_to_string(at(p)).unwrap(),
            "the agent's own",
            "{p}"
        );
    }
    // A memory of 2.1 that is a link, or a second name of a file, is said
    // and not handed over.
    std::fs::remove_file(at("old/share/memory.db")).unwrap();
    std::os::unix::fs::symlink(at("outside/secret"), at("old/share/memory.db")).unwrap();
    std::fs::remove_file(at("old/share/pseudonyms.tsv")).unwrap();
    std::fs::hard_link(at("outside/secret"), at("old/share/pseudonyms.tsv")).unwrap();
    let said = carry();
    for name in ["share/memory.db:", "share/pseudonyms.tsv:"] {
        assert_eq!(
            said.lines().filter(|l| l.contains(name)).count(),
            1,
            "one line says {name} is not carried: {said}"
        );
    }
    for p in ["carry/memory.db", "carry/pseudonyms.tsv"] {
        assert!(std::fs::symlink_metadata(at(p)).is_err(), "handed: {p}");
    }
    let mut left = vec![at("new")];
    while let Some(dir) = left.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let e = e.unwrap();
            assert!(
                !e.file_name().to_string_lossy().ends_with(".carry"),
                "nothing is left half carried: {}",
                e.path().display()
            );
            if e.file_type().unwrap().is_dir() {
                left.push(e.path());
            }
        }
    }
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
            && install.contains(&format!("put {} root:root 0644 ", keys.display())),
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
            && install.contains(&format!(
                "put {} root:root 0440 ",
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
fn the_settings_directory_follows_the_checkout_prefix() {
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
    // The agent's sessions are shown the same settings, from the settings
    // folder in the clone, not from the clone's root.
    let agent = f
        .input_of("/etc/systemd/system/industry-agent-96de3724@.service.d/settings.conf")
        .unwrap();
    assert!(
        agent.lines().any(|l| l
            == "BindReadOnlyPaths=-/var/lib/industry-workshop/settings/industry/factories/acme-web:\
                /var/lib/industry-mills/96de3724/settings/acme-web"),
        "{agent}"
    );
}

/// The read of the checkout runs as the industry user, on the one host
/// line the machine port owns for a run as a user
/// (`provision::host_as_user`): root asks no git of a checkout the
/// industry user can change, whose git config root's git would then read,
/// and no `safe.directory` widens root's git to every checkout (#2357).
#[test]
fn the_checkout_read_runs_as_the_industry_user_and_root_asks_no_git() {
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
                // A host with neither spelling of an owner-held pair is a
                // fresh one: the refusal names the new spelling alone.
                // The rest name their own variable.
                let named = match missing {
                    "INDUSTRY_GITHUB_APP_KEY" => settings::ADAPTER_APP_KEY,
                    "INDUSTRY_GITHUB_CLIENT_ID" => settings::ADAPTER_CLIENT_ID,
                    other => other,
                };
                assert!(e.contains(named), "{e}")
            }
            other => panic!("{missing}: {other:?}"),
        }
        assert!(f.ran().is_empty(), "{missing}: {:?}", f.ran());
    }
    // The secret of the pair is no one the workshop stops for: it asks no
    // client secret and holds none, under either spelling (I-P15b).
    for missing in [
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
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
        run(&f, &w).unwrap_or_else(|e| panic!("{missing}: {e:?}"));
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

pub(crate) fn with_obeya(w: &World) {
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
fn the_unit_runs_serve_as_millwright() {
    let units = service_containers::workshop::workshop_units(
        "/var/lib/industry-workshop/settings",
        "http://192.0.2.1:8480",
        "https://code.example",
        [192, 0, 2, 1].into(),
        &[workshop::Mill::of("acme-web")],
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
    // The pause keeps a workshop that ends at once from starting in a loop.
    assert!(serve.contains("\nRestartSec=30\n"), "{serve}");
    assert!(
        serve.contains(
            "ExecStart=/usr/local/bin/industry-workshop serve --repo /var/lib/industry-workshop/settings \
             --state /var/lib/industry-workshop --secrets /var/lib/industry-workshop/secrets \
             --read-records /var/lib/industry-read/records \
             --read-keys /var/lib/industry-workshop/read-keys \
             --keys /var/lib/industry-workshop-keys --user millwright \
             --pi /usr/local/bin/pi --gate gate \
             --agent /run/industry-agent-{mill}.sock \
             --memory /var/lib/industry-mills/{mill}/memory/memory.db\n"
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
    // git asks the helper for this origin and no other: gh, which a clone
    // of 2.1 names in its own config, is taken out first.
    assert!(
        pull.contains(
            "\nExecStart=/usr/bin/git -c credential.helper= \
             -c \"credential.helper=!/usr/local/bin/tehas-git-credential https://code.example\" \
             -C /var/lib/industry-workshop/settings pull --ff-only --quiet\n"
        ),
        "{pull}"
    );
    // Its own folder, which no session of pi is pointed at.
    assert!(
        pull.contains(&format!(
            "\nEnvironment=TEHAS_CREDENTIAL_DIR=/var/lib/industry-workshop/{} \
             GIT_TERMINAL_PROMPT=0\n",
            PULL
        )),
        "{pull}"
    );
    assert!(!pull.contains("GH_CONFIG_DIR"), "{pull}");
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
        // The branch names a minor line (1.0 at this writing), and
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
            Some((RUKAS_COMMIT_1_0.to_owned(), "release v1.0.0".to_owned())),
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

/// What marks the step that installs pi-rukas.
const RUKAS_BUILDS: &str = "bash build.sh standard";

/// What the install of pi-rukas asks of its tree: each file or folder that the script
/// names, and the script of the extension that it runs.
const RUKAS_USES: [(&str, &str); 5] = [
    ("bash build.sh standard", "build.sh"),
    (
        "(cd extension && bun install --frozen-lockfile",
        "extension/bun.lock",
    ),
    ("bun run build:aot", "extension/package.json"),
    ("[ -f extension/aot/.built ]", "extension/src/"),
    ("\"$dir\"/skill/*/", "skill/"),
];

/// No stand-in plays this: the tree is the one of the commit that the vendored
/// versions.env pins. pi-rukas 3.0 dropped the installer that was run here, and every
/// test was green.
#[test]
fn the_pinned_pi_rukas_has_what_its_install_uses() {
    let tree = include_str!("../fixtures/pi-rukas/tree.txt");
    let toolchain::Follow::Commit(pinned) = vendored().rukas_follow else {
        return assert!(!vendored_release(), "a release pins a commit");
    };
    assert!(
        tree.lines().any(|l| l == format!("commit {pinned}")),
        "the vendored tehas pins pi-rukas {pinned}: write tests/fixtures/pi-rukas anew from \
         that commit, as its first line says, and try workshop/pi-rukas.sh on it for real"
    );
    let has = |path: &str| {
        tree.lines()
            .any(|l| l == path || path.ends_with('/') && l.starts_with(path))
    };
    for (says, path) in RUKAS_USES {
        assert!(
            workshop::RUKAS_INSTALL.contains(says),
            "the install does not say {says}"
        );
        assert!(has(path), "pi-rukas {pinned} has no {path}");
    }
    // Its other words name no file of the tree that this table lacks.
    for gone in ["install.sh", "package.json", "bin/"] {
        assert!(!workshop::RUKAS_INSTALL.contains(gone), "{gone}");
    }
    for role in ["developer", "explore", "code-review-specialist"] {
        assert!(has(&format!("manifests/{role}.manifest")), "{role}");
        assert!(workshop::RUKAS_INSTALL.contains(role), "{role}");
    }
    let package = include_str!("../fixtures/pi-rukas/extension-package.json");
    let asks: serde_json::Value = serde_json::from_str(package).unwrap();
    let built = asks["scripts"]["build:aot"].as_str().unwrap();
    assert!(built.contains("--outdir=aot") && built.ends_with("touch aot/.built"));
    workshop::bun_engine_met(package, &vendored().bun, &pinned).unwrap();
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
    let install = position(&ran, RUKAS_BUILDS);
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
            .any(|l| l.contains("checkout") || l.contains(RUKAS_BUILDS)),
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
        !ran.iter().any(|l| l.contains(RUKAS_BUILDS)),
        "pi-rukas was installed: {ran:#?}"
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
        !f.ran().iter().any(|l| l.contains(RUKAS_BUILDS)),
        "pi-rukas was installed"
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
        !ran.iter().any(|l| l.contains(RUKAS_BUILDS)),
        "pi-rukas was installed: {ran:#?}"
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

/// 2.3 ships no remanufacture skill (#3127): the one an earlier release put
/// in the container goes, and none is pushed. A repository's skill of that
/// name is put there after the clear.
#[test]
fn the_remanufacture_skill_of_an_earlier_release_is_cleared() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    position(
        &ran,
        "clear /home/millwright/.pi/agent/skills millwright-remanufacture",
    );
    assert!(
        !ran.iter()
            .any(|l| l.contains("skills/millwright-remanufacture")),
        "{ran:#?}"
    );

    with_repo_skill(&w, "millwright-remanufacture");
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let cleared = position(&ran, "agent/skills millwright-remanufacture");
    let named = position(
        &ran,
        "ln -s -T -- /var/lib/industry-workshop-skills/millwright-remanufacture",
    );
    assert!(cleared < named, "{ran:#?}");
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
pub(crate) fn written_on_the_host(first: &Fake, w: &World) {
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
            .args([me.as_str(), "0640", "10"])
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
    let key = f
        .input_of("/var/lib/industry-workshop-keys/INDUSTRY_GITHUB_APP_KEY")
        .expect("the container's copy is handed the industry's name");
    assert_eq!(key.trim_end(), app_key_b64());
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
    // The secret of the pair is the gateway's to hold: no put carries it
    // under either spelling (I-P15b).
    for name in [
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
    ] {
        assert!(
            f.input_of(&format!("{dir}/{name}")).is_none(),
            "the {name} is handed to the container"
        );
    }
}

/// The same, read under the new spellings: when both speak, the new name's
/// value is the one the container is given, under the new name; no put of a
/// sign-in carries the old name then.
#[test]
fn the_sign_in_under_the_new_spellings_wins_and_names_the_new_one() {
    let mut s = all_secrets();
    s.push(("INDUSTRY_ADAPTER_CLIENT_ID", "Iv1.new-client".to_owned()));
    s.push((
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
        "new-client-secret".to_owned(),
    ));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    let dir = workshop::KEYS;
    assert_eq!(
        f.input_of(&format!("{dir}/INDUSTRY_ADAPTER_CLIENT_ID"))
            .unwrap()
            .trim(),
        "Iv1.new-client",
        "the new name's value is given, under the new name"
    );
    assert!(
        f.input_of(&format!("{dir}/INDUSTRY_GITHUB_CLIENT_ID"))
            .is_none(),
        "the old name speaks nowhere once the new one does"
    );
    // The secret is in the industry's secrets here, under the new spelling,
    // and reaches no put all the same: the workshop asks no client secret
    // (I-P15b).
    for name in [
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
    ] {
        assert!(
            f.input_of(&format!("{dir}/{name}")).is_none(),
            "the {name} is handed to the container"
        );
    }
}

/// A host with neither spelling of an owner-held pair is a fresh one: the
/// refusal names the new spellings alone. The old names are said nowhere; they
/// answer only where a host already set them.
#[test]
fn a_fresh_host_is_refused_under_the_new_names_alone() {
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_GITHUB_APP_KEY" && *k != "INDUSTRY_GITHUB_CLIENT_ID");
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let Err(Stop::Settings(e)) = run(&f, &w) else {
        panic!("a host with no key and no sign-in client must be refused");
    };
    for name in ["INDUSTRY_ADAPTER_APP_KEY", "INDUSTRY_ADAPTER_CLIENT_ID"] {
        assert!(e.contains(name), "{name} must be named: {e}");
    }
    // The client secret of the pair is not asked for at all, under either
    // spelling: the workshop asks none and holds none (I-P15b).
    for name in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
    ] {
        assert!(!e.contains(name), "the name {name} must not be said: {e}");
    }
}

/// The same rule for either spelling of a pair: a sign-in file that stands
/// in the secrets under a new name is seen there too, so the same digest
/// does not count as applied: the run writes everything again and takes the
/// file out, under both spellings of the name.
#[test]
fn a_sign_in_file_under_the_new_spelling_is_taken_out_too() {
    let w = full_world();
    let again = applied_once(&w);
    again.answer(
        &["for f; do if [ -e", "INDUSTRY_ADAPTER_CLIENT_ID"],
        0,
        "/var/lib/industry-workshop/secrets/INDUSTRY_ADAPTER_CLIENT_ID\n",
    );
    let said = run(&again, &w).unwrap();
    assert!(
        !said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = again.ran();
    let take_new = position(
        &ran,
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_ADAPTER_CLIENT_ID \
         /var/lib/industry-workshop/secrets/.INDUSTRY_ADAPTER_CLIENT_ID.new",
    );
    let take_old = position(
        &ran,
        "rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID \
         /var/lib/industry-workshop/secrets/.INDUSTRY_GITHUB_CLIENT_ID.new",
    );
    let start = position(&ran, "systemctl restart industry-workshop.service");
    assert!(take_new < start && take_old < start, "{ran:#?}");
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
/// question about the container, in its words, and nothing is written there or
/// on the host's gate.
///
/// That is whether the workshop has its sockets.
#[test]
fn a_workshop_that_cannot_be_reached_stops_at_the_first_question() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    f.port().unreachable();
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the run must stop");
    };
    let says = "the workshop's container does not say whether the workshop has its sockets: \
                cannot reach the machine host";
    assert!(e.starts_with(says), "{e}");
    assert!(f.port().bodies().is_empty());
    assert_eq!(f.ran(), [""; 0]);

    // The host answers, and makes no container: nothing comes after that.
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    let fault = provision::Fault::Refused(provision::Refusal::Invalid, provision::Said::new("no"));
    f.port()
        .fail(provision::Op::Launch, provision::Times::Always, fault);
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("the run must stop");
    };
    assert!(e.starts_with("make the container workshop: "), "{e}");
    assert!(f.port().bodies().is_empty());
    let ran = f.ran();
    assert!(
        ran.len() == 1 && ran[0].starts_with("launch workshop"),
        "{ran:#?}"
    );
}

/// The container's checkout of the settings (tehas-app/tehas-industry#2923).
mod checkout {
    use super::*;
    use provision::Call;
    use std::process::{Command, Stdio};
    use tehas_ports::{ProjectName, Scope};

    const PAIR: &str = "/var/lib/industry-workshop/pull-adapter";

    /// A host with no container yet.
    fn first(w: &World) -> Fake {
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, w);
        f
    }

    /// A host whose container stands with a checkout at `container`, the
    /// host's own at `host`.
    fn standing(w: &World, host: &str, container: &str) -> Fake {
        let f = fake();
        host_answers(&f);
        fix_repo_answers(&f, w);
        made(&f);
        heads_are(&f, w, host, container);
        f.answer_after("pull --ff-only", &[&checkout_head()], host);
        f
    }

    /// The digest of a run that went to its end over `w`.
    fn whole_run(w: &World) -> String {
        let f = first(w);
        run(&f, w).unwrap();
        written_on_the_host(&f, w);
        f.input_of(APPLIED)
            .expect("the run records what it applied")
    }

    /// The workshop's start, after the pull of the settings.
    fn restarted_after_the_pull(f: &Fake) {
        let ran = f.ran();
        let pulled = position(&ran, "pull --ff-only");
        let restart = position(&ran, "systemctl restart industry-workshop.service");
        assert!(pulled < restart, "{ran:#?}");
    }

    fn gits(f: &Fake) -> Vec<String> {
        let ran = f.ran().into_iter();
        ran.filter(|l| l.contains("credential.helper")).collect()
    }

    /// One token that reads the files of the settings repository, on
    /// standard input to the two files git's helper reads, and git told to
    /// ask that helper and no other: gh is asked for nothing.
    #[test]
    fn the_first_clone_asks_the_helper_and_no_gh() {
        let w = full_world();
        let f = first(&w);
        run(&f, &w).unwrap();
        assert_eq!(
            f.app.borrow().minted(),
            [(Scope::Files, ProjectName::new("acme/settings"))]
        );
        assert_eq!(
            gits(&f),
            [format!(
                "{WITH_HELPER} clone --quiet --config remote.origin.pushurl=read-only \
                 https://github.com/acme/settings.git {CHECKOUT}.new"
            )]
        );
        let ran = f.ran();
        let cleared = position(&ran, &format!("rm -rf -- {CHECKOUT}.new"));
        let cloned = position(&ran, "clone --quiet --config");
        let in_place = position(&ran, &clone_in_place());
        assert!(cleared < cloned && cloned < in_place, "{ran:#?}");
        assert_eq!(
            f.input_of(&format!("{PAIR}/user")).unwrap(),
            "x-access-token\n"
        );
        let token = f.input_of(&format!("{PAIR}/token")).unwrap();
        assert!(token.starts_with(FILES_TOKEN), "{token}");
        for l in f.every_line() {
            assert!(!l.contains(FILES_TOKEN), "a token on a command line: {l}");
            assert!(!l.contains("gh auth"), "{l}");
        }
        for (argv, _) in f.adapter_lines() {
            assert!(!argv.iter().any(|w| w.contains(FILES_TOKEN)), "{argv:?}");
        }
    }

    /// One that 2.1 made is no other: it stands, and nothing is minted or
    /// written while it is at the host's commit and the pull's own files
    /// are there (the fake's tests of them pass).
    #[test]
    fn a_checkout_at_the_hosts_commit_is_kept_and_mints_nothing() {
        let w = full_world();
        let f = standing(&w, "aaaa", "aaaa");
        let said = run(&f, &w).unwrap();
        assert!(
            said.contains(&"the settings checkout: already there".to_owned()),
            "{said:#?}"
        );
        assert!(f.app.borrow().minted().is_empty());
        assert!(gits(&f).is_empty(), "{:#?}", gits(&f));
    }

    /// A checkout that 2.1 made stands at the host's commit, and its
    /// container holds no files of the settings pull's own: 2.1's pull kept
    /// its login elsewhere. The run writes them, a token that reads the
    /// settings' files, before the pull's timer and its first start, so the
    /// first pull of an upgrade from 2.1 finds its credential
    /// (tehas-app/tehas-industry#3171). Nothing is cloned or pulled for the
    /// checkout itself, and no token is on a command line.
    #[test]
    fn a_checkout_at_the_hosts_commit_gets_the_pulls_files_before_the_first_pull() {
        for missing in ["user", "token"] {
            let w = full_world();
            let f = standing(&w, "aaaa", "aaaa");
            f.answer(&[&format!("test -s {PAIR}/{missing}")], 1, "");
            let said = run(&f, &w).unwrap();
            assert!(
                said.contains(&"the settings checkout: already there".to_owned()),
                "{said:#?}"
            );
            assert_eq!(
                f.app.borrow().minted(),
                [(Scope::Files, ProjectName::new("acme/settings"))],
                "{missing}"
            );
            assert!(gits(&f).is_empty(), "{:#?}", gits(&f));
            assert_eq!(
                f.input_of(&format!("{PAIR}/user")).unwrap(),
                "x-access-token\n"
            );
            let token = f.input_of(&format!("{PAIR}/token")).unwrap();
            assert!(token.starts_with(FILES_TOKEN), "{token}");
            let ran = f.ran();
            let written = position(&ran, &format!("put workshop:{PAIR}/token"));
            let timer = position(&ran, "systemctl enable --now industry-workshop-pull.timer");
            let pulled = position(&ran, "systemctl start industry-workshop-pull.service");
            assert!(written < timer && timer < pulled, "{missing}: {ran:#?}");
            for l in f.every_line() {
                assert!(!l.contains(FILES_TOKEN), "a token on a command line: {l}");
            }
        }
    }

    /// Where the pull's files stand, the workshop keeps them fresh: a
    /// checkout at the host's commit mints nothing and writes neither. A
    /// token that cannot be had for files that are not there is said, and
    /// the run goes on: the workshop writes them once it serves.
    #[test]
    fn the_pulls_files_are_written_only_where_they_are_not_there() {
        let w = full_world();
        let f = standing(&w, "aaaa", "aaaa");
        f.answer(&[&format!("test -s {PAIR}/")], 0, "");
        run(&f, &w).unwrap();
        assert!(f.app.borrow().minted().is_empty());
        assert!(f.input_of(PAIR).is_none(), "the files were written again");

        let w = full_world();
        let f = standing(&w, "aaaa", "aaaa");
        f.answer(&[&format!("test -s {PAIR}/")], 1, "");
        *f.other_scope.borrow_mut() = Some(Scope::Read);
        let said = run(&f, &w).unwrap();
        assert!(
            said.iter()
                .any(|l| l.starts_with("the settings pull has no token")
                    && l.contains("is not used")),
            "{said:#?}"
        );
        assert!(
            f.input_of(PAIR).is_none(),
            "a token of another scope was written"
        );
        let ran = f.ran();
        assert!(
            ran.iter()
                .any(|l| l.contains("systemctl restart industry-workshop.service")),
            "the workshop still starts: {ran:#?}"
        );
    }

    /// After a change of the settings the same command brings the
    /// container's checkout along, never cloned again, and before the
    /// workshop starts again.
    #[test]
    fn a_checkout_behind_the_hosts_is_brought_forward() {
        let w = full_world();
        let f = standing(&w, "bbbb", "aaaa");
        run(&f, &w).unwrap();
        assert_eq!(f.app.borrow().minted().len(), 1);
        assert_eq!(
            gits(&f),
            [format!(
                "{WITH_HELPER} -C {CHECKOUT} pull --ff-only --quiet"
            )]
        );
        restarted_after_the_pull(&f);
    }

    /// A clone that was cut is no checkout: the workshop can not start on it,
    /// and no pull mends it. The run stops, names the folder and leaves it as
    /// it is.
    #[test]
    fn a_half_made_checkout_stops_the_run_by_name_and_is_left() {
        let w = full_world();
        let no_commit = standing(&w, "bbbb", "");
        no_commit.answer(&[&checkout_head()], 128, "");
        let no_files = standing(&w, "aaaa", "aaaa");
        no_files.answer(&[&format!("test -s {CHECKOUT}/industry.toml")], 1, "");
        for (f, why) in [
            (no_commit, "git names no commit".to_owned()),
            (
                no_files,
                format!("{CHECKOUT}/industry.toml is missing or empty"),
            ),
        ] {
            let got = run(&f, &w);
            let Err(Stop::Failed(e)) = got else {
                panic!("{why}: the run went on: {got:#?}");
            };
            assert!(e.contains(&format!("{CHECKOUT} in the workshop's")), "{e}");
            assert!(e.contains(&why), "{e}");
            assert!(f.app.borrow().minted().is_empty(), "{why}");
            let ran = f.ran();
            for word in [CHECKOUT, "systemctl"] {
                assert!(!ran.iter().any(|l| l.contains(word)), "{ran:#?}");
            }
        }
    }

    /// The run whose pull failed starts the workshop on the settings it had.
    /// So it records nothing as applied, and the next one starts the workshop
    /// again on what it pulled.
    #[test]
    fn the_run_after_a_pull_that_failed_puts_the_settings_in_force() {
        let w = full_world();
        let failed = standing(&w, "bbbb", "aaaa");
        failed.fail("pull --ff-only");
        run(&failed, &w).unwrap();
        written_on_the_host(&failed, &w);
        let again = standing(&w, "bbbb", "aaaa");
        if let Some(digest) = failed.input_of(APPLIED) {
            applied_is(&again, &digest);
        }
        run(&again, &w).unwrap();
        restarted_after_the_pull(&again);
        assert!(failed.input_of(APPLIED).is_none(), "a record was written");
        assert!(again.input_of(APPLIED).is_some());
    }

    /// A record of an earlier release may name settings the workshop never
    /// read, so a checkout that moved is put in force whatever it says.
    #[test]
    fn a_checkout_brought_forward_restarts_the_workshop_whatever_is_recorded() {
        let w = full_world();
        let digest = whole_run(&w);
        let f = standing(&w, "bbbb", "aaaa");
        applied_is(&f, &digest);
        run(&f, &w).unwrap();
        restarted_after_the_pull(&f);
    }

    /// A pull can end well at another commit than the host's: the checkout
    /// follows another repository, or is ahead. That is said, and the digest
    /// of the host's settings is not recorded for it.
    #[test]
    fn a_pull_that_ends_at_another_commit_is_said_and_not_recorded() {
        let w = full_world();
        let f = standing(&w, "bbbb", "aaaa");
        f.answer_after("pull --ff-only", &[&checkout_head()], "cccc");
        let said = run(&f, &w).unwrap();
        assert!(
            said.iter()
                .any(|l| l.contains("is at another commit than the host's")),
            "{said:#?}"
        );
        restarted_after_the_pull(&f);
        assert!(f.input_of(APPLIED).is_none(), "the record was written");
    }

    /// The unit of the pull gives git the words this command gives it, and
    /// the two variables, so what is held of one holds for both.
    #[test]
    fn the_pull_unit_asks_as_the_command_does() {
        let w = full_world();
        let f = standing(&w, "bbbb", "aaaa");
        run(&f, &w).unwrap();
        let unit = f
            .input_of("put workshop:/etc/systemd/system/industry-workshop-pull.service")
            .unwrap();
        let of = |start: &str| {
            let mut lines = unit.lines().filter_map(|l| l.strip_prefix(start));
            let one = lines.next().expect(start).replace('"', "");
            assert_eq!(lines.next(), None, "{start}");
            one
        };
        let line = gits(&f).concat();
        let (with, words) = line.split_once(": ").unwrap();
        assert_eq!(of("ExecStart="), format!("/usr/bin/{words}"));
        let variables = of("Environment=");
        for variable in variables.split(' ') {
            assert!(with.contains(&format!(" with {variable}")), "{variable}");
        }
        assert_eq!(variables.split(' ').count(), 2);
    }

    /// A workshop that 2.1 made, at the host's commit: no token is asked,
    /// and the next run gives it the helper and the unit that asks it, and
    /// starts the workshop that keeps the token. Its checkout is not touched.
    #[test]
    fn a_workshop_of_2_1_is_moved_over_by_the_next_run() {
        let w = full_world();
        let f = standing(&w, "aaaa", "aaaa");
        applied_is(&f, "the digest of 2.1");
        run(&f, &w).unwrap();
        assert!(f.app.borrow().minted().is_empty());
        assert_eq!(
            f.input_of("put workshop:/usr/local/bin/tehas-git-credential root:root 0755")
                .as_deref(),
            Some(include_str!(
                "../../../../vendor/tehas/host/sandbox/tehas-git-credential"
            ))
        );
        let ran = f.ran();
        let order = [
            "put workshop:/usr/local/bin/tehas-git-credential",
            "/etc/systemd/system/industry-workshop-pull.service",
            "systemctl daemon-reload",
            "systemctl enable --now industry-workshop-pull.timer",
            "systemctl restart industry-workshop.service",
        ]
        .map(|step| position(&ran, step));
        assert!(order.is_sorted(), "{order:?}: {ran:#?}");
        let touched = ran.iter().filter(|l| l.contains(CHECKOUT));
        let touched: Vec<_> = touched.filter(|l| !l.contains("put ")).collect();
        assert!(touched.is_empty(), "{touched:#?}");
    }

    /// The workshop runs on the checkout it has, so a token that is not
    /// given and a pull that fails are said and the run goes on.
    #[test]
    fn a_checkout_that_cannot_be_brought_forward_is_kept_and_said() {
        let w = full_world();
        let refused = standing(&w, "bbbb", "aaaa");
        *refused.app.borrow_mut() = tehas_ports::fake::World::new().named("acme/settings");
        let broken = standing(&w, "bbbb", "aaaa");
        broken.fail("pull --ff-only");
        for (f, why) in [
            (refused, "a token of the adapter's app for acme/settings"),
            (broken, "bring the settings checkout forward"),
        ] {
            let said = run(&f, &w).unwrap();
            assert!(
                said.iter().any(|l| l.contains("stays at the commit it has")
                    && l.contains(why)
                    && l.contains("wait a minute")),
                "{said:#?}"
            );
            position(&f.ran(), "systemctl restart industry-workshop.service");
        }
    }

    /// The workshop never starts without a checkout, so the run stops there
    /// and says so, whether the token or the clone is what failed.
    #[test]
    fn a_first_clone_that_fails_stops_the_run_and_says_why() {
        let w = full_world();
        let refused = first(&w);
        *refused.app.borrow_mut() = tehas_ports::fake::World::new().named("acme/settings");
        let broken = first(&w);
        broken.fail("clone --quiet --config");
        for (f, why) in [
            (refused, "a token of the adapter's app for acme/settings"),
            (broken, "clone the settings"),
        ] {
            let Err(Stop::Failed(e)) = run(&f, &w) else {
                panic!("{why}: the run went on");
            };
            assert!(e.contains("has no checkout of the settings"), "{e}");
            assert!(e.contains(why), "{e}");
            assert!(e.contains("wait a minute"), "{e}");
            assert!(!e.contains(FILES_TOKEN), "{e}");
            let ran = f.ran();
            for word in ["systemctl", "mv -T"] {
                assert!(!ran.iter().any(|l| l.contains(word)), "{ran:#?}");
            }
        }
    }

    #[test]
    fn a_token_of_another_project_or_scope_clones_nothing() {
        let w = full_world();
        let project = first(&w);
        *project.app.borrow_mut() = crate::common::fake::installed("acme/web");
        let scope = first(&w);
        *scope.other_scope.borrow_mut() = Some(Scope::Read);
        for (f, what) in [(project, "acme/web"), (scope, "Read")] {
            let Err(Stop::Failed(e)) = run(&f, &w) else {
                panic!("{what}: the run went on");
            };
            assert!(e.contains("is not used") && e.contains(what), "{e}");
            assert!(gits(&f).is_empty(), "{:#?}", gits(&f));
            assert!(f.input_of(PAIR).is_none(), "the token was written");
        }
    }

    /// The address is built from the repository's name, so every form git
    /// clones it by on the host ends as the one the helper answers for.
    #[test]
    fn every_form_of_the_settings_origin_clones_over_https() {
        for origin in [
            "https://github.com/acme/settings",
            "https://github.com/acme/settings.git/",
            "git@github.com:acme/settings",
            "ssh://git@github.com/acme/settings.git",
            "ssh://git@ssh.github.com:443/acme/settings.git",
        ] {
            let w = full_world();
            let f = first(&w);
            origin_is(&f, &w, origin);
            run(&f, &w).unwrap_or_else(|e| panic!("{origin}: {e:?}"));
            let git = gits(&f).concat();
            let url = format!("https://github.com/acme/settings.git {CHECKOUT}.new");
            assert!(git.ends_with(&url), "{origin}: {git}");
        }
    }

    /// Said without the address, which may hold a password.
    #[test]
    fn settings_of_another_host_are_78_before_any_step() {
        for origin in [
            "",
            "http://github.com/acme/settings.git",
            "https://someone:made-up-password@github.com/acme/settings.git",
            "https://github.com:443/acme/settings.git",
            "https://github.com/acme/settings/tree/main",
            "https://gitlab.com/acme/settings.git",
            "https://github.com.evil.example/acme/settings.git",
            "https://ssh.github.com.evil.example/acme/settings.git",
            "/srv/git/settings.git",
        ] {
            let w = full_world();
            let f = first(&w);
            origin_is(&f, &w, origin);
            let got = run(&f, &w);
            let Err(Stop::Settings(e)) = got else {
                panic!("{origin}: {got:?}");
            };
            assert!(e.contains("a repository on github.com"), "{e}");
            assert!(!e.contains("made-up-password"), "{e}");
            assert!(f.ran().is_empty(), "{origin}: {:#?}", f.ran());
        }
    }

    /// The words of the clone, given to the real git with the real helper
    /// and the two files as the run wrote them. The checkout 2.1 made names
    /// gh in its own config, which git never asks.
    #[test]
    fn git_asks_the_vendored_helper_for_its_one_origin_alone() {
        let w = full_world();
        let f = first(&w);
        run(&f, &w).unwrap();
        let dir = testing::TestDir::new("workshop-git-helper");
        for name in ["user", "token"] {
            let text = f.input_of(&format!("{PAIR}/{name}")).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        let helper = dir.join("helper");
        let text = f
            .input_of("put workshop:/usr/local/bin/tehas-git-credential")
            .unwrap();
        write_mode(&helper, &text, 0o755);
        let config = dir.join("gitconfig");
        std::fs::write(
            &config,
            "[credential]\n\thelper = \"!echo password=of-gh; echo username=gh; true\"\n",
        )
        .unwrap();
        let calls = f.port().calls();
        let words: Vec<String> = calls
            .iter()
            .find_map(|c| match c {
                Call::Exec(_, run, _) => {
                    let args = run.cmd.args();
                    (run.cmd.program() == "git" && args[0] == "-c").then(|| args[..4].to_vec())
                }
                _ => None,
            })
            .expect("the clone's words");
        let ask = |host: &str| {
            let words = words.iter().map(|a| {
                a.replace(
                    "/usr/local/bin/tehas-git-credential",
                    &helper.display().to_string(),
                )
            });
            let mut git = Command::new("git")
                .args(words)
                .args(["credential", "fill"])
                .env("GIT_CONFIG_GLOBAL", &config)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env_remove("GIT_ASKPASS")
                .env_remove("SSH_ASKPASS")
                .env("TEHAS_CREDENTIAL_DIR", dir.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let asked = format!("protocol=https\nhost={host}\n\n");
            std::io::Write::write_all(&mut git.stdin.take().unwrap(), asked.as_bytes()).unwrap();
            let out = git.wait_with_output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let token = f.input_of(&format!("{PAIR}/token")).unwrap();
        let said = ask("github.com");
        assert!(said.contains("username=x-access-token\n"), "{said}");
        assert!(said.contains(&format!("password={token}")), "{said}");
        assert_eq!(ask("github.com.evil.example"), "", "another host");
        std::fs::write(dir.join("token"), "").unwrap();
        assert_eq!(ask("github.com"), "", "no token");
    }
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
    changed_nothing(&third.ran());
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
    changed_nothing(&ran);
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
    changed_nothing(&f.ran());
}

mod fence;
mod mills;

/// What the workshop's container writes into the machine's rows file, where
/// the gateway reads whom it takes (tehas-app/tehas-industry#3113).
mod rows {
    use super::*;
    use provision::{FactoryPin, GuestPath, Listener, RowEntry, RowsDoc, read_rows, rows_file};
    use service_containers::workshop::{HOME, STATE};
    use settings::view::{Place, row_id};

    pub(super) const WEB: &str = "example-org/acme-web";
    pub(super) const API: &str = "example-org/acme-api";
    pub(super) const SETTINGS: &str = "acme/settings";
    /// The SHA-256 of no bytes.
    const NOTHING: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    pub(super) fn pin(c: char) -> String {
        c.to_string().repeat(64)
    }

    pub(super) fn id(repository: &str) -> String {
        row_id(Place::Workshop, repository).as_str().to_owned()
    }

    fn row(id: &str, place: &str, repository: &str, pin: String) -> RowEntry {
        RowEntry {
            id: id.to_owned(),
            place: place.to_owned(),
            repository: repository.to_owned(),
            spki: vec![pin],
        }
    }

    /// The machine's file as `init` leaves it: the listener's pin is `a`,
    /// the host's one row has `b` and a pair industry made has `c`.
    fn machines() -> RowsDoc {
        RowsDoc {
            listener: Listener {
                name: "adapter.industry.internal".to_owned(),
                port: 8481,
                addresses: vec!["192.0.2.1".to_owned()],
                spki: vec![pin('a')],
            },
            also: Vec::new(),
            rows: vec![row("0000abcd", "host", SETTINGS, pin('b'))],
            factories: vec![FactoryPin {
                factory: "acme-web".to_owned(),
                spki: vec![pin('c')],
            }],
        }
    }

    /// A host whose machine has its rows, and whose workshop shows the two
    /// factories acme-web and acme-api.
    pub(super) fn rows_world() -> World {
        let mut secrets = all_secrets();
        secrets.push(("INDUSTRY_MCP_KEY_ACME_API", format!("{MCP_KEY}-api")));
        let pairs: Vec<(&str, &str)> = secrets.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let w = world(true, &pairs);
        let api = w.repo.join("factories/acme-api");
        copy(&w.repo.join("factories/acme-web"), &api);
        for file in ["instance.env", "millwright.env"] {
            let text = std::fs::read_to_string(api.join(file)).unwrap();
            std::fs::write(api.join(file), text.replace("acme-web", "acme-api")).unwrap();
        }
        let toml = w.repo.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let shown = "factories = [\"acme-web\"]";
        assert!(text.contains(shown));
        let both = "factories = [\"acme-web\", \"acme-api\"]";
        std::fs::write(&toml, text.replace(shown, both)).unwrap();
        let tag = provision::parse_pin(provision::ADAPTER_PIN).unwrap().tag;
        let programs = w.l.root.join("usr/local/lib/industry/adapter").join(tag);
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::write(programs.join("tehas-adapter"), "the adapter host").unwrap();
        let s = settings::load(&w.repo).unwrap();
        provision::change_rows(&w.l, &s, |_| Ok(machines())).unwrap();
        w
    }

    /// The container answers `pin` for the certificate of `repository`.
    pub(super) fn pin_is(f: &Fake, repository: &str, pin: &str) {
        pin_says(f, repository, 0, &format!("SHA256(stdin)= {pin}\n"));
    }

    /// The container ends with `code` and prints `said` for that question.
    fn pin_says(f: &Fake, repository: &str, code: i32, said: &str) {
        let cert = format!("/etc/industry/adapter/{}/client.pem", id(repository));
        let ask = format!("exec workshop: sh -c openssl x509 -pubkey -noout -in {cert}");
        f.answer(&[&ask], code, said);
    }

    /// What a run with rows is answered beyond the rest.
    fn rows_answers(f: &Fake, w: &World) {
        fix_repo_answers(f, w);
        f.answer(&[&as_millwright("id -u")], 0, "990\n");
        f.answer(&["exec workshop: id -u workshop-agent"], 0, "991\n");
        pin_is(f, WEB, &pin('d'));
        pin_is(f, API, &pin('e'));
        pin_is(f, SETTINGS, &pin('f'));
        for (n, r) in (2001..).zip([WEB, API, SETTINGS, BACKLOG, PARTS]) {
            let user = format!("tehas-ad-{}", id(r));
            f.answer(
                &[&format!("getent passwd {user}")],
                0,
                &format!("{user}:x:{n}:{n}::/nonexistent:/usr/sbin/nologin\n"),
            );
        }
    }

    /// A host with no container yet.
    pub(super) fn first(w: &World) -> Fake {
        let f = fake();
        fresh(&f);
        rows_answers(&f, w);
        f
    }

    /// The same container at the next run, with every file `before` put
    /// into it.
    pub(super) fn next(before: &Fake, w: &World) -> Fake {
        written_on_the_host(before, w);
        after(before, w)
    }

    /// The same, where an earlier run wrote the host's own files.
    pub(super) fn after(before: &Fake, w: &World) -> Fake {
        after_without(before, w, "")
    }

    /// The same, without the container's file `gone`.
    pub(super) fn after_without(before: &Fake, w: &World, gone: &str) -> Fake {
        let f = fake();
        host_answers(&f);
        rows_answers(&f, w);
        made(&f);
        for (_, path, bytes) in before.port().bodies() {
            if path.as_str() == gone {
                continue;
            }
            f.seed(ON, path.as_str(), &String::from_utf8(bytes).unwrap());
        }
        f
    }

    fn bytes(w: &World) -> Vec<u8> {
        std::fs::read(rows_file(&w.l)).unwrap()
    }

    /// The words systemd was given of the rows' units.
    fn told(f: &Fake) -> Vec<String> {
        let units = f.ran().into_iter();
        units
            .filter(|l| l.contains("systemctl") && l.contains("industry-adapter@"))
            .map(|l| l.replace("exec workshop: ", ""))
            .collect()
    }

    #[test]
    fn the_machines_file_learns_the_pins_of_the_containers_rows_and_only_theirs() {
        let w = rows_world();
        // The container's own file names a row of no settings and forty pins
        // more for a row it has.
        let many: Vec<String> = (0..40).map(|n| format!("\"{n:064x}\"")).collect();
        let f = first(&w);
        f.seed(
            ON,
            "/etc/industry/adapter/rows.json",
            &format!(
                "{{\"rows\": [{{\"id\": \"{}\", \"spki\": [{}]}}, \
                 {{\"id\": \"99999999\", \"spki\": [\"{}\"]}}]}}",
                id(WEB),
                many.join(","),
                pin('9')
            ),
        );
        run(&f, &w).unwrap();
        let mut want = machines();
        want.rows.push(row(&id(WEB), "workshop", WEB, pin('d')));
        want.rows.push(row(&id(API), "workshop", API, pin('e')));
        want.rows
            .push(row(&id(SETTINGS), "workshop", SETTINGS, pin('f')));
        assert_eq!(read_rows(&w.l).unwrap().unwrap(), want);
    }

    /// Root in the container answers for each certificate.
    #[test]
    fn the_certificates_of_the_container_are_read_by_root() {
        let w = rows_world();
        let f = first(&w);
        run(&f, &w).unwrap();
        let asked = f.asked().into_iter();
        let reads: Vec<String> = asked.filter(|l| l.contains("x509 -pubkey")).collect();
        assert_eq!(reads.len(), 3, "one question for a row: {reads:#?}");
        for line in &reads {
            assert!(line.starts_with("exec workshop: sh -c "), "{line}");
        }
    }

    /// The gateway would refuse the whole file, and not start on it.
    #[test]
    fn a_pin_that_stands_elsewhere_is_never_written() {
        let w = rows_world();
        let mut s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
        let web = s.settings.factories.get_mut("acme-web").unwrap();
        web.adapter_spki = vec![[0x77; 32]];
        let before = bytes(&w);
        for (whose, pin) in [
            ("a factory's, of the settings", pin('7')),
            ("the listener's", pin('a')),
            ("the host's row's", pin('b')),
            ("the pair industry made", pin('c')),
            ("the workshop's other row's", pin('d')),
        ] {
            let f = first(&w);
            pin_is(&f, API, &pin);
            let got = create(&f, &w, &s, &mut |_| {});
            let Err(Stop::Failed(e)) = got else {
                panic!("{whose}: {got:?}");
            };
            assert!(e.contains(API), "{whose}: the row is not named: {e}");
            assert_eq!(bytes(&w), before, "{whose}: the file moved");
            assert!(told(&f).is_empty(), "{whose}: {:?}", told(&f));
        }
    }

    #[test]
    fn a_container_made_anew_leaves_no_old_pin() {
        let w = rows_world();
        run(&first(&w), &w).unwrap();
        assert!(String::from_utf8(bytes(&w)).unwrap().contains(&pin('d')));
        let f = first(&w);
        pin_is(&f, WEB, &pin('1'));
        pin_is(&f, API, &pin('2'));
        run(&f, &w).unwrap();
        let mut want = machines();
        want.rows.push(row(&id(WEB), "workshop", WEB, pin('1')));
        want.rows.push(row(&id(API), "workshop", API, pin('2')));
        want.rows
            .push(row(&id(SETTINGS), "workshop", SETTINGS, pin('f')));
        assert_eq!(read_rows(&w.l).unwrap().unwrap(), want);
    }

    /// The pins of a container that is gone go before the new one is begun,
    /// so a run that stops later leaves none of them. A host that cannot say
    /// whether the container is there keeps them.
    #[test]
    fn the_pins_of_a_gone_container_go_before_the_first_step() {
        let w = rows_world();
        run(&first(&w), &w).unwrap();
        let stood = bytes(&w);
        let f = first(&w);
        let no_answer = Fault::Unreachable(Said::new("no answer"));
        f.port().exists_as(&Target::Service(ON), Err(no_answer));
        f.fail("apt-get update");
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
        assert_eq!(bytes(&w), stood, "an error took the pins out");
        // The first step of all, and one after the container is made.
        for made in [false, true] {
            std::fs::write(rows_file(&w.l), &stood).unwrap();
            let f = first(&w);
            if made {
                f.fail("apt-get update");
            } else {
                let no_answer = Fault::Unreachable(Said::new("no answer"));
                f.port().fail(Op::Launch, Times::Always, no_answer);
            }
            assert!(matches!(run(&f, &w), Err(Stop::Failed(_))), "{made}");
            let there = f.ran().iter().any(|l| l.contains("start workshop"));
            assert_eq!(there, made, "{:#?}", f.ran());
            assert_eq!(read_rows(&w.l).unwrap().unwrap(), machines(), "{made}");
        }
    }

    /// The workshop's own pull gets its token on the settings repository's
    /// row, so the gateway is told of that one too, and its host, alone of
    /// them all, that it may ask the files reads.
    #[test]
    fn the_settings_row_of_the_workshop_is_written_and_told_what_it_is() {
        let w = rows_world();
        let f = first(&w);
        // Spelled as the remote of the checkout, whatever its case.
        origin_is(&f, &w, "https://github.com/Acme/Settings.git");
        run(&f, &w).unwrap();
        let rows = read_rows(&w.l).unwrap().unwrap().rows;
        let want = row(&id(SETTINGS), "workshop", "Acme/Settings", pin('f'));
        assert_eq!(rows.last(), Some(&want), "{rows:#?}");
        for (repository, files) in [(WEB, false), (API, false), (SETTINGS, true)] {
            let unit = format!("industry-adapter@{}.service", id(repository));
            assert!(told(&f).iter().any(|l| l.contains(&unit)), "{:?}", told(&f));
            let text = f
                .input_of(&format!("put workshop:/etc/systemd/system/{unit} "))
                .unwrap();
            let line = "\nEnvironment=TEHAS_ADAPTER_FOR=files\n";
            assert_eq!(text.contains(line), files, "{repository}: {text}");
        }
    }

    /// The host of each project's row is told the uid of that factory's
    /// sessions, and finds the folder it binds their socket in when it starts:
    /// its own, that their group alone passes through and can not list. The
    /// settings repository's row has neither.
    #[test]
    fn the_rows_of_the_projects_bind_the_agents_socket_and_the_settings_row_does_not() {
        let w = rows_world();
        let f = first(&w);
        // Spelled as the remote of the checkout, whatever its case.
        origin_is(&f, &w, "https://github.com/Acme/Settings.git");
        run(&f, &w).unwrap();
        let ran = f.ran();
        for (repository, uid, mill) in [
            (WEB, 3001, "mill-96de3724"),
            (API, 3002, "mill-e3ac557f"),
            (SETTINGS, 0, ""),
        ] {
            let agent = !mill.is_empty();
            let id = id(repository);
            let unit = format!("industry-adapter@{id}.service");
            let text = f
                .input_of(&format!("put workshop:/etc/systemd/system/{unit} "))
                .unwrap();
            for line in [
                format!("\nReadWritePaths=/var/lib/tehas/{id}/agent\n"),
                format!("\nEnvironment=TEHAS_ADAPTER_AGENT_UID={uid}\n"),
            ] {
                assert_eq!(text.contains(&line), agent, "{repository}: {text}");
            }
            let user = format!("tehas-ad-{id}");
            let make = format!(
                "exec workshop: install -d -m 0710 -o {user} -g {mill} /var/lib/tehas/{id}/agent"
            );
            let made = ran.iter().position(|l| *l == make);
            assert_eq!(made.is_some(), agent, "{repository}: {ran:#?}");
            let start = format!("systemctl enable --now {unit}");
            let start = ran
                .iter()
                .position(|l| l.contains(&start))
                .expect("a start");
            assert!(made.is_none_or(|made| made < start), "{repository}");
        }
    }

    /// The hosts of the project rows admit the user of that factory's sessions
    /// on the agent's socket, never the workshop's: the login stays the
    /// workshop's user, whose sockets no session's user can open.
    #[test]
    fn the_agents_uid_opens_no_other_socket() {
        let w = rows_world();
        let f = first(&w);
        origin_is(&f, &w, "https://github.com/Acme/Settings.git");
        run(&f, &w).unwrap();
        for (repository, uid) in [(WEB, 3001), (API, 3002)] {
            let unit = format!("industry-adapter@{}.service", id(repository));
            let text = f
                .input_of(&format!("put workshop:/etc/systemd/system/{unit} "))
                .unwrap();
            assert!(
                text.contains(&format!("\nEnvironment=TEHAS_ADAPTER_AGENT_UID={uid}\n")),
                "{text}"
            );
            assert!(
                text.contains("\nEnvironment=TEHAS_ADAPTER_LOGIN_UID=990\n"),
                "{text}"
            );
        }
    }

    /// The repositories of the rows of the workshop, as the gateway's file
    /// has them, each with one pin.
    fn repositories(w: &World) -> Vec<String> {
        let mut rows = read_rows(&w.l).unwrap().unwrap().rows;
        rows.retain(|r| r.place == "workshop");
        assert!(rows.iter().all(|r| r.spki.len() == 1), "{rows:#?}");
        rows.into_iter().map(|r| r.repository).collect()
    }

    /// A create says first when a public and a private repository share the
    /// workshop, by the words of the doctor, and nothing of it otherwise.
    #[test]
    fn a_create_says_when_public_and_private_share_the_workshop() {
        let w = rows_world();
        for (public, says) in [(vec![WEB], true), (vec![WEB, API], false), (vec![], false)] {
            let f = first(&w);
            f.shown
                .replace(public.iter().map(|r| (*r).to_owned()).collect());
            let said = run(&f, &w).unwrap();
            let shared = format!(
                "public and private repositories share the workshop: {WEB} public, {API} private. "
            );
            let at = said.iter().position(|l| l.starts_with(&shared));
            assert_eq!(at, says.then_some(0), "{public:?}: {said:#?}");
        }
    }

    /// The unit of each factory that `[workshop] factories` names shows a
    /// session that factory's settings, read only, and nothing else of the
    /// settings. The folder they are shown in is empty otherwise. The units of
    /// a factory taken off the list go with the next create, and come with it
    /// for one put on it.
    #[test]
    fn a_session_is_shown_the_settings_of_its_workshops_own_factories() {
        const CLONE: &str = "/var/lib/industry-workshop/settings/factories";
        let shows = |f: &Fake| -> Vec<String> {
            let of = |id: &str| {
                let unit = format!("put workshop:/etc/systemd/system/industry-agent-{id}@.service");
                let text = f.input_of(&format!("{unit} "))?;
                let own = f.input_of(&format!("{unit}.d/settings.conf "));
                let text = format!("{text}{}", own.unwrap_or_default());
                let empty = format!("TemporaryFileSystem=/var/lib/industry-mills/{id}/settings:ro");
                assert!(text.lines().any(|l| l == empty), "{text}");
                let of_settings = |l: &&str| !l.starts_with('#') && l.contains(CLONE);
                let lines = text.lines().filter(of_settings);
                Some(lines.map(str::to_owned).collect::<Vec<_>>())
            };
            let both = ["96de3724", "e3ac557f"].into_iter();
            both.filter_map(of).flatten().collect()
        };
        let line = |f: &str| {
            let shown = format!(
                "/var/lib/industry-mills/{}/settings",
                port_site::sites::mill_id(f)
            );
            format!("BindReadOnlyPaths=-{CLONE}/{f}:{shown}/{f}")
        };
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        assert_eq!(shows(&before), [line("acme-web"), line("acme-api")]);
        let toml = w.repo.join("industry.toml");
        let both = std::fs::read_to_string(&toml).unwrap();
        let one = both.replace("[\"acme-web\", \"acme-api\"]", "[\"acme-web\"]");
        assert_ne!(one, both);
        std::fs::write(&toml, one).unwrap();
        let f = next(&before, &w);
        run(&f, &w).unwrap();
        assert_eq!(shows(&f), [line("acme-web")]);
        std::fs::write(&toml, both).unwrap();
        let f = after(&f, &w);
        run(&f, &w).unwrap();
        assert_eq!(shows(&f), [line("acme-web"), line("acme-api")]);
    }

    /// The row of `repo` is gone whole: its `pin` from the gateway's file, and
    /// its host, unit, certificate and sockets from the container.
    fn is_gone(w: &World, f: &Fake, repo: &str, pin: &str) {
        let file = String::from_utf8(bytes(w)).unwrap();
        assert!(!file.contains(pin), "the pin was kept");
        let gone = id(repo);
        let inside = f.input_of("put workshop:/etc/industry/adapter/rows.json ");
        assert!(!inside.unwrap().contains(&gone));
        let down = format!("systemctl disable --now industry-adapter@{gone}.service");
        assert_eq!(told(f), [down]);
        let ran = f.ran();
        let rows = "rm -rf -- /etc/systemd/system/industry-adapter@";
        let clear = ran.iter().find(|l| l.contains(rows));
        for path in [
            format!("/etc/systemd/system/industry-adapter@{gone}.service"),
            format!("/etc/industry/adapter/{gone}"),
            format!("/var/lib/tehas/{gone}"),
            format!("/etc/tehas/instances/{gone}"),
        ] {
            let held = |l: &String| l.split(' ').any(|word| word == path);
            assert!(clear.is_some_and(held), "{path}: {ran:#?}");
        }
    }

    /// A row whose setting is gone goes whole: a factory taken out of
    /// `[workshop] factories` has its pin taken from the gateway's file, and
    /// its host, unit, certificate and sockets from the container.
    #[test]
    fn a_row_goes_with_the_setting_that_names_it() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        assert_eq!(repositories(&w), [WEB, API, SETTINGS]);
        let toml = w.repo.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let both = "factories = [\"acme-web\", \"acme-api\"]";
        assert!(text.contains(both));
        std::fs::write(&toml, text.replace(both, "factories = [\"acme-web\"]")).unwrap();
        let f = next(&before, &w);
        run(&f, &w).unwrap();
        assert_eq!(repositories(&w), [WEB, SETTINGS]);
        is_gone(&w, &f, API, &pin('e'));
    }

    pub(super) const BACKLOG: &str = "acme/backlog";
    const PARTS: &str = "acme/parts";

    /// The factories' `millwright.env`, each with `lines` after its own.
    pub(super) fn millwright_says(w: &World, web: &str, api: &str) {
        for (factory, lines) in [("acme-web", web), ("acme-api", api)] {
            let at = w.repo.join(format!("factories/{factory}/millwright.env"));
            std::fs::write(at, format!("MW_FACTORY={factory}\n{lines}")).unwrap();
        }
    }

    /// One row for each repository that a setting names, once whichever
    /// factory names it and however it is spelled. One that has a row
    /// already, as a factory's own or the settings', gets no second.
    #[test]
    fn each_repository_the_millwright_names_has_one_row() {
        let w = rows_world();
        millwright_says(
            &w,
            "MW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"web=example-org/acme-web host=- parts=acme/parts\"\n",
            "MW_BACKLOG=Acme/Backlog\nMW_COMPONENTS='api=Example-Org/ACME-API conf=acme/settings'\n",
        );
        let f = first(&w);
        pin_is(&f, BACKLOG, &pin('1'));
        pin_is(&f, PARTS, &pin('2'));
        run(&f, &w).unwrap();
        assert_eq!(repositories(&w), [WEB, API, SETTINGS, BACKLOG, PARTS]);
        let inside = f.input_of("put workshop:/etc/industry/adapter/rows.json ");
        for repository in [BACKLOG, PARTS] {
            let (id, inside) = (id(repository), inside.as_ref().unwrap());
            assert!(inside.contains(&id), "{repository}: {inside}");
            let unit = format!("industry-adapter@{id}.service");
            let text = f
                .input_of(&format!("put workshop:/etc/systemd/system/{unit} "))
                .unwrap();
            assert!(text.contains(&format!("\nEnvironment=TEHAS_REPO={repository}\n")));
            // The backlog is both factories', so its host lets in no session.
            let lets_in = text.contains("\nEnvironment=TEHAS_ADAPTER_AGENT_UID=3001\n");
            assert_eq!(lets_in, repository == PARTS, "{repository}: {text}");
            assert_eq!(text.contains("AGENT_UID"), lets_in, "{repository}: {text}");
            assert!(!text.contains("TEHAS_ADAPTER_FOR"), "{repository}: {text}");
            assert!(told(&f).contains(&format!("systemctl enable --now {unit}")));
        }
    }

    /// A row whose setting is gone goes whole: its pin from the gateway's
    /// file, and its host, unit, certificate and sockets from the container.
    #[test]
    fn a_row_goes_with_the_millwright_setting_that_names_it() {
        let w = rows_world();
        let named = "MW_BACKLOG=acme/backlog\nMW_COMPONENTS=parts=acme/parts\n";
        millwright_says(&w, named, "");
        let answers = |f: Fake| {
            pin_is(&f, BACKLOG, &pin('1'));
            pin_is(&f, PARTS, &pin('2'));
            f
        };
        let before = answers(first(&w));
        run(&before, &w).unwrap();
        assert_eq!(repositories(&w), [WEB, API, SETTINGS, BACKLOG, PARTS]);
        millwright_says(&w, "MW_COMPONENTS=parts=acme/parts\n", "");
        let f = answers(next(&before, &w));
        run(&f, &w).unwrap();
        assert_eq!(repositories(&w), [WEB, API, SETTINGS, PARTS]);
        is_gone(&w, &f, BACKLOG, &pin('1'));
    }

    /// A value the verbs refuse names nothing, and the create says which
    /// file it is and goes on.
    #[test]
    fn a_value_that_does_not_read_gives_no_row_and_is_said() {
        let w = rows_world();
        millwright_says(&w, "MW_BACKLOG=backlog\n", "MW_COMPONENTS=acme/parts\n");
        let said = run(&first(&w), &w).unwrap();
        assert_eq!(repositories(&w), [WEB, API, SETTINGS]);
        for (factory, setting) in [("acme-web", "MW_BACKLOG"), ("acme-api", "MW_COMPONENTS")] {
            let at = format!("factories/{factory}/millwright.env: {setting} ");
            assert!(said.iter().any(|l| l.starts_with(&at)), "{at}: {said:#?}");
        }
    }

    /// A container whose hosts run on units without the agent's lines: the
    /// rows that get them are restarted, the settings repository's is not.
    #[test]
    fn a_row_that_gets_the_agents_socket_is_restarted() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        let f = next(&before, &w);
        for repository in [WEB, API, SETTINGS] {
            let path = format!(
                "/etc/systemd/system/industry-adapter@{}.service",
                id(repository)
            );
            let text = before.input_of(&format!("put workshop:{path} ")).unwrap();
            let of_agent = |l: &&str| !l.ends_with("/agent") && !l.contains("AGENT_UID");
            let text: Vec<&str> = text.lines().filter(of_agent).collect();
            f.seed(ON, &path, &format!("{}\n", text.join("\n")));
        }
        run(&f, &w).unwrap();
        let restarted = |r: &str| {
            let line = format!("systemctl restart industry-adapter@{}.service", id(r));
            told(&f).contains(&line)
        };
        assert_eq!([WEB, API, SETTINGS].map(restarted), [true, true, false]);
    }

    /// A row that starts finds its pin with the gateway: a start that fails
    /// comes after the write.
    #[test]
    fn the_pins_stand_before_a_row_starts() {
        let w = rows_world();
        let f = first(&w);
        f.fail("systemctl enable --now industry-adapter@");
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
        let rows = read_rows(&w.l).unwrap().unwrap().rows;
        assert_eq!(rows.len(), 4, "{rows:?}");
    }

    /// A pin that cannot be read is no reason to take one away: the run
    /// stops with the row's name, and the gateway's file and the container's
    /// rows stay as they were. The digest of nothing is what the question
    /// prints where openssl read no certificate, and is no pin.
    #[test]
    fn a_row_with_no_pin_to_read_stops_the_run_before_the_file() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        let stood = bytes(&w);
        for (code, said) in [
            (124, String::new()),
            (0, "no pin at all".to_owned()),
            (0, format!("SHA256(stdin)= {NOTHING}")),
        ] {
            for repository in [WEB, SETTINGS] {
                let f = next(&before, &w);
                pin_says(&f, repository, code, &said);
                let got = run(&f, &w);
                let Err(Stop::Failed(e)) = got else {
                    panic!("{repository}, {said:?}: {got:?}");
                };
                assert!(e.contains(repository), "the row is not named: {e}");
                assert_eq!(bytes(&w), stood, "{repository}, {said:?}: the file moved");
                assert!(told(&f).is_empty(), "{:?}", told(&f));
                let puts = f.port().bodies();
                assert!(puts.is_empty(), "{} files were written", puts.len());
            }
        }
    }

    #[test]
    fn a_changed_certificate_restarts_its_row() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        let stood = bytes(&w);
        // Nothing changed: the same file, and no word to systemd.
        let again = next(&before, &w);
        run(&again, &w).unwrap();
        assert_eq!(bytes(&w), stood);
        assert!(told(&again).is_empty(), "{:?}", told(&again));
        // A new key under the same unit: its row reads it at a restart.
        let renewed = next(&before, &w);
        pin_is(&renewed, WEB, &pin('1'));
        run(&renewed, &w).unwrap();
        let restart = format!("systemctl restart industry-adapter@{}.service", id(WEB));
        assert!(told(&renewed).contains(&restart), "{:?}", told(&renewed));
        let rows = read_rows(&w.l).unwrap().unwrap().rows;
        assert_eq!(rows[1].spki, [pin('1')], "one pin for a row");
    }

    /// One row's pair as files of this host. The questions and the making
    /// are the words of a create, run for real in a folder here.
    struct Pair {
        dir: testing::TestDir,
        probe: String,
        make: String,
    }

    impl Pair {
        /// The folder as a release before 2.2.0-beta.1 leaves it: a pair
        /// with no name. `made` is a run that made every certificate.
        fn before(made: &Fake) -> Pair {
            let dir = testing::TestDir::new("workshop-row-pair");
            let at = format!("/etc/industry/adapter/{}/client.pem", id(WEB));
            let line = |lines: Vec<String>, has: &str| {
                let of_row = |l: &&String| l.contains(has) && l.contains(&at);
                let line = lines.iter().find(of_row).expect(has);
                line.strip_prefix("exec workshop: sh -c ").unwrap().replace(
                    &format!("/etc/industry/adapter/{}", id(WEB)),
                    &dir.path().display().to_string(),
                )
            };
            let pair = Pair {
                probe: line(made.asked(), "-checkend"),
                make: line(made.ran(), "openssl req"),
                dir,
            };
            let (cert, key) = (pair.at("client.pem"), pair.at("client.key"));
            let old = provision::cert_make(&cert, &key, &id(WEB), "0600", None, None);
            assert!(sh(&old).0, "the pair of before did not make");
            pair
        }

        fn at(&self, name: &str) -> String {
            self.dir.join(name).display().to_string()
        }

        fn stands(&self) -> bool {
            sh(&self.probe).0
        }

        fn pin(&self) -> String {
            let (ok, said) = sh(&provision::cert_pin(&self.at("client.pem")));
            assert!(ok, "{said}");
            provision::pin_of(said.trim()).expect("a pin")
        }

        /// What a create makes of the pair, and the container's answers of
        /// it to that create. Whether it was made anew.
        fn meets(&self, f: &Fake) -> bool {
            let stands = self.stands();
            if !stands {
                assert!(sh(&self.make).0, "the pair did not make");
            }
            let cert = format!("/etc/industry/adapter/{}/client.pem", id(WEB));
            f.answer(&["-checkend", &cert], i32::from(!stands), "");
            pin_is(f, WEB, &self.pin());
            !stands
        }
    }

    fn sh(line: &str) -> (bool, String) {
        let mut run = std::process::Command::new("sh");
        let out = run.args(["-c", line]).output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        (out.status.success(), said)
    }

    /// How often a run made the certificate of `repository`.
    fn makings(f: &Fake, repository: &str) -> usize {
        let cert = format!("/etc/industry/adapter/{}/client.pem", id(repository));
        let ran = f.ran().into_iter();
        ran.filter(|l| l.contains("openssl req") && l.contains(&cert))
            .count()
    }

    fn web_pins(w: &World) -> Vec<String> {
        let rows = read_rows(&w.l).unwrap().unwrap().rows;
        let web = rows.into_iter().find(|r| r.id == id(WEB));
        web.expect("the row").spki
    }

    /// A pair of a release before this one is made anew once, with a key of
    /// its own. The gateway's file has its pin, its row is restarted, and
    /// the next run writes nothing and tells no row anything.
    #[test]
    fn a_pair_without_its_name_is_made_anew_once() {
        let w = rows_world();
        let made = first(&w);
        run(&made, &w).unwrap();
        let pair = Pair::before(&made);
        let old = pair.pin();
        // The container of before, whose files name the old pin.
        let before = first(&w);
        pin_is(&before, WEB, &old);
        run(&before, &w).unwrap();
        assert_eq!(web_pins(&w), [old.as_str()]);
        let moved = next(&before, &w);
        assert!(pair.meets(&moved), "the pair of before was kept");
        run(&moved, &w).unwrap();
        let new = pair.pin();
        assert_ne!(new, old, "the key is the one of before");
        assert_eq!(makings(&moved, WEB), 1);
        assert_eq!(web_pins(&w), [new.as_str()]);
        let restart = format!("systemctl restart industry-adapter@{}.service", id(WEB));
        assert!(told(&moved).contains(&restart), "{:?}", told(&moved));
        let stood = bytes(&w);
        let again = after(&moved, &w);
        assert!(!pair.meets(&again), "a pair with its name was made anew");
        run(&again, &w).unwrap();
        assert_eq!(pair.pin(), new);
        assert_eq!(bytes(&w), stood);
        changed_nothing(&again.ran());
    }

    /// A making cut between its two files is made again, and a run cut
    /// between the pair and the rows file is finished by the next one, with
    /// the pair that stands.
    #[test]
    fn a_run_cut_between_the_pair_and_the_rows_is_finished_by_the_next() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        let pair = Pair::before(&before);
        let (cut, _) = pair.make.rsplit_once(" && mv ").unwrap();
        assert!(sh(cut).0);
        assert!(!pair.stands(), "half a pair was kept");
        let stood = bytes(&w);
        let stopped = next(&before, &w);
        assert!(pair.meets(&stopped));
        pin_says(&stopped, WEB, 124, "");
        assert!(matches!(run(&stopped, &w), Err(Stop::Failed(_))));
        assert_eq!(makings(&stopped, WEB), 1);
        assert_eq!(bytes(&w), stood, "the rows moved");
        let new = pair.pin();
        let healed = after(&before, &w);
        assert!(!pair.meets(&healed), "the pair was made twice");
        run(&healed, &w).unwrap();
        assert_eq!(web_pins(&w), [new]);
        let restart = format!("systemctl restart industry-adapter@{}.service", id(WEB));
        assert!(told(&healed).contains(&restart), "{:?}", told(&healed));
    }

    /// A key that is not the certificate's makes no pair, whichever of the
    /// two files is the newer one: a making cut between its two files over a
    /// certificate that is good by itself is made again.
    #[test]
    fn a_certificate_without_its_own_key_is_made_anew() {
        let w = rows_world();
        let made = first(&w);
        run(&made, &w).unwrap();
        let pair = Pair::before(&made);
        let key = pair.dir.join("client.key");
        let (cut, _) = pair.make.rsplit_once(" && mv ").unwrap();
        for key_stands in [false, true] {
            assert!(sh(&pair.make).0);
            assert!(pair.stands(), "a whole pair was made anew");
            let (pin, old) = (pair.pin(), std::fs::read(&key).unwrap());
            if !key_stands {
                std::fs::remove_file(&key).unwrap();
            }
            assert!(sh(cut).0);
            assert_eq!(pair.pin(), pin, "the cut reached the certificate");
            assert!(!pair.stands(), "a newer key was kept");
            assert!(pair.meets(&next(&made, &w)));
            assert!(pair.stands(), "the pair was not made whole");
            for (what, text) in [("an older key", old), ("no key", Vec::new())] {
                std::fs::write(&key, text).unwrap();
                assert!(!pair.stands(), "{what} was kept");
            }
        }
    }

    /// The folders and the pairs of the rows under a folder of this host:
    /// what a create asks and does of them, run for real and in its order.
    struct Ground {
        dir: testing::TestDir,
        /// Whether it is a question, and its words.
        calls: Vec<(bool, Vec<String>)>,
    }

    impl Ground {
        /// `made` is a run that made all of it.
        fn of(made: &Fake) -> Ground {
            let dir = testing::TestDir::new("workshop-rows-ground");
            std::fs::create_dir(dir.join("etc")).unwrap();
            let here = dir.join("etc/industry").display().to_string();
            let mut calls = Vec::new();
            for call in made.port().calls() {
                let provision::Call::Exec(_, run, _) = &call else {
                    continue;
                };
                let mut words = vec![run.cmd.program().to_owned()];
                words.extend(run.cmd.args().iter().cloned());
                let line = words.join(" ");
                if !line.contains("/etc/industry") || line.contains("dgst") {
                    continue;
                }
                // What this run makes is its own, as a create's is root's.
                let owner = " -o root -g root";
                assert_eq!(line.contains("install -d"), line.contains(owner), "{line}");
                if words[0] == "install" {
                    words.retain(|w| !["-o", "-g", "root"].contains(&w.as_str()));
                }
                let words = words.iter().map(|w| w.replace(owner, ""));
                let words = words.map(|w| w.replace("/etc/industry", &here));
                calls.push((crate::common::fake::shown(&call).0, words.collect()));
            }
            assert!(!calls.is_empty());
            Ground { dir, calls }
        }

        fn at(&self, path: &str) -> PathBuf {
            self.dir.join("etc/industry").join(path)
        }

        fn web(&self) -> PathBuf {
            self.at("adapter").join(id(WEB))
        }

        /// One create over what stands here, and the steps it ran. The
        /// folder `other` is not this run's until a step for it ran: by its
        /// owner where this run may set one, else a folder of root's stands
        /// in its place in the question.
        fn create(&self, other: Option<&Path>) -> Vec<String> {
            let mut other = other
                .filter(|at| std::os::unix::fs::chown(at, Some(1), None).is_err())
                .map(|at| at.display().to_string());
            let (mut holds, mut ran) = (false, Vec::new());
            for (asks, words) in &self.calls {
                if !asks && holds {
                    continue;
                }
                let mut words = words.clone();
                if let Some(at) = other.as_ref().filter(|_| *asks) {
                    let last = words.last_mut().unwrap();
                    if let Some(rest) = last.strip_suffix(&format!("test -O {at}")) {
                        *last = format!("{rest}test -O /etc");
                    }
                }
                let mut run = std::process::Command::new(&words[0]);
                let out = run.args(&words[1..]).output().unwrap();
                holds = out.status.success();
                if *asks {
                    continue;
                }
                assert!(holds, "{words:?}: {out:?}");
                let line = words.join(" ");
                // Its last words are the folder, or where it is and its name.
                if other
                    .as_ref()
                    .is_some_and(|at| line.replace(' ', "/").ends_with(at))
                {
                    other = None;
                }
                ran.push(line);
            }
            ran
        }

        fn pins(&self) -> [String; 3] {
            [WEB, API, SETTINGS].map(|repository| {
                let cert = self.at("adapter").join(id(repository)).join("client.pem");
                let (ok, said) = sh(&provision::cert_pin(&cert.display().to_string()));
                assert!(ok, "{said}");
                provision::pin_of(said.trim()).expect("a pin")
            })
        }

        /// A create over what stands here changes nothing.
        fn is_settled(&self) {
            let pins = self.pins();
            assert_eq!(self.create(None), [""; 0], "a second create ran a step");
            assert_eq!(self.pins(), pins);
            for folder in [self.at(""), self.at("adapter"), self.web()] {
                let meta = std::fs::symlink_metadata(&folder).unwrap();
                assert!(meta.is_dir(), "{}", folder.display());
                assert_eq!(meta.permissions().mode() & 0o7777, 0o755);
            }
        }
    }

    /// A row's folder that is not as a create makes it goes with all it
    /// holds, and the row has a new folder and a new pair. The other rows
    /// keep theirs, and what a link points at stays as it is.
    #[test]
    fn a_rows_folder_that_is_not_as_a_create_makes_it_is_made_anew() {
        let w = rows_world();
        let made = first(&w);
        run(&made, &w).unwrap();
        let ground = Ground::of(&made);
        ground.create(None);
        ground.is_settled();
        let (web, aside) = (ground.web(), ground.dir.join("aside"));
        for what in ["a folder of no create", "a link", "a file"] {
            let before = ground.pins();
            std::fs::create_dir(web.join("more")).unwrap();
            std::fs::write(web.join("more/file"), "text").unwrap();
            match what {
                "a link" => {
                    std::fs::rename(&web, &aside).unwrap();
                    std::os::unix::fs::symlink(&aside, &web).unwrap();
                }
                "a file" => {
                    std::fs::remove_dir_all(&web).unwrap();
                    std::fs::write(&web, "text").unwrap();
                }
                _ => {}
            }
            let other = (what == "a folder of no create").then_some(web.as_path());
            let ran = ground.create(other);
            assert_eq!(ran.len(), 3, "{what}: {ran:#?}");
            assert!(!web.join("more").exists(), "{what}: the folder was kept");
            let now = ground.pins();
            assert_ne!(now[0], before[0], "{what}: the pair was kept");
            assert_eq!(now[1..], before[1..], "{what}: another row's pair moved");
            ground.is_settled();
        }
        let kept = std::fs::read_to_string(aside.join("more/file")).unwrap();
        assert_eq!(kept, "text", "a link was followed");
    }

    /// The two folders above the rows' are taken back with what they hold.
    /// A link in the place of one goes, and what it points at stays.
    #[test]
    fn the_folders_above_the_rows_are_taken_back() {
        let w = rows_world();
        let made = first(&w);
        run(&made, &w).unwrap();
        let ground = Ground::of(&made);
        ground.create(None);
        let aside = ground.dir.join("aside");
        // With no slash at its end, as a create names it.
        for folder in [ground.dir.join("etc/industry"), ground.at("adapter")] {
            let name = folder.display();
            let before = ground.pins();
            let open = std::fs::Permissions::from_mode(0o777);
            std::fs::set_permissions(&folder, open).unwrap();
            let ran = ground.create(Some(&folder));
            assert_eq!(ran.len(), 1, "{name}: {ran:#?}");
            assert_eq!(ground.pins(), before, "{name}: a pair moved");
            ground.is_settled();
            std::fs::rename(&folder, &aside).unwrap();
            std::os::unix::fs::symlink(&aside, &folder).unwrap();
            ground.create(None);
            assert_ne!(ground.pins(), before, "{name}: a link was followed");
            ground.is_settled();
            assert!(aside.is_dir(), "{name}: what the link points at went");
            std::fs::remove_dir_all(&aside).unwrap();
        }
    }

    /// Both files are as a create makes them, whatever name the certificate
    /// has, and are files of the making: one that a cut making left is not
    /// written to.
    #[test]
    fn a_pair_that_is_not_as_a_create_makes_it_is_made_anew() {
        let w = rows_world();
        let made = first(&w);
        run(&made, &w).unwrap();
        let pair = Pair::before(&made);
        for name in ["client.pem", "client.key"] {
            let left = pair.dir.join(format!("{name}.new"));
            std::fs::write(&left, "left").unwrap();
            let mut left = std::fs::File::open(&left).unwrap();
            assert!(sh(&pair.make).0);
            let mut text = String::new();
            std::io::Read::read_to_string(&mut left, &mut text).unwrap();
            assert_eq!(text, "left", "{name}: written into a file that was there");
            assert!(pair.stands());
            let at = pair.dir.join(name);
            // Given away where this run may do that, else a file of root's
            // stands in its place in the question.
            if std::os::unix::fs::chown(&at, Some(1), None).is_err() {
                let own = format!("test -O {}", at.display());
                let other = pair.probe.replace(&own, "test -O /etc/passwd");
                assert!(!sh(&other).0, "{name}: the pair was kept");
                continue;
            }
            assert!(!pair.stands(), "{name}: the pair was kept");
        }
    }

    /// Files that are as they were are no word that a row runs: systemd is
    /// asked, and a row that should run and does not is started, not told
    /// more. The others are told nothing.
    #[test]
    fn a_create_starts_a_row_that_does_not_run() {
        let w = rows_world();
        let before = first(&w);
        run(&before, &w).unwrap();
        let again = next(&before, &w);
        let unit = |r: &str| format!("industry-adapter@{}.service", id(r));
        again.answer(
            &[&format!("systemctl is-active --quiet {}", unit(API))],
            3,
            "",
        );
        let said = run(&again, &w).unwrap();
        assert!(
            said.iter().any(|l| l.contains("already applied")),
            "{said:#?}"
        );
        assert_eq!(
            told(&again),
            [format!("systemctl enable --now {}", unit(API))]
        );
        assert!(again.port().bodies().is_empty(), "no file was written");
        for repository in [WEB, API, SETTINGS] {
            let ask = format!("systemctl is-active --quiet {}", unit(repository));
            assert!(again.asked().iter().any(|l| l.contains(&ask)), "{ask}");
        }
    }

    /// Two creates at once: the one that was told that the container is not
    /// there takes out the pins it read before, and not those that the other
    /// wrote since.
    #[test]
    fn a_pin_written_since_the_question_stays() {
        let w = rows_world();
        run(&first(&w), &w).unwrap();
        let loaded = provision::layout::load_settings(&w.l, &w.repo).unwrap();
        let made = row(&id(WEB), "workshop", WEB, pin('1'));
        let f = first(&w);
        let no_answer = Fault::Unreachable(Said::new("no answer"));
        f.port().fail(Op::Launch, Times::Always, no_answer);
        let mut wrote = false;
        // Said between the answer and the write.
        let got = create(&f, &w, &loaded, &mut |said: &str| {
            if said.ends_with("the gateway forgets its certificates") {
                provision::change_rows(&w.l, &loaded.settings, |d| {
                    let mut d = d.ok_or("no rows file")?;
                    d.rows.retain(|r| r.id != made.id);
                    d.rows.push(made.clone());
                    Ok(d)
                })
                .unwrap();
                wrote = true;
            }
        });
        assert!(matches!(got, Err(Stop::Failed(_))) && wrote, "{got:?}");
        let mut want = machines();
        want.rows.push(made);
        assert_eq!(read_rows(&w.l).unwrap().unwrap(), want);
    }

    /// Files of a user are written as that user: asked of every step of a
    /// create with the rows and a skill from another repository, the first
    /// time and over what an earlier release left.
    #[test]
    fn files_of_a_user_are_written_as_that_user() {
        let w = rows_world();
        with_repo_skill(&w, "deploy");
        std::fs::write(w.skills.join("COMMIT"), "abc\n").unwrap();
        let made = first(&w);
        run(&made, &w).unwrap();
        let lines = made.guest_lines();
        let mut owned = provision::users_folders(&lines);
        let socks = [SETTINGS, WEB, API].map(|r| format!("/var/lib/tehas/{}/sock", id(r)));
        let agents = [WEB, API].map(|r| format!("/var/lib/tehas/{}/agent", id(r)));
        let mut want = vec![
            HOME.to_owned(),
            STATE.to_owned(),
            "/var/lib/industry-workshop-relay".to_owned(),
            "/var/lib/industry-workshop-agent/home".to_owned(),
            "/var/lib/industry-workshop-agent/tmp".to_owned(),
            "/var/lib/industry-workshop-agent/memory".to_owned(),
            "/var/lib/industry-workshop-agent/carry".to_owned(),
        ];
        for id in ["96de3724", "e3ac557f"] {
            let own = |name| format!("/var/lib/industry-mills/{id}/{name}");
            want.extend(["home", "tmp", "keys", "memory", "read-keys"].map(own));
        }
        want.extend(socks);
        want.extend(agents);
        owned.sort();
        want.sort();
        assert_eq!(owned, want, "the folders that root makes for a user");
        // An earlier release's container: every file is written again.
        let again = next(&made, &w);
        again.seed(ON, APPLIED, "of before");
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

    /// A run that stopped after it wrote the rows' files and before it
    /// started them all leaves files with nothing to tell by: the next run
    /// starts each row all the same, and the one after it none.
    #[test]
    fn a_run_cut_before_its_rows_started_is_finished_by_the_next() {
        let w = rows_world();
        let of =
            |verb: &str, r: &str| format!("systemctl {verb} industry-adapter@{}.service", id(r));
        // Cut at a row that is new, and at one with a new certificate.
        let new = first(&w);
        new.fail(&of("enable --now", API));
        assert!(matches!(run(&new, &w), Err(Stop::Failed(_))));
        let whole = first(&w);
        run(&whole, &w).unwrap();
        let renewed = next(&whole, &w);
        pin_is(&renewed, API, &pin('1'));
        renewed.fail(&of("restart", API));
        assert!(matches!(run(&renewed, &w), Err(Stop::Failed(_))));
        for (cut, its_pin) in [(new, pin('e')), (renewed, pin('1'))] {
            let healed = after(&cut, &w);
            pin_is(&healed, API, &its_pin);
            run(&healed, &w).unwrap();
            for repository in [WEB, API, SETTINGS] {
                // It may never have been enabled, and may run on the old key.
                for verb in ["enable --now", "restart"] {
                    let word = of(verb, repository);
                    assert!(told(&healed).contains(&word), "{word}: {:?}", told(&healed));
                }
            }
            let last = after(&healed, &w);
            pin_is(&last, API, &its_pin);
            run(&last, &w).unwrap();
            assert!(told(&last).is_empty(), "{:?}", told(&last));
        }
    }

    /// The programs come from the host's folder, which is under its root.
    #[test]
    fn the_rows_programs_are_pushed_from_the_hosts_folder() {
        let w = rows_world();
        let f = first(&w);
        run(&f, &w).unwrap();
        let from = w.l.root.join("usr/local/lib/industry/adapter");
        let ran = f.ran();
        let push = &ran[position(&ran, "push tree")..]
            .iter()
            .find(|l| l.contains("workshop:/usr/local/lib/industry/adapter/"))
            .unwrap_or_else(|| panic!("no push of the programs: {ran:#?}"))
            .clone();
        assert!(push.contains(&from.display().to_string()), "{push}");
        assert!(
            f.port().bodies().iter().any(|(_, p, _)| {
                *p == GuestPath::new("/etc/industry/adapter/rows.json").unwrap()
            })
        );
    }

    /// Whatever modes the host's folder has, the rows' own users can read the
    /// container's copy and run its programs, nobody can write in it, and none
    /// runs as its owner.
    #[test]
    fn the_rows_programs_can_be_run_whatever_modes_they_came_with() {
        use std::os::unix::fs::PermissionsExt as _;
        let w = rows_world();
        let f = first(&w);
        run(&f, &w).unwrap();
        let d = testing::TestDir::new("workshop-row-programs");
        let folder = d.join("v1");
        std::fs::create_dir(&folder).unwrap();
        let set = |at: &Path, mode| {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let files = [
            ("shut", 0o500, 0o555),
            ("no-program", 0o600, 0o555),
            ("read-alone", 0o644, 0o555),
            ("as-its-owner", 0o4755, 0o555),
            ("data.wasm", 0o600, 0o444),
            ("data.json", 0o644, 0o444),
        ];
        for (name, mode, _) in files {
            std::fs::write(folder.join(name), "").unwrap();
            set(&folder.join(name), mode);
        }
        set(&folder, 0o700);
        // The run's own steps, on this folder.
        let at = "/usr/local/lib/industry/adapter/";
        let ran = f.ran();
        let steps = ran
            .iter()
            .filter(|l| l.contains("chmod ") && l.contains(at));
        for line in steps {
            let begins = ["chmod ", "find "].iter().filter_map(|c| line.find(c));
            let step = &line[begins.min().unwrap()..];
            let words = step.split(' ').map(|word| match word.starts_with(at) {
                true => folder.as_os_str(),
                false => word.as_ref(),
            });
            let words: Vec<_> = words.collect();
            let done = std::process::Command::new(words[0])
                .args(&words[1..])
                .status()
                .unwrap();
            assert!(done.success(), "{line}");
        }
        let mode = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o7777;
        let got = files
            .map(|(name, was, _)| format!("{name} of {was:o}: {:o}", mode(&folder.join(name))));
        let folders = mode(&folder);
        set(&folder, 0o700);
        let want = files.map(|(name, was, ends)| format!("{name} of {was:o}: {ends:o}"));
        assert_eq!(got, want);
        assert_eq!(folders, 0o555);
    }

    /// The container's hosts dial the bridge's address, and the host's own
    /// dial the one the settings write, so it is the bridge's address alone.
    /// Any other is a setting to mend, said before a step runs.
    #[test]
    fn a_listener_the_container_cannot_reach_is_78_before_any_step() {
        let w = rows_world();
        let mut s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
        let mut at = |listen: &str| {
            let g = s.settings.gateway.as_mut().unwrap();
            g.adapter_listen = Some(listen.parse().unwrap());
            let f = first(&w);
            let got = create(&f, &w, &s, &mut |_| {});
            (f, got)
        };
        let elsewhere = [
            "192.0.2.9:8481",
            "127.0.0.1:8481",
            "0.0.0.0:8481",
            "[::]:8481",
        ];
        for listen in elsewhere {
            let (f, got) = at(listen);
            let Err(Stop::Settings(e)) = got else {
                panic!("{listen}: {got:?}");
            };
            assert!(e.contains("adapter_listen"), "{e}");
            assert!(e.ends_with("so listen at 192.0.2.1"), "{e}");
            assert!(f.ran().is_empty() && f.asked().is_empty());
        }
        let (_, got) = at("192.0.2.1:8481");
        assert!(got.is_ok(), "{got:?}");
    }
}

/// The one list of the workshop's copies, held to what `workshop create`
/// writes: after a run with every part on, an unset of each secret it was
/// given leaves no file in the container that holds the value, whole or
/// inside another. A secret given to the workshop later stops the run here
/// until the list has it (tehas-app/tehas-industry#3202).
#[test]
fn an_unset_leaves_no_file_with_a_secret_that_a_create_wrote() {
    let mut s = all_secrets();
    let sender = "sender-key-0123456789abcdef";
    let obeya = "obeya-key-0123456789abcdefghijklmnopqrst";
    s.push(("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION", sender.to_owned()));
    s.push(("INDUSTRY_ANNEX_OBEYA_KEY", obeya.to_owned()));
    let pairs: Vec<(&str, &str)> = s.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let w = world(true, &pairs);
    with_sender(&w);
    with_obeya(&w);
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run(&f, &w).unwrap();
    f.looks_at_files();
    let on = Target::Service(ON);
    let holding = |value: &str| -> Vec<String> {
        f.port()
            .files(&on)
            .into_iter()
            .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains(value))
            .map(|(at, _)| at.as_str().to_owned())
            .collect()
    };
    let alone = workshop::alone(&w.l, "secrets unset").unwrap();
    for (name, value) in &s {
        assert!(!holding(value).is_empty(), "{name} was not written");
        workshop::forget_copies(&f, &alone, &[*name], &mut |_| {}).unwrap();
        assert_eq!(holding(value), Vec::<String>::new(), "{name}");
    }
}

/// The files an earlier release wrote and this one does not use, by the
/// release: 2.1's in root's folder, 2.0's among the user's.
fn earlier_files() -> [(&'static str, String); 3] {
    let (keys, secrets) = (workshop::KEYS, workshop::SECRETS);
    let client = "INDUSTRY_GITHUB_CLIENT_SECRET";
    [
        (client, format!("{keys}/{client}")),
        (
            "INDUSTRY_OBEYA_KEY",
            format!("{secrets}/INDUSTRY_OBEYA_KEY"),
        ),
        (
            "INDUSTRY_WIZARD_KEY",
            format!("{secrets}/INDUSTRY_WIZARD_KEY"),
        ),
    ]
}

fn lay(f: &Fake, path: &str, text: &str) {
    let at = provision::GuestPath::new(path).unwrap();
    f.port().file(&Target::Service(ON), &at, text.as_bytes());
}

/// The text of the container's file at `path`, when it stands.
fn stands(f: &Fake, path: &str) -> Option<String> {
    let at = provision::GuestPath::new(path).unwrap();
    let files = f.port().files(&Target::Service(ON));
    files
        .get(&at)
        .map(|b| String::from_utf8_lossy(b).into_owned())
}

/// A host up from an earlier release, then one that went back to it and came
/// up again: each create takes that release's files out by their names,
/// whole and cut, says so and shows no value, whether the container ran or
/// was stopped, and also when it has nothing to write. Files under other
/// names stay. The earlier release's record is gone after it, so its own
/// create finds nothing applied and writes its files again
/// (tehas-app/tehas-industry#3285).
#[test]
fn a_create_takes_out_what_an_earlier_release_wrote() {
    for presence in [Presence::Running, Presence::Stopped] {
        let w = full_world();
        let f = fake();
        host_answers(&f);
        fix_repo_answers(&f, &w);
        made(&f);
        let keep = [
            format!("{}/INDUSTRY_GITHUB_CLIENT_SECRET_2", workshop::KEYS),
            format!("{}/INDUSTRY_OBEYA_KEY.pub", workshop::SECRETS),
            format!("{}/INDUSTRY_WORKSHOP_GATE_KEY", workshop::SECRETS),
        ];
        for path in &keep {
            lay(&f, path, "made-up\n");
        }
        for round in ["up", "back and up again", "nothing to write"] {
            let case = format!("{presence:?}, {round}");
            for (name, path) in earlier_files() {
                lay(&f, &path, "made-up-of-before\n");
                let dir = path.rsplit_once('/').unwrap().0;
                lay(&f, &format!("{dir}/.{name}.new"), "made-up-of-before\n");
            }
            if round != "nothing to write" {
                lay(&f, APPLIED, "0123abcd\n");
            }
            if presence == Presence::Stopped {
                use provision::Machines as _;
                f.port().stop(&Target::Service(ON)).unwrap();
            }
            let said = run(&f, &w).unwrap();
            assert_eq!(
                said.iter().any(|l| l.contains("already applied")),
                round == "nothing to write",
                "{case}: {said:#?}"
            );
            for (name, path) in earlier_files() {
                let dir = path.rsplit_once('/').unwrap().0;
                assert_eq!(stands(&f, &path), None, "{case}");
                assert_eq!(stands(&f, &format!("{dir}/.{name}.new")), None, "{case}");
                let told = said.iter().filter(|l| l.starts_with(&format!("{name},")));
                assert_eq!(told.count(), 1, "{case}: {said:#?}");
            }
            assert!(!said.iter().any(|l| l.contains("made-up")), "{said:#?}");
            let record = stands(&f, APPLIED).expect("the run records what it applied");
            assert_ne!(record, "0123abcd\n", "{case}");
            written_on_the_host(&f, &w);
        }
        for path in &keep {
            assert!(stands(&f, path).is_some(), "{path}");
        }
        let taken = position(&f.ran(), "remove file workshop:");
        let restart = position(&f.ran(), "systemctl restart industry-workshop.service");
        assert!(
            restart < taken,
            "2.1's program may read its file until then"
        );
    }
}

/// The workshop's user puts a folder with content under each name an
/// earlier release's secret had. The create says which path it could not
/// take away and what to do, takes the others, and ends as it would without
/// them, also when it has nothing to write. No create is held up by it.
#[test]
fn a_folder_planted_under_an_earlier_name_does_not_end_a_create() {
    let w = full_world();
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    made(&f);
    let [client, planted @ ..] = earlier_files();
    for (_, path) in &planted {
        lay(&f, &format!("{path}/inside"), "made-up\n");
    }
    for round in ["first", "nothing to write"] {
        lay(&f, &client.1, "made-up\n");
        let said = run(&f, &w).unwrap_or_else(|e| panic!("{round}: {e:?}"));
        assert_eq!(
            said.iter().any(|l| l.contains("already applied")),
            round == "nothing to write",
            "{round}: {said:#?}"
        );
        for (name, path) in &planted {
            let told: Vec<_> = said.iter().filter(|l| l.contains(name)).collect();
            assert_eq!(told.len(), 1, "{round}: {said:#?}");
            assert!(told[0].starts_with(&format!("{path} in the workshop's container could not")));
            let way = format!(" -- rm -rf -- {path}");
            assert!(told[0].ends_with(&way), "{}", told[0]);
            assert!(stands(&f, &format!("{path}/inside")).is_some(), "{round}");
        }
        assert_eq!(stands(&f, &client.1), None, "{round}");
        assert!(!said.iter().any(|l| l.contains("made-up")), "{said:#?}");
        assert!(stands(&f, APPLIED).is_some(), "{round}");
        written_on_the_host(&f, &w);
    }
}

/// A container that stops answering while the files of an earlier release
/// are taken out is the create's error, and names the secret.
#[test]
fn a_create_whose_container_goes_silent_over_an_earlier_file_says_so() {
    let w = full_world();
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    made(&f);
    let (name, path) = earlier_files()[0].clone();
    lay(&f, &path, "made-up\n");
    f.port().fail(
        Op::Remove,
        Times::Always,
        Fault::Unreachable(Said::new("cannot reach the machine host")),
    );
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains(name) && e.contains(&path), "{e}");
            assert!(!e.contains("made-up"), "{e}");
        }
        other => panic!("{other:?}"),
    }
}

/// An unset that finished leaves a word that is no digest where the record
/// stood. The next create takes it for nothing applied and writes every file
/// again, though no secret has changed, and the one after has nothing to do.
#[test]
fn a_create_after_an_unset_writes_everything_again() {
    let w = full_world();
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, &w);
    made(&f);
    run(&f, &w).unwrap();
    written_on_the_host(&f, &w);
    let digest = stands(&f, APPLIED).unwrap();
    let key = "INDUSTRY_GITHUB_APP_KEY";
    let file = format!("{}/{key}", workshop::KEYS);
    let text = stands(&f, &file).expect("the create wrote it");

    let alone = workshop::alone(&w.l, "secrets unset").unwrap();
    workshop::forget_copies(&f, &alone, &[key], &mut |_| {}).unwrap();
    drop(alone);
    assert_eq!(stands(&f, &file), None);
    assert_eq!(stands(&f, APPLIED).as_deref(), Some("unset\n"));

    let said = run(&f, &w).unwrap();
    assert!(
        said.iter()
            .any(|l| l.contains("none applied yet, applying them")),
        "{said:#?}"
    );
    assert_eq!(stands(&f, &file), Some(text));
    assert_eq!(stands(&f, APPLIED), Some(digest));
    let said = run(&f, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
}
