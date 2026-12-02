//! `industry obeya create` against a fake runner and a fake GitHub, as
//! `tests/it/wizard.rs` runs `wizard create`: what is refused before any
//! machine, that the program comes only from a release signed with Obeya's
//! key, that no factory is touched, and that no secret is on a command line.

use crate::common;

use std::cell::{Cell, RefCell};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use provision::backend::Output;
use provision::create::Runner;
use provision::layout::Layout;
use serde_json::json;
use service_containers::obeya::{self, CONFIG, CONTAINER, KEY_FILE, SECRETS};
use service_containers::workshop::Stop;
use settings::view::names::{ObeyaNames, Sites};
use settings::view::obeya::Obeya;
use tehas_ports::fake::{FakeSite, World as CodeWorld};
use tehas_ports::{Actor, Scope, Site};

const APP_KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../provision/tests/fixtures");
const GATEWAY_KEY: &str = "gwkey-millwright-0123456789abcdefghijklmn";
const OBEYA_KEY: &str = "obeya-key-0123456789abcdefghijklmnopqrstu";
const SANDBOXED: &str = "Name:\ttehas-obeya\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// Obeya's fixed address on the example's bridge, below the wizard's.
const ADDRESS: &str = "192.0.2.252";
const TAG: &str = "v0.1.0";
/// The version main.rs passes in, industry's; a version that is no crate's.
const INDUSTRY_VERSION: &str = "9.8.7";
/// What the fake `tar` unpacks as the program.
const PROGRAM: &str = "the program";

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
    obeya = true\n";
const OBEYA: &str = "\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\n\n\
    [obeya.release]\ntag = \"v0.1.0\"\nkey = \"obeya-minisign.pub\"\n";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

/// Answers a command line that holds every part of a key, the key with the
/// most text first; anything else exits 0. Its `tar` unpacks [`PROGRAM`]
/// from a tarball that is there, unless `empty` says the tarball holds none.
#[derive(Default)]
struct Fake {
    answers: RefCell<Vec<(Vec<String>, i32, String)>>,
    asked: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    inputs: RefCell<Vec<(String, String)>>,
    fails: RefCell<Vec<String>>,
    code: Code,
    empty: Cell<bool>,
}

/// Obeya's release repository on tehas's fake site (I4 slice 22b),
/// private to a stranger, so its release is read as industry's App with a
/// token that reads code over it alone.
struct Code(CodeWorld);

impl Default for Code {
    fn default() -> Code {
        Code(
            CodeWorld::new()
                .named(provision::layout::release::OBEYA_REPO)
                .private(),
        )
    }
}

impl Fake {
    fn answer(&self, parts: &[&str], status: i32, stdout: &str) {
        self.answers.borrow_mut().push((
            parts.iter().map(|p| (*p).to_owned()).collect(),
            status,
            stdout.to_owned(),
        ));
    }

    fn reply(&self, line: &str, asked: bool) -> Output {
        if !asked {
            let failed = self.fails.borrow().iter().any(|f| line.contains(f));
            return Output {
                status: Some(i32::from(failed)),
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
            .filter(|(parts, _, _)| parts.iter().all(|p| line.contains(p.as_str())))
            .max_by_key(|(parts, _, _)| parts.iter().map(String::len).sum::<usize>());
        let (status, stdout) = best.map_or((0, String::new()), |(_, s, o)| (*s, o.clone()));
        Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr: if status == 0 {
                String::new()
            } else {
                "failed".into()
            },
        }
    }

    fn ran(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }

    fn every_line(&self) -> Vec<String> {
        let mut all = self.asked.borrow().clone();
        all.extend(self.ran.borrow().iter().cloned());
        all
    }

    fn input_of(&self, contains: &str) -> Option<String> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.contains(contains))
            .map(|(_, t)| t.clone())
    }

    /// Every line that reached a factory's machine or ran tehas.
    fn factory_lines(&self) -> Vec<String> {
        self.every_line()
            .into_iter()
            .filter(|l| {
                ["acme-web", "acme-api"]
                    .iter()
                    .any(|f| l.starts_with(&format!("incus exec {f} ")))
                    || l.contains("tehas ")
            })
            .collect()
    }

    /// How many of the release's files were downloaded: the code host's
    /// answers to the App's token that reads code, but the one read of the
    /// release before them.
    fn downloads(&self) -> u64 {
        self.code
            .0
            .sent_by(&Actor::Ours(Scope::Files))
            .saturating_sub(1)
    }

    fn unpack(&self, args: &[String]) {
        let after = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .map(PathBuf::from)
        };
        if let (Some(tarball), Some(dir)) = (after("-xzf"), after("-C"))
            && tarball.is_file()
            && !self.empty.get()
        {
            std::fs::write(dir.join("tehas-obeya"), PROGRAM).unwrap();
        }
    }
}

