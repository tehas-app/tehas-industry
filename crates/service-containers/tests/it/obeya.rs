//! `industry obeya create` against a fake runner and a fake GitHub, as
//! `tests/it/wizard.rs` runs `wizard create`: what is refused before any
//! machine, that the program comes only from a release signed with Obeya's
//! key, that no factory is touched, and that no secret is on a command line.

use crate::common;

use std::cell::RefCell;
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
/// Obeya's releases for these tests, made as its `scripts/pack-release.sh`
/// makes them and signed with a key made for them, whose secret half was
/// thrown away: `key.pub`; v1.0.0's tarball, which holds [`PROGRAM`] as
/// `tehas-obeya` alone, signed as Obeya's and, in `as-industry.minisig`, as
/// industry's; and v1.0.1's, signed as Obeya's, which holds a `README` too.
const OBEYA_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/obeya");
const GATEWAY_KEY: &str = "gwkey-millwright-0123456789abcdefghijklmn";
const OBEYA_KEY: &str = "obeya-key-0123456789abcdefghijklmnopqrstu";
const SANDBOXED: &str = "Name:\ttehas-obeya\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// Obeya's fixed address on the example's bridge, below the wizard's.
const ADDRESS: &str = "192.0.2.252";
const TAG: &str = "v1.0.0";
/// The version main.rs passes in, industry's; a version that is no crate's.
const INDUSTRY_VERSION: &str = "9.8.7";
/// The program in the release's tarball.
const PROGRAM: &str = "the program";

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
    obeya = true\n";
const OBEYA: &str = "\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\n\n\
    [obeya.release]\ntag = \"v1.0.0\"\nkey = \"obeya-minisign.pub\"\n";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

fn obeya_fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(OBEYA_FIXTURES).join(name)).unwrap()
}

/// Answers a command line that holds every part of a key, the key with the
/// most text first; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<Vec<(Vec<String>, i32, String)>>,
    asked: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    inputs: RefCell<Vec<(String, String)>>,
    fails: RefCell<Vec<String>>,
    code: Code,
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
    std::fs::write(repo.join("obeya-minisign.pub"), obeya_fixture("key.pub")).unwrap();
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

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What the release's `.sha256` holds, as `sha256sum` writes it.
fn sum_line(tarball: &str, data: &[u8]) -> String {
    format!("{}  {tarball}\n", sha256_hex(data))
}

/// The release of `tag` on the fake GitHub: its tarball from the fixtures,
/// signed as `signature` says, with `sum` as its `.sha256`, or none.
fn released(f: &Fake, tag: &str, signature: &[u8], sum: Option<&[u8]>) {
    let [tarball, sum_name, sig] = provision::layout::release::obeya_files(tag, "x86_64");
    let data = obeya_fixture(&tarball);
    let mut files = vec![
        (tarball.as_str(), data.as_slice()),
        (sig.as_str(), signature),
    ];
    if let Some(sum) = sum {
        files.push((sum_name.as_str(), sum));
    }
    let _ = f.code.0.clone().release(tag, &files);
}