fn line(program: &str, args: &[String]) -> String {
    format!("{program} {}", args.join(" "))
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.asked.borrow_mut().push(l.clone());
        Ok(self.reply(&l, true))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        if program == "tar" {
            self.unpack(args);
        }
        Ok(self.reply(&l, false))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        self.inputs
            .borrow_mut()
            .push((l.clone(), String::from_utf8_lossy(stdin).into_owned()));
        // The one input that is a question: what the workshop serves.
        Ok(self.reply(&l, l.contains("/obeya/serves")))
    }

    fn code_host_site(
        &self,
        repo: &str,
        _reach: provision::github::Reach,
    ) -> Result<Arc<dyn Site>, String> {
        assert_eq!(repo, provision::layout::release::OBEYA_REPO);
        Ok(Arc::new(FakeSite::new(&self.code.0)))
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

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

struct World {
    /// Kept for its lifetime: the directory goes with it.
    _root: testing::TestDir,
    l: Layout,
    repo: PathBuf,
    secrets: PathBuf,
}

impl World {
    fn settings(&self) -> settings::Settings {
        settings::load(&self.repo).unwrap_or_else(|p| panic!("{p}"))
    }

    /// Obeya's view of the loaded settings.
    fn obeya(&self) -> Obeya {
        Obeya::of(&self.settings()).expect("[obeya]")
    }

    fn write_secrets(&self, secrets: &[(&str, String)]) {
        let text: String = secrets.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let path = self.secrets.join("industry.env");
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn industry_toml(&self, from: &str, to: &str) {
        let path = self.repo.join("industry.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from:?}");
        std::fs::write(&path, text.replace(from, to)).unwrap();
    }

    /// Where the release of [`TAG`] is kept on the host.
    fn kept(&self) -> PathBuf {
        obeya::releases(&self.l).join(TAG)
    }
}

fn all_secrets() -> Vec<(&'static str, String)> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    vec![
        ("INDUSTRY_GATEWAY_KEY_MILLWRIGHT", GATEWAY_KEY.to_owned()),
        ("INDUSTRY_GITHUB_APP_KEY", b64),
        ("INDUSTRY_OBEYA_KEY", OBEYA_KEY.to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_ID", "client".to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_SECRET", "secret".to_owned()),
    ]
}

/// The example settings with `[workshop]` and `[obeya]`, Obeya on, its
/// release pinned with the test key's public half in the settings, and a
/// second factory, acme-api, that turns it off for itself.
fn world() -> World {
    let root = testing::TestDir::new("industry-obeya-create");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(&toml, format!("{text}{WORKSHOP}{OBEYA}")).unwrap();
    std::fs::write(
        repo.join("obeya-minisign.pub"),
        fixture("obeya-test-key.pub"),
    )
    .unwrap();
    let web = repo.join("factories/acme-web");
    append(&web.join("instance.env"), "");
    std::fs::write(
        web.join("millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let api = repo.join("factories/acme-api");
    copy(&web, &api);
    let env = std::fs::read_to_string(api.join("instance.env"))
        .unwrap()
        .replace("example-org/acme-web", "example-org/acme-api");
    std::fs::write(api.join("instance.env"), env).unwrap();
    append(&api.join("factory.toml"), "\n[workshop]\nobeya = false\n");
    let dir = root.join("secrets");
    std::fs::create_dir_all(&dir).unwrap();
    let w = World {
        _root: root,
        l,
        repo,
        secrets: dir,
    };
    w.write_secrets(&all_secrets());
    w
}

/// The release of [`TAG`] on the fake GitHub, its tarball signed as
/// `signature` says.
fn released(f: &Fake, signature: &str) {
    let [tarball, sum, sig] = provision::layout::release::obeya_files(TAG, "x86_64");
    let data = fixture("obeya-release.txt");
    let signature = fixture(signature);
    let _ = f.code.0.clone().release(
        TAG,
        &[
            (tarball.as_str(), data.as_bytes()),
            (sum.as_str(), b"a hash"),
            (sig.as_str(), signature.as_bytes()),
        ],
    );
}

/// A well host with no Obeya container yet, and the release on GitHub.
fn fresh(f: &Fake) {
    fresh_signed(f, "obeya-release.txt.minisig");
}

/// `fresh`, the release's tarball signed as `signature` says: a release
/// is made once, as the code host keeps the first of a tag.
fn fresh_signed(f: &Fake, signature: &str) {
    released(f, signature);
    f.answer(&["uname -m"], 0, "x86_64\n");
    f.answer(&["incus info obeya"], 1, "");
    f.answer(&["incus exec obeya --"], 1, "");
    f.answer(&["incus config device get obeya"], 1, "");
    f.answer(&["sh -c test"], 1, "");
    f.answer(&["incus exec obeya -- sh -c cat /proc/"], 0, SANDBOXED);
    f.answer(&["incus exec obeya -- hostname -I"], 0, ADDRESS);
    f.answer(
        &["incus exec obeya -- systemctl is-system-running"],
        0,
        "running\n",
    );
    f.answer(
        &["incus config device get obeya eth0 security.ipv4_filtering"],
        0,
        "true\n",
    );
    serves(f, &["acme-api", "acme-web"]);
}

/// create with the obeya pin the caller names, for the pair's exactness.
fn run_pin(f: &Fake, w: &World, obeya_pin: &str) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    obeya::create(
        f,
        &w.l,
        &w.settings(),
        &w.repo,
        &w.secrets,
        obeya::Pair {
            industry_version: INDUSTRY_VERSION,
            obeya_pin,
        },
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .map(|()| said)
}

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    run_pin(f, w, TAG)
}

/// What the running workshop serves Obeya for.
fn serves(f: &Fake, factories: &[&str]) {
    f.answer(
        &["incus exec workshop --", "/obeya/serves"],
        0,
        &format!("{}\n200", json!({"factories": factories})),
    );
}

/// The unit is on at boot and running.
fn running(f: &Fake) {
    f.answer(&["systemctl is-enabled --quiet tehas-obeya.service"], 0, "");
    f.answer(&["systemctl is-active --quiet tehas-obeya.service"], 0, "");
}

fn digest_of(f: &Fake) -> String {
    f.inputs
        .borrow()
        .iter()
        .find(|(l, _)| l.contains("tehas-obeya.applied"))
        .map(|(_, t)| t.trim().to_owned())
        .unwrap()
}

/// The digest a first run on a fresh host records.
fn applied_digest(w: &World) -> String {
    let f = Fake::default();
    fresh(&f);
    run(&f, w).unwrap_or_else(|e| panic!("{e:?}"));
    digest_of(&f)
}

// --- The release ---------------------------------------------------------------

#[test]
fn the_program_comes_from_the_pinned_release_signed_with_obeyas_key() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [tarball, _, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    assert_eq!(f.downloads(), 3, "each file once");
    // A private repository: read with a token of industry's app.
    assert_eq!(f.code.0.sent_by(&Actor::Operator), 0);
    assert!(
        said.iter()
            .any(|l| l == &format!("{tarball}: signed with Obeya's key")),
        "{said:#?}"
    );
    let bin = w.kept().join("bin");
    assert_eq!(
        std::fs::read_to_string(bin.join("tehas-obeya")).unwrap(),
        PROGRAM
    );
    let mode = std::fs::metadata(w.kept()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let ran = f.ran();
    let push = ran
        .iter()
        .find(|l| l.starts_with("incus file push") && l.contains("tehas-obeya"))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        push.contains(&bin.join("tehas-obeya").display().to_string()),
        "{push}"
    );
}

#[test]
fn a_kept_release_is_checked_again_and_not_downloaded() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let digest = digest_of(&f);

    let again = Fake::default();
    fresh(&again);
    again.answer(&["incus info obeya"], 0, "");
    running(&again);
    again.answer(
        &["incus exec obeya -- cat /var/lib/tehas-obeya.applied"],
        0,
        &digest,
    );
    let said = run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again.downloads(), 0);
    assert!(
        said.iter().any(|l| l.contains("signed with Obeya's key")),
        "{said:#?}"
    );
    // The digest skip: nothing written again.
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(again.input_of(CONFIG).is_none());
}

#[test]
fn a_kept_tarball_changed_since_is_downloaded_again() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let tarball = w
        .kept()
        .join(provision::layout::release::obeya_tarball(TAG, "x86_64"));
    std::fs::write(&tarball, "something else").unwrap();
    let again = Fake::default();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again.downloads(), 3);
    assert_eq!(
        std::fs::read_to_string(&tarball).unwrap(),
        fixture("obeya-release.txt")
    );
}

fn refused_before_any_container(f: &Fake, w: &World, obeya_pin: &str) -> String {
    let got = run_pin(f, w, obeya_pin);
    let lines = f.every_line();
    assert!(!lines.iter().any(|l| l.starts_with("incus")), "{lines:#?}");
    match got {
        Err(Stop::Failed(e)) => e,
        other => panic!("not refused as a failure: {other:?}"),
    }
}

#[test]
fn a_release_not_signed_as_obeyas_is_refused_before_any_container() {
    // Signed with the right key as industry's file.
    let w = world();
    let f = Fake::default();
    fresh_signed(&f, "obeya-as-industry.txt.minisig");
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("not as \"tehas-obeya v0.1.0"), "{e}");

    // Industry's own signature, made with another key.
    let w = world();
    let f = Fake::default();
    fresh_signed(&f, "release.txt.minisig");
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("Obeya v0.1.0"), "{e}");
    assert!(!w.kept().join("bin").exists());

    // Signed by Obeya's key, and the settings name another key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = Fake::default();
    fresh(&f);
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("the signature does not hold"), "{e}");
}