/// The `.sha256` of [`TAG`]'s tarball, as its release writes it.
fn good_sum() -> String {
    let [tarball, _, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    sum_line(&tarball, &obeya_fixture(&tarball))
}

/// A well host with no Obeya container yet, and the release on GitHub.
fn fresh(f: &Fake) {
    let [_, _, sig] = provision::layout::release::obeya_files(TAG, "x86_64");
    fresh_signed(f, &obeya_fixture(&sig));
}

/// `fresh`, the release's tarball signed as `signature` says.
fn fresh_signed(f: &Fake, signature: &[u8]) {
    fresh_with(f, signature, Some(good_sum().as_bytes()));
}

/// `fresh`, the release's tarball signed as `signature` says and its
/// `.sha256` holding `sum`, or not there: a release is made once, as the
/// code host keeps the first of a tag.
fn fresh_with(f: &Fake, signature: &[u8], sum: Option<&[u8]>) {
    released(f, TAG, signature, sum);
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

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    obeya::create(
        f,
        &w.l,
        &w.settings(),
        &w.repo,
        &w.secrets,
        INDUSTRY_VERSION,
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .map(|()| said)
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

/// What is said of a tarball that passed both checks.
fn checked_line(tarball: &str) -> String {
    format!("{tarball}: signed with Obeya's key, and the hash its .sha256 names")
}

/// The good case: one regular file, its `.sha256` matching, its signature
/// Obeya's.
#[test]
fn the_program_comes_from_the_pinned_release_signed_with_obeyas_key() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [tarball, sum, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    assert_eq!(f.downloads(), 3, "each file once");
    // A private repository: read with a token of industry's app.
    assert_eq!(f.code.0.sent_by(&Actor::Operator), 0);
    assert!(said.contains(&checked_line(&tarball)), "{said:#?}");
    assert_eq!(
        std::fs::read_to_string(w.kept().join(sum)).unwrap(),
        good_sum()
    );
    let bin = w.kept().join("bin");
    assert_eq!(
        std::fs::read_to_string(bin.join("tehas-obeya")).unwrap(),
        PROGRAM
    );
    let names: Vec<_> = std::fs::read_dir(&bin)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["tehas-obeya"]);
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
    let [tarball, _, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    assert!(said.contains(&checked_line(&tarball)), "{said:#?}");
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
        std::fs::read(&tarball).unwrap(),
        obeya_fixture(&provision::layout::release::obeya_tarball(TAG, "x86_64"))
    );
}

/// A dangling link and a plain file where the program goes are cleared,
/// and the install goes on from the kept release.
#[test]
fn whatever_is_at_bin_is_cleared_and_the_install_goes_on() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let bin = w.kept().join("bin");
    let nowhere = w.kept().join("nowhere");
    for (what, make) in [
        (
            "a dangling link",
            Box::new(|b: &Path| std::os::unix::fs::symlink(&nowhere, b).unwrap())
                as Box<dyn Fn(&Path)>,
        ),
        (
            "a file",
            Box::new(|b: &Path| std::fs::write(b, "not a directory").unwrap()),
        ),
    ] {
        std::fs::remove_dir_all(&bin).unwrap();
        make(&bin);
        let again = Fake::default();
        fresh(&again);
        run(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(again.downloads(), 0, "{what}");
        let m = std::fs::symlink_metadata(&bin).unwrap();
        assert!(m.is_dir(), "{what}");
        assert_eq!(m.permissions().mode() & 0o777, 0o700, "{what}");
        assert_eq!(
            std::fs::read_to_string(bin.join("tehas-obeya")).unwrap(),
            PROGRAM,
            "{what}"
        );
        assert!(!nowhere.exists(), "{what}");
    }
}

/// A dangling link where the release is kept is cleared, and the release
/// downloaded again.
#[test]
fn a_dangling_link_for_the_kept_release_is_cleared() {
    let w = world();
    let kept = w.kept();
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(kept.with_file_name("nowhere"), &kept).unwrap();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.downloads(), 3);
    assert!(std::fs::symlink_metadata(&kept).unwrap().is_dir());
}

#[test]
fn a_kept_sha256_changed_since_is_downloaded_again() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [_, sum, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    std::fs::write(w.kept().join(&sum), format!("{}\n", "0".repeat(64))).unwrap();
    let again = Fake::default();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again.downloads(), 3);
    assert_eq!(
        std::fs::read_to_string(w.kept().join(&sum)).unwrap(),
        good_sum()
    );
}

fn refused_before_any_container(f: &Fake, w: &World) -> String {
    let got = run(f, w);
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
    fresh_signed(&f, &obeya_fixture("as-industry.minisig"));
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("not as \"tehas-obeya v1.0.0"), "{e}");

    // Industry's own signature, made with another key.
    let w = world();
    let f = Fake::default();
    fresh_signed(&f, fixture("release.txt.minisig").as_bytes());
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("Obeya v1.0.0"), "{e}");
    assert!(!w.kept().join("bin").exists());

    // Signed by Obeya's key, and the settings name another key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = Fake::default();
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("the signature does not hold"), "{e}");
}

#[test]
fn a_release_not_on_github_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.0.0\"", "tag = \"v2.0.0\"");
    let f = Fake::default();
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("Obeya v2.0.0"), "{e}");
}

/// v1.0.0's tarball and signature, released as v1.0.1 with a `.sha256` that
/// holds: the signature names its own tag, so it does not stand for another.
#[test]
fn a_release_signed_for_another_tag_is_refused_before_anything_is_unpacked() {
    let w = world();
    w.industry_toml("tag = \"v1.0.0\"", "tag = \"v1.0.1\"");
    let f = Fake::default();
    let [old_tarball, _, old_sig] = provision::layout::release::obeya_files(TAG, "x86_64");
    let [tarball, sum, sig] = provision::layout::release::obeya_files("v1.0.1", "x86_64");
    let data = obeya_fixture(&old_tarball);
    let line = sum_line(&tarball, &data);
    let signature = obeya_fixture(&old_sig);
    let _ = f.code.0.clone().release(
        "v1.0.1",
        &[
            (tarball.as_str(), data.as_slice()),
            (sig.as_str(), signature.as_slice()),
            (sum.as_str(), line.as_bytes()),
        ],
    );
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(
        e.contains(&format!("not as \"tehas-obeya v1.0.1 {tarball}\"")),
        "{e}"
    );
    assert!(!obeya::releases(&w.l).join("v1.0.1").join("bin").exists());
}