#[test]
fn a_release_not_on_github_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v0.1.0\"", "tag = \"v0.2.0\"");
    let f = Fake::default();
    fresh(&f);
    // The pin is the tag the world names, so the exact-pin check lets the
    // create through and the missing release on GitHub is what refuses it.
    let e = refused_before_any_container(&f, &w, "v0.2.0");
    assert!(e.contains("Obeya v0.2.0"), "{e}");
}

#[test]
fn a_tarball_without_the_program_is_refused_before_any_container() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.empty.set(true);
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("holds no tehas-obeya"), "{e}");
}

#[test]
fn an_architecture_with_no_release_is_refused() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["uname -m"], 0, "riscv64\n");
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("no release is built for riscv64"), "{e}");
    assert_eq!(f.downloads(), 0);
}

// --- No factory is touched ----------------------------------------------------

#[test]
fn create_touches_no_factory() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
}

#[test]
fn with_obeya_off_everywhere_its_container_is_turned_off() {
    let w = world();
    w.industry_toml("obeya = true\n", "obeya = false\n");
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus info obeya"], 0, "");
    f.answer(&["incus exec obeya -- true"], 0, "");
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
    let ran = f.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl disable --now tehas-obeya.service")),
        "{ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.contains("incus launch")), "{ran:#?}");
    // Nothing to run, so nothing downloaded.
    assert_eq!(f.downloads(), 0);
}

// --- Refused before any machine ----------------------------------------------

fn refused_before_any_machine(w: &World) -> String {
    let f = Fake::default();
    fresh(&f);
    let got = run(&f, w);
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
    assert_eq!(f.code.0.sent(), 0);
    match got {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    }
}

#[test]
fn a_bad_secret_stops_create_before_any_machine() {
    let w = world();
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_OBEYA_KEY");
    w.write_secrets(&s);
    assert!(refused_before_any_machine(&w).contains("INDUSTRY_OBEYA_KEY"));

    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_OBEYA_KEY");
    s.push(("INDUSTRY_OBEYA_KEY", "short".to_owned()));
    w.write_secrets(&s);
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("INDUSTRY_OBEYA_KEY") && !e.contains("short"),
        "{e}"
    );

    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_GATEWAY_KEY_MILLWRIGHT");
    w.write_secrets(&s);
    assert!(refused_before_any_machine(&w).contains("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"));
}

#[test]
fn a_bad_setting_stops_create_before_any_machine() {
    // No [workshop] url: no landing site.
    let w = world();
    w.industry_toml("url = \"http://industry.tehas\"\n", "");
    assert!(refused_before_any_machine(&w).contains("[workshop] url"));

    // No [obeya.release]: nothing to run.
    let w = world();
    w.industry_toml(
        "\n[obeya.release]\ntag = \"v0.1.0\"\nkey = \"obeya-minisign.pub\"\n",
        "",
    );
    assert!(refused_before_any_machine(&w).contains("[obeya.release] is needed"));

    // A key file that holds no key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), "a placeholder\n").unwrap();
    let e = refused_before_any_machine(&w);
    assert!(e.contains("not a minisign public key"), "{e}");

    // A key file gone since the settings were loaded.
    let w = world();
    let loaded = w.settings();
    std::fs::remove_file(w.repo.join("obeya-minisign.pub")).unwrap();
    let f = Fake::default();
    fresh(&f);
    match obeya::create(
        &f,
        &w.l,
        &loaded,
        &w.repo,
        &w.secrets,
        obeya::Pair {
            industry_version: INDUSTRY_VERSION,
            obeya_pin: TAG,
        },
        &mut |_| {},
    ) {
        Err(Stop::Settings(e)) => assert!(e.contains("obeya-minisign.pub"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
}

/// The pair is exact (tehas-industry#2105): industry names the one obeya
/// release it runs, so a `[obeya.release]` tag other than that release is
/// refused as a setting, naming both versions, before any machine or
/// download. The match is every other test here: they run with the tag the
/// pin names; a missing tag has its own refusal above.
#[test]
fn a_tag_that_is_not_the_pinned_release_is_refused_before_any_machine() {
    let w = world();
    let toml = w.repo.join("industry.toml");
    std::fs::write(
        &toml,
        std::fs::read_to_string(&toml)
            .unwrap()
            .replace("tag = \"v0.1.0\"", "tag = \"v9.9.9\""),
    )
    .unwrap();
    let f = Fake::default();
    fresh(&f);
    let e = match run_pin(&f, &w, TAG) {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    };
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
    assert!(
        e.contains("v9.9.9") && e.contains(TAG) && e.contains("[obeya.release]"),
        "{e}"
    );
}

// --- The container -------------------------------------------------------------

#[test]
fn the_container_is_pinned_and_filtered_at_obeyas_address() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    let launch = ran
        .iter()
        .find(|l| l.starts_with("incus launch") && l.contains(CONTAINER))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        launch.contains(&format!("eth0,ipv4.address={ADDRESS}")),
        "{launch}"
    );
    assert!(
        launch.contains("eth0,security.ipv4_filtering=true"),
        "{launch}"
    );
    let install = ran
        .iter()
        .find(|l| l.contains("apt-get install"))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        install.ends_with("--no-install-recommends ca-certificates"),
        "{install}"
    );
    assert!(!ran.iter().any(|l| l.contains("vipune")), "no vipune yet");
}

#[test]
fn the_unit_runs_tehas_obeya_serve_in_its_sandbox() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let unit = f
        .input_of("/etc/systemd/system/tehas-obeya.service ")
        .unwrap();
    assert!(
        unit.contains(
            "ExecStart=/usr/local/bin/tehas-obeya serve --config /etc/tehas-obeya/config.json \
             --secrets /etc/tehas-obeya/secrets --state /var/lib/tehas-obeya\n"
        ),
        "{unit}"
    );
    for line in [
        "User=obeya\n",
        "EnvironmentFile=/etc/tehas-obeya/key.env\n",
        "ReadWritePaths=/var/lib/tehas-obeya\n",
        "NoNewPrivileges=yes\n",
        "CapabilityBoundingSet=\n",
        "MemoryDenyWriteExecute=yes\n",
        "ProtectSystem=strict\n",
        "Restart=always\n",
    ] {
        assert!(unit.contains(line), "{line:?} in {unit}");
    }
    for placeholder in ["@STATE@", "@CONFIG@", "@SECRETS@", "@KEY_FILE@"] {
        assert!(!unit.contains(placeholder), "{placeholder} filled: {unit}");
    }
    let drop_in = f
        .input_of("tehas-obeya.service.d/zzzz-sandbox.conf")
        .unwrap();
    assert!(drop_in.contains("NoNewPrivileges=yes\nProtectProc=invisible\n"));
}