/// Refused before any container, with nothing unpacked.
fn refused_unpacked_nothing(f: &Fake, w: &World) -> String {
    let e = refused_before_any_container(f, w);
    assert!(!w.kept().join("bin").exists(), "{e}");
    e
}

/// `sum` as [`TAG`]'s `.sha256`, refused with `want` in the refusal.
fn refused_for_sum(sum: Option<&str>, want: &str) {
    let w = world();
    let f = Fake::default();
    let [_, _, sig] = provision::layout::release::obeya_files(TAG, "x86_64");
    fresh_with(&f, &obeya_fixture(&sig), sum.map(str::as_bytes));
    let e = refused_unpacked_nothing(&f, &w);
    assert!(e.starts_with("Obeya v1.0.0: "), "{e}");
    assert!(e.contains(want), "{sum:?}: {e}");
}

#[test]
fn a_sha256_that_does_not_match_the_tarball_is_refused_before_anything_is_unpacked() {
    let [tarball, _, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    let other = format!("{}  {tarball}\n", "0".repeat(64));
    let want = format!("{tarball}: its SHA-256 is not the one {tarball}.sha256 names");
    refused_for_sum(Some(&other), &want);
    // The hash of another file, in the right shape.
    let other = format!("{}  {tarball}\n", sha256_hex(b"something else"));
    refused_for_sum(Some(&other), &want);
}

#[test]
fn a_release_with_no_sha256_is_refused_before_anything_is_unpacked() {
    let [_, sum, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    refused_for_sum(None, &format!("the release v1.0.0 has no {sum}"));
}

#[test]
fn a_malformed_sha256_is_refused_before_anything_is_unpacked() {
    let [tarball, sum, _] = provision::layout::release::obeya_files(TAG, "x86_64");
    let hex = sha256_hex(&obeya_fixture(&tarball));
    let want = format!("{sum} is not the line sha256sum writes for {tarball}");
    for bad in [
        String::new(),
        "\n".to_owned(),
        format!("{hex}\n"),
        format!("{hex}  {tarball}"),
        format!("{hex} {tarball}\n"),
        format!("{hex}   {tarball}\n"),
        format!("{hex} *{tarball}\n"),
        format!("{hex}  ./{tarball}\n"),
        format!("{hex}  {tarball}\r\n"),
        format!("{hex}  {tarball}\n\n"),
        format!("{hex}  {tarball}\n{hex}  {tarball}\n"),
        format!(" {hex}  {tarball}\n"),
        format!("{}  {tarball}\n", hex.to_uppercase()),
        format!("{}  {tarball}\n", &hex[1..]),
        format!("{hex}0  {tarball}\n"),
        format!("{}g  {tarball}\n", &hex[1..]),
        format!("{hex}  tehas-obeya-v1.0.1-linux-x86_64.tar.gz\n"),
        format!("SHA256 ({tarball}) = {hex}\n"),
    ] {
        refused_for_sum(Some(&bad), &want);
    }
}

/// A tarball signed as Obeya's whose `.sha256` holds, which holds a
/// `README` beside the program: the unpack's own refusal stops the run.
#[test]
fn a_signed_tarball_that_holds_more_than_the_program_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.0.0\"", "tag = \"v1.0.1\"");
    let f = Fake::default();
    let [tarball, _, sig] = provision::layout::release::obeya_files("v1.0.1", "x86_64");
    let sum = sum_line(&tarball, &obeya_fixture(&tarball));
    released(&f, "v1.0.1", &obeya_fixture(&sig), Some(sum.as_bytes()));
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(
        e.contains(&format!(
            "{tarball} holds more than tehas-obeya: \"README\" too"
        )),
        "{e}"
    );
    let kept = obeya::releases(&w.l).join("v1.0.1");
    assert!(kept.join(&tarball).is_file());
    assert!(!kept.join("bin").exists());
}

#[test]
fn an_architecture_with_no_release_is_refused() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["uname -m"], 0, "riscv64\n");
    let e = refused_before_any_container(&f, &w);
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
        "\n[obeya.release]\ntag = \"v1.0.0\"\nkey = \"obeya-minisign.pub\"\n",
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
        INDUSTRY_VERSION,
        &mut |_| {},
    ) {
        Err(Stop::Settings(e)) => assert!(e.contains("obeya-minisign.pub"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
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
        "9.8.7",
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