#[test]
fn no_secret_is_on_a_command_line() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for l in f.every_line() {
        for secret in [GATEWAY_KEY, OBEYA_KEY, "BEGIN", common::MINTED] {
            assert!(!l.contains(secret), "{l}");
        }
    }
    let key = f.input_of(KEY_FILE).unwrap();
    assert_eq!(key, format!("INDUSTRY_OBEYA_KEY={OBEYA_KEY}\n"));
    let put = f
        .inputs
        .borrow()
        .iter()
        .find(|(l, _)| l.contains(KEY_FILE))
        .map(|(l, _)| l.clone())
        .unwrap();
    assert!(
        put.ends_with(&format!("{KEY_FILE} root:obeya 0600")),
        "{put}"
    );
    let gateway = f
        .input_of(&format!("{SECRETS}/INDUSTRY_GATEWAY_KEY_MILLWRIGHT"))
        .unwrap();
    assert_eq!(gateway.trim(), GATEWAY_KEY);
    assert!(
        f.input_of(&format!("{SECRETS}/INDUSTRY_OBEYA_KEY"))
            .is_none()
    );
    // Nor the app's key, nor the token the release was read with.
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    for (line, text) in f.inputs.borrow().iter() {
        for key in ["PRIVATE KEY", b64.as_str(), common::MINTED] {
            assert!(!text.contains(key), "{key} goes in with {line}");
        }
    }
}

#[test]
fn the_config_has_the_specs_names_and_no_more() {
    let w = world();
    // A version that is no crate's: the config has the one it is given.
    let text = obeya::config_json(&w.obeya(), "9.8.7").unwrap_or_else(|e| panic!("{e:?}"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v,
        json!({
            "obeya": {
                "listen": "0.0.0.0:8493",
                "url": "http://obeya.tehas",
                "model": "qwen3.8-flash-next",
                "pool": "main",
                "limits": {"messages_per_10_minutes": 30, "tokens_per_person_per_day": 2_000_000},
                "attachments": false,
                "memory": "local",
            },
            "gateway_url": v["gateway_url"],
            // The workshop through Caddy on the bridge, as the landing site.
            "workshop": {"url": "http://192.0.2.1", "landing": "http://industry.tehas"},
            "industry_version": "9.8.7",
            // acme-api turns Obeya off for itself.
            "factories": {"acme-web": {"dashboard": "http://acme-web.tehas"}},
        })
    );
    assert!(v["gateway_url"].as_str().unwrap().starts_with("http"));
    for secret in [GATEWAY_KEY, OBEYA_KEY] {
        assert!(!text.contains(secret));
    }
    let f = Fake::default();
    fresh(&f);
    // create writes the config with the version it is given.
    obeya::create(
        &f,
        &w.l,
        &w.settings(),
        &w.repo,
        &w.secrets,
        obeya::Pair {
            industry_version: "9.8.7",
            obeya_pin: TAG,
        },
        &mut |_: &str| {},
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.input_of(CONFIG).unwrap(), text);
}

#[test]
fn off_then_on_again_starts_obeya_again() {
    let w = world();
    let digest = applied_digest(&w);

    w.industry_toml("obeya = true\n", "obeya = false\n");
    let off = Fake::default();
    fresh(&off);
    off.answer(&["incus exec obeya -- true"], 0, "");
    run(&off, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = off.ran();
    let forgot = ran
        .iter()
        .position(|l| l == "incus exec obeya -- rm -f /var/lib/tehas-obeya.applied")
        .unwrap_or_else(|| panic!("{ran:#?}"));
    let disabled = ran
        .iter()
        .position(|l| l.contains("systemctl disable --now tehas-obeya.service"))
        .unwrap();
    assert!(forgot < disabled, "{ran:#?}");

    w.industry_toml("obeya = false\n", "obeya = true\n");
    let on = Fake::default();
    fresh(&on);
    on.answer(&["incus info obeya"], 0, "");
    on.answer(
        &["incus exec obeya -- cat /var/lib/tehas-obeya.applied"],
        0,
        &digest,
    );
    on.answer(&["systemctl is-enabled --quiet tehas-obeya.service"], 1, "");
    run(&on, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = on.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl enable tehas-obeya.service")),
        "{ran:#?}"
    );
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl restart tehas-obeya.service")),
        "{ran:#?}"
    );
}

#[test]
fn a_matching_digest_with_the_unit_stopped_applies_again() {
    let w = world();
    let digest = applied_digest(&w);
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus info obeya"], 0, "");
    f.answer(
        &["incus exec obeya -- cat /var/lib/tehas-obeya.applied"],
        0,
        &digest,
    );
    f.answer(&["systemctl is-enabled --quiet tehas-obeya.service"], 0, "");
    f.answer(&["systemctl is-active --quiet tehas-obeya.service"], 3, "");
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        !said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(
        f.ran()
            .iter()
            .any(|l| l.contains("systemctl restart tehas-obeya.service"))
    );
}

fn with_names(w: &World, suffix: &str) {
    provision::layout::answers::save(
        &w.l,
        &provision::layout::answers::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: Some(suffix.to_owned()),
        },
    )
    .unwrap();
}

#[test]
fn on_a_host_with_names_the_workshop_and_obeya_must_be_on_them() {
    let w = world();
    with_names(&w, "lan");
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("[workshop] url \"http://industry.tehas\" is not on industry.lan"),
        "{e}"
    );
    assert!(
        e.contains("obeya url \"http://obeya.tehas\" is not on obeya.lan"),
        "{e}"
    );
    let o = w.obeya();
    assert!(obeya::names_problems(&o, "tehas").is_empty());
    assert_eq!(obeya::names_problems(&o, "example.org").len(), 2);
}

#[test]
fn on_a_host_whose_names_match_caddy_gets_obeyas_site() {
    let w = world();
    with_names(&w, "tehas");
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let caddy = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    assert!(caddy.contains("http://obeya.tehas {"), "{caddy}");
    assert!(caddy.contains("path_regexp ^/obeya/"), "{caddy}");
}

#[test]
fn a_factory_turned_on_that_the_workshop_does_not_serve_is_named() {
    let w = world();
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("obeya = false", "obeya = true")).unwrap();
    let f = Fake::default();
    fresh(&f);
    serves(&f, &["acme-web"]);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(
                e.contains(
                    "the workshop does not serve Obeya for acme-api yet: restart the \
                     workshop, then run this again"
                ),
                "{e}"
            );
            assert!(!e.contains("acme-web"), "acme-web is served: {e}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(f.factory_lines(), Vec::<String>::new());
    let ask = f.input_of("/obeya/serves").unwrap();
    assert!(ask.contains(&format!("x-industry-obeya: {OBEYA_KEY}")));
    assert!(ask.contains("Host: industry.tehas"));
}

#[test]
fn when_the_workshop_cannot_be_asked_the_run_fails() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec workshop --", "/obeya/serves"], 7, "");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("could not be asked"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_address_filter_is_checked_on_every_run() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(
        &["incus config device get obeya eth0 security.ipv4_filtering"],
        0,
        "false\n",
    );
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("security.ipv4_filtering"), "{e}"),
        other => panic!("{other:?}"),
    }
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec obeya -- hostname -I"], 0, "192.0.2.77");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains(&format!("not at {ADDRESS}")), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_failed_apply_fails_the_run_and_touches_no_factory() {
    for failing in [
        "systemctl restart tehas-obeya.service",
        "sh -c test \"$(curl",
    ] {
        let w = world();
        let f = Fake::default();
        fresh(&f);
        f.fails.borrow_mut().push(failing.to_owned());
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))), "{failing}");
        assert_eq!(f.factory_lines(), Vec::<String>::new(), "{failing}");
        assert!(f.input_of("tehas-obeya.applied").is_none(), "{failing}");
    }
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(
        &["incus exec obeya -- sh -c cat /proc/"],
        0,
        "NoNewPrivs:\t0\n",
    );
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("sandbox"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(
        f.ran()
            .iter()
            .any(|l| l.contains("systemctl disable --now tehas-obeya.service"))
    );
    assert!(f.input_of("tehas-obeya.applied").is_none());
}

#[test]
fn the_page_of_a_factory_is_under_f() {
    let w = world();
    let o = w.obeya();
    assert_eq!(obeya::page(&o, "acme-web"), "http://obeya.tehas/f/acme-web");
    assert_eq!(o.factories, ["acme-web"]);
}

#[test]
fn the_settings_name_obeyas_site() {
    let s = world().settings();
    let (bridge, _) = settings::bridge::bridge(&s).unwrap();
    let names = ObeyaNames {
        address: settings::bridge::obeya_address(bridge),
        port: 8493,
    };
    assert_eq!(Sites::of(&s, bridge).obeya, Some(names));
}

/// The `[Service]` lines of a unit that are not about which program runs.
fn sandbox_lines(unit: &str) -> Vec<&str> {
    unit.lines()
        .skip_while(|l| *l != "[Service]")
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .filter(|l| !l.starts_with("User=") && !l.starts_with("ExecStart="))
        .collect()
}

#[test]
fn the_units_sandbox_is_the_wizards_line_for_line() {
    use service_containers::obeya::obeya_units;
    use service_containers::wizard::wizard_units;
    let wizard = wizard_units();
    let obeya = obeya_units();
    assert_eq!(wizard.len(), obeya.len());
    for ((_, w), (name, o)) in wizard.iter().zip(&obeya) {
        let w: Vec<String> = sandbox_lines(w)
            .iter()
            .map(|l| {
                l.replace("/var/lib/industry-wizard", "/var/lib/tehas-obeya")
                    .replace("/etc/industry-wizard", "/etc/tehas-obeya")
            })
            .collect();
        let o: Vec<String> = sandbox_lines(o).iter().map(|l| (*l).to_owned()).collect();
        assert_eq!(o, w, "{name}");
    }
}

/// Where the samples of what industry hands Obeya are kept, beside the
/// workshop's samples of its routes (`crates/workshop/tests/it/samples.rs`).
const SAMPLES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../workshop/tests/samples/obeya"
);

/// `text` is sample `name`, or is written as it with
/// `UPDATE_OBEYA_SAMPLES=1`.
fn sample(name: &str, text: &str) {
    let path = Path::new(SAMPLES).join(name);
    if std::env::var("UPDATE_OBEYA_SAMPLES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(SAMPLES).unwrap();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run the test with UPDATE_OBEYA_SAMPLES=1 to write it.",
            path.display()
        )
    });
    assert!(
        kept == text,
        "{} drifted. If the change is meant, run the test with UPDATE_OBEYA_SAMPLES=1 and \
         copy the samples into tehas-obeya.\n--- kept\n{kept}\n--- now\n{text}",
        path.display()
    );
}

/// What Obeya reads from industry's install, as samples tehas-obeya checks
/// its own reading against: `config.json` (its version made steady, since
/// it is this build's), and where the secrets, the key and the program
/// are, with the release's files.
#[test]
fn the_samples_are_what_obeya_create_writes() {
    let w = world();
    let text = obeya::config_json(&w.obeya(), INDUSTRY_VERSION).unwrap_or_else(|e| panic!("{e:?}"));
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["industry_version"] = json!("0.0.0");
    sample(
        "config.json",
        &format!("{}\n", serde_json::to_string_pretty(&v).unwrap()),
    );
    let units = service_containers::obeya::obeya_units();
    let unit = &units
        .iter()
        .find(|(name, _)| name == "tehas-obeya.service")
        .expect("the unit")
        .1;
    let line = |head: &str| {
        unit.lines()
            .find_map(|l| l.strip_prefix(head))
            .unwrap_or_else(|| panic!("no {head} in the unit"))
            .to_owned()
    };
    let files = ["x86_64", "aarch64"].map(|a| provision::layout::release::obeya_files("v1.2.3", a));
    let install = json!({
        "exec_start": line("ExecStart="),
        "environment_file": line("EnvironmentFile="),
        "config": CONFIG,
        "secrets": SECRETS,
        "key_file": KEY_FILE,
        "key_variable": settings::OBEYA_KEY,
        "gateway_key_file": format!(
            "{SECRETS}/{}",
            settings::gateway_key_env(settings::MILLWRIGHT)
        ),
        "program": provision::layout::release::OBEYA_PROGRAM,
        "release": {
            "files": files,
            // As `release::verify_obeya` wants it: product, tag, file.
            "trusted_comment": format!("{} v1.2.3 {}", provision::layout::release::OBEYA_PROGRAM, files[0][0]),
            "program_in_tarball": provision::layout::release::OBEYA_PROGRAM,
        },
    });
    sample(
        "install.json",
        &format!("{}\n", serde_json::to_string_pretty(&install).unwrap()),
    );
}
