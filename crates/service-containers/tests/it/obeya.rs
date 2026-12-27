//! `industry annex apply obeya` against a fake runner and a fake GitHub:
//! what is refused before any machine, that the program comes only from a release signed with Obeya's
//! key, that no factory is touched, and that no secret is on a command line.

use crate::common::{self, Fake, World};

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use base64::Engine;
use provision::{Op, Service, Times};
// The trait that gives an Ed25519 key pair its public half.
use ring::signature::KeyPair as _;
use serde_json::json;
use service_containers::obeya;
use service_containers::workshop::{self, ANNEX_VIEW_SET, ANNEX_VIEWS, SERVED_BY, ServedBy, Stop};
use service_containers::{
    ANNEX_ANSWER_RETRIES, AnnexPair, annex_clear_view, annex_names_problems, annex_releases,
};
use settings::view::Obeya;
use settings::view::{ObeyaNames, Sites};
use tehas_ports::fake::World as CodeWorld;
use tehas_ports::{Actor, Scope};

mod slow_start;

const APP_KEY: &str = common::APP_KEY;
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../provision/tests/fixtures");
/// Obeya's releases for these tests, made as its `scripts/pack-release.sh`
/// makes them and signed with a key made for them, whose secret half was
/// thrown away: `key.pub`; v1.1.0-beta.1's tarball, which holds [`PROGRAM`] as
/// `tehas-obeya` alone, signed as Obeya's and, in `as-industry.minisig`, as
/// industry's; and v1.1.0-beta.2's, signed as Obeya's, which holds a `README` too.
/// Each tag's declaration, `tehas-obeya-<tag>-requires.json`, is Obeya
/// v2.0.0-alpha.4's own (`gateway` and `obeya` at 2.0), signed as Obeya's;
/// v1.1.0-beta.1's is also signed as industry's (`as-industry.requires.minisig`),
/// and two more are signed as v1.1.0-beta.1's: `misfit.requires.json`, which
/// needs `obeya` 2.1, and `requires-2.requires.json`, whose `requires` is 2.
const OBEYA_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/obeya");
const GATEWAY_KEY: &str = common::GATEWAY_KEY;
const OBEYA_KEY: &str = "obeya-key-0123456789abcdefghijklmnopqrstu";
pub(crate) const SANDBOXED: &str = "Name:\ttehas-obeya\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// Obeya's fixed address on the example's bridge, the third fixed one.
pub(crate) const ADDRESS: &str = "192.0.2.252";
/// The release the fixtures above were signed for, which the settings name:
/// industry names no Obeya release, so any tag whose declaration fits runs,
/// and the fixtures' key has no secret half left to sign another tag with.
const TAG: &str = "v1.1.0-beta.1";
/// The APIs industry v2.1.0 served, as `api/versions.toml` held them at that
/// tag, which the fixtures' misfit is made against; main.rs passes in
/// `industry::SERVED_APIS`.
const SERVED: &[(&str, &str)] = &[
    ("obeya", "2.0"),
    ("view-list", "2.0"),
    ("a2ui", "2.0"),
    ("gateway", "2.0"),
];
/// The APIs industry serves now, as `api/versions.toml` holds them: the
/// samples tehas-obeya reads are written with this table, as
/// `industry annex apply obeya` writes it from `industry::SERVED_APIS`.
const SERVED_NOW: &[(&str, &str)] = &[
    ("obeya", "2.3"),
    ("view-list", "2.0"),
    ("a2ui", "2.0"),
    ("gateway", "2.0"),
];

/// `door` is left out, which no annex builds on yet, as `api/versions.toml`
/// says there.
#[test]
fn the_samples_are_written_with_the_apis_that_are_served_now() {
    let served = wire::SERVED_APIS.iter().filter(|(api, _)| *api != "door");
    let served: Vec<_> = served.copied().collect();
    assert_eq!(SERVED_NOW, served, "SERVED_NOW and api/versions.toml");
}

/// The version main.rs passes in, industry's; a version that is no crate's.
const INDUSTRY_VERSION: &str = "9.8.7";
/// The program in the release's tarball.
const PROGRAM: &str = "the program";
/// Obeya's entry of the annex registry: every name, path and word the
/// recipe reads now lives there, and these tests read it there too, so no
/// expectation is written from a second place (#2527 A2).
const SPEC: &settings::view::annex::Spec = &settings::view::annex::OBEYA;
const CONTAINER: &str = SPEC.name;
const CONFIG: &str = SPEC.config;
const SECRETS: &str = SPEC.secrets;
const KEY_FILE: &str = SPEC.key_file;

/// The release files of the entry's program: the names the apply downloads,
/// read the way the recipe reads them.
fn files(tag: &str, arch: &str) -> [String; 3] {
    provision::layout::annex_files(SPEC.program, tag, arch)
}

fn requires_files(tag: &str) -> [String; 2] {
    provision::layout::annex_requires(SPEC.program, tag)
}

fn tarball_of(tag: &str, arch: &str) -> String {
    provision::layout::annex_tarball(SPEC.program, tag, arch)
}

/// What the recipe finds wrong with the names on a host whose sites are
/// served under `suffix`.
fn names_problems(o: &Obeya, suffix: &str) -> Vec<String> {
    annex_names_problems(
        SPEC,
        o.workshop.as_ref().and_then(|w| w.url.as_deref()),
        &o.section.url,
        suffix,
    )
}

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
    annexes = [\"obeya\"]\n";
const OBEYA: &str = "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\n\
    [annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n\n\
    [annex.obeya.release]\ntag = \"v1.1.0-beta.1\"\nkey = \"obeya-minisign.pub\"\n";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

fn obeya_fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(OBEYA_FIXTURES).join(name)).unwrap()
}

/// Answers a command line that holds every part of a key, the key with the
/// most text first; anything else exits 0.
/// A host whose code host has Obeya's private repository.
pub(crate) fn fake() -> Fake {
    Fake::new(Some((
        SPEC.repo,
        CodeWorld::new().named(SPEC.repo).private(),
    )))
}

/// Each file downloaded from the release, the three reads of it aside (the
/// list of files it carries is asked first, and the release is read once
/// per download, the tarball's only for a release whose declaration fits).
fn downloads(f: &Fake) -> u64 {
    f.code()
        .sent_by(&Actor::Ours(Scope::Files))
        .saturating_sub(3)
}

/// The container there from an earlier run, and running.
fn there(f: &Fake) {
    common::there(f, &SUITE);
}

/// The digest a run recorded, as the container keeps it.
fn applied(f: &Fake, digest: &str) {
    common::applied(f, &SUITE, digest);
}

/// The Obeya suite: its section, its names, its key and its release,
/// against the fixture of the service suites.
const SUITE: common::Suite = common::Suite {
    dir: "industry-obeya-create",
    workshop: WORKSHOP,
    section: OBEYA,
    factory_off: "annexes = []",
    service: Service::Obeya,
    unit: "tehas-obeya",
    sandboxed: SANDBOXED,
    applied: "/var/lib/tehas-obeya.applied",
    route: "/annex/obeya/serves",
    app_key_env: "INDUSTRY_GITHUB_APP_KEY",
    service_key_env: "INDUSTRY_ANNEX_OBEYA_KEY",
    service_key: OBEYA_KEY,
};

impl World {
    /// Obeya's view of the loaded settings.
    fn obeya(&self) -> Obeya {
        Obeya::of(&self.settings()).expect("[annex.obeya]")
    }

    /// Where the release of [`TAG`] is kept on the host.
    fn kept(&self) -> PathBuf {
        annex_releases(&self.l, SPEC).join(TAG)
    }
}

fn all_secrets() -> Vec<(&'static str, String)> {
    common::all_secrets(&SUITE)
}

/// The example settings with `[workshop]` and `[annex.obeya]`, Obeya on, its
/// release pinned with the test key's public half in the settings, and a
/// second factory, acme-api, that turns it off for itself.
fn world() -> World {
    common::world(&SUITE, |l, repo| {
        std::fs::write(repo.join("obeya-minisign.pub"), obeya_fixture("key.pub")).unwrap();
        roots_above(l);
    })
}

/// The folders above Obeya's releases written by their owner alone, as on
/// a host, the owner standing in for root: the umask of the tests may let
/// the group write.
fn roots_above(l: &provision::layout::Layout) {
    let lib = l.root.join("var/lib");
    std::fs::create_dir_all(&lib).unwrap();
    for at in [l.root.clone(), l.root.join("var"), lib] {
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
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
/// signed as `signature` says, with `sum` as its `.sha256`, or none, and the
/// tag's declaration and its signature from the fixtures.
fn released(f: &Fake, tag: &str, signature: &[u8], sum: Option<&[u8]>) {
    released_declaring(f, tag, signature, sum, Some(declared(tag)));
}

/// The fixtures' declaration of `tag` and its signature, as Obeya's.
fn declared(tag: &str) -> (Vec<u8>, Vec<u8>) {
    let [requires, sig] = requires_files(tag);
    (obeya_fixture(&requires), obeya_fixture(&sig))
}

/// `released`, with `requires` as the declaration and its signature, or
/// none: a release made before Obeya declared anything.
fn released_declaring(
    f: &Fake,
    tag: &str,
    signature: &[u8],
    sum: Option<&[u8]>,
    requires: Option<(Vec<u8>, Vec<u8>)>,
) {
    let [tarball, sum_name, sig] = files(tag, "x86_64");
    let [requires_name, requires_sig] = requires_files(tag);
    let data = obeya_fixture(&tarball);
    let mut files = vec![
        (tarball.as_str(), data.as_slice()),
        (sig.as_str(), signature),
    ];
    if let Some(sum) = sum {
        files.push((sum_name.as_str(), sum));
    }
    if let Some((text, sig)) = &requires {
        files.push((requires_name.as_str(), text.as_slice()));
        files.push((requires_sig.as_str(), sig.as_slice()));
    }
    let _ = f.code().clone().release(tag, &files);
}

/// The `.sha256` of [`TAG`]'s tarball, as its release writes it.
fn good_sum() -> String {
    let [tarball, _, _] = files(TAG, "x86_64");
    sum_line(&tarball, &obeya_fixture(&tarball))
}

/// A well host with no Obeya container yet, and the release on GitHub.
fn fresh(f: &Fake) {
    let [_, _, sig] = files(TAG, "x86_64");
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
    common::well_host(f, &SUITE, ADDRESS);
}

/// The read of the workshop's settings clone's `industry.toml` in its
/// container, which the apply makes after the pull (#2528).
fn clone_read() -> String {
    format!(
        "cat -- {}/industry.toml",
        service_containers::workshop::CLONE
    )
}

/// The workshop's settings clone as the pull leaves it, pinning `tag`
/// (#2528): the host's settings with that tag. It wins over the clone
/// [`run`] gives.
fn clone_pins(f: &Fake, w: &World, tag: &str) {
    let text = std::fs::read_to_string(w.repo.join("industry.toml")).unwrap();
    let text = text.replace(&format!("tag = \"{TAG}\""), &format!("tag = \"{tag}\""));
    assert!(text.contains(&format!("tag = \"{tag}\"")), "{text}");
    f.answer(&[clone_read().as_str(), "cat"], 0, &text);
}

/// The workshop's settings clone as the pull leaves it on a host whose
/// checkout is the merged settings: pinning what the host's settings pin,
/// unless a test gave it another ([`clone_pins`]).
fn clone_pulled(f: &Fake, w: &World) {
    let text = std::fs::read_to_string(w.repo.join("industry.toml")).unwrap();
    f.answer(&[clone_read().as_str()], 0, &text);
}

/// [`service_containers::annex_create`] as `annex apply` calls it: under the
/// lock of the workshop's container, with the keys of the folder `secrets`.
fn annex_create(
    f: &Fake,
    l: &provision::layout::Layout,
    loaded: &provision::layout::Loaded,
    secrets: &Path,
    pair: AnnexPair<'_>,
    spec: &settings::view::annex::Spec,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let alone = workshop::alone(l, "annex apply")?;
    let read = || provision::create::tokens(secrets, loaded.checkout(), settings::MILLWRIGHT);
    let keys = workshop::Keys::under(&alone, &read);
    service_containers::annex_create(f, l, loaded, keys, pair, spec, say)
}

/// Run the apply, the workshop's settings clone [`clone_pulled`].
fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    run_listing(f, w, &[])
}

/// [`run`], the settings' `[[plugin]]` list naming `listed`, as main.rs
/// passes the names of the list it loaded (#2527 A3).
fn run_listing(f: &Fake, w: &World, listed: &[&str]) -> Result<Vec<String>, Stop> {
    clone_pulled(f, w);
    let listed: Vec<String> = listed.iter().map(|n| (*n).to_owned()).collect();
    let mut said = Vec::new();
    annex_create(
        f,
        &w.l,
        &w.loaded(),
        &w.secrets,
        AnnexPair {
            industry_version: INDUSTRY_VERSION,
            served_apis: SERVED,
            plugin_list: &listed,
            answer_retries: ANNEX_ANSWER_RETRIES,
        },
        SPEC,
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .map(|()| said)
}

/// What the running workshop serves Obeya for.
fn serves(f: &Fake, factories: &[&str]) {
    common::serves(f, &SUITE, factories);
}

/// The unit is on at boot and running.
fn running(f: &Fake) {
    common::running(f, &SUITE);
}

fn digest_of(f: &Fake) -> String {
    f.input_of("tehas-obeya.applied")
        .map(|t| t.trim().to_owned())
        .unwrap()
}

/// The digest a first run on a fresh host records.
fn applied_digest(w: &World) -> String {
    let f = fake();
    fresh(&f);
    run(&f, w).unwrap_or_else(|e| panic!("{e:?}"));
    digest_of(&f)
}

// --- The release ---------------------------------------------------------------

/// What is said of a tarball that passed both checks.
fn checked_line(tarball: &str) -> String {
    format!("{tarball}: signed with Obeya's key, and the hash its .sha256 names")
}

/// The release of these tests in the settings `repo` of another suite's host.
pub(crate) fn pins_the_release(l: &provision::layout::Layout, repo: &Path) {
    let key = TestKey::new().public_text();
    std::fs::write(repo.join("obeya-minisign.pub"), key).unwrap();
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let head = "\n[annex.obeya.release]";
    let (_, release) = OBEYA.split_once(head).unwrap();
    std::fs::write(toml, format!("{text}{head}{release}")).unwrap();
    roots_above(l);
}

/// `annex apply obeya` of [`pins_the_release`] on `f`, where a slow Obeya is
/// asked once.
pub(crate) fn applies(
    f: &Fake,
    l: &provision::layout::Layout,
    (repo, secrets): (&Path, &Path),
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let release = plugin_tarball(&room_files(ANNEX, VERSION));
    fresh_made_at(f, TAG, &TestKey::new(), &release);
    let text = std::fs::read_to_string(repo.join("industry.toml")).unwrap();
    f.answer(&[clone_read().as_str()], 0, &text);
    let loaded = provision::layout::load_settings(l, repo).unwrap_or_else(|p| panic!("{p}"));
    let pair = AnnexPair {
        industry_version: INDUSTRY_VERSION,
        served_apis: SERVED,
        plugin_list: &[],
        answer_retries: 0,
    };
    annex_create(f, l, &loaded, secrets, pair, SPEC, say)
}

/// The good case: one regular file, its `.sha256` matching, its signature
/// Obeya's.
#[test]
fn the_program_comes_from_the_named_release_signed_with_obeyas_key() {
    let w = world();
    let f = fake();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [tarball, sum, _] = files(TAG, "x86_64");
    assert_eq!(downloads(&f), 5, "each file once");
    // A private repository: read with a token of industry's app.
    assert_eq!(f.code().sent_by(&Actor::Operator), 0);
    assert!(said.contains(&checked_line(&tarball)), "{said:#?}");
    let [requires, _] = requires_files(TAG);
    assert!(
        said.contains(&format!("{requires}: signed with Obeya's key")),
        "{said:#?}"
    );
    assert!(
        said.contains(&format!("Obeya {TAG} fits this industry")),
        "{said:#?}"
    );
    assert_eq!(
        std::fs::read_to_string(w.kept().join(sum)).unwrap(),
        good_sum()
    );
    assert_eq!(
        std::fs::read(w.kept().join(&requires)).unwrap(),
        obeya_fixture(&requires)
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
        .find(|l| l.starts_with("install ") && l.contains("tehas-obeya"))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        push.contains(&bin.join("tehas-obeya").display().to_string()),
        "{push}"
    );
}

/// The release is kept, unpacked and installed from a folder of root's
/// alone, outside the industry user's home, whose owner could rename a
/// folder there and put another in its place: nothing is kept under that
/// home, and the folder is mode 700.
#[test]
fn the_release_is_kept_in_a_folder_of_roots_alone() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let roots = w.l.root.join("var/lib/industry-obeya");
    assert_eq!(annex_releases(&w.l, SPEC), roots);
    assert!(w.kept().starts_with(&roots), "{}", w.kept().display());
    assert!(!w.kept().starts_with(w.l.home()));
    assert!(!w.l.home().join("obeya").exists());
    let mode = std::fs::metadata(&roots).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let ran = f.ran();
    let push = ran
        .iter()
        .find(|l| l.starts_with("install ") && l.contains("tehas-obeya"))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        push.contains(
            &roots
                .join(TAG)
                .join("bin/tehas-obeya")
                .display()
                .to_string()
        ),
        "{push}"
    );
}

/// A program at a path another user could change is not installed: a
/// folder above it others can write stops the run with the path and the
/// reason before any container is touched, and a link in place of root's
/// folder stops it earlier still, at the clear of the kept sets, which
/// never goes through a link (#2527 A2).
#[test]
fn a_program_another_user_could_change_is_not_installed() {
    let refused = |w: &World| -> String {
        let f = fake();
        fresh(&f);
        let e = match run(&f, w) {
            Err(Stop::Failed(e)) => e,
            other => panic!("{other:?}"),
        };
        let ran = f.ran();
        // Nothing was run on the host: no container, no install.
        assert!(ran.is_empty(), "{ran:#?}");
        e
    };
    let why = ": root installs no program another user could change or move";

    let w = world();
    let lib = w.l.root.join("var/lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o777)).unwrap();
    let e = refused(&w);
    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        e.contains(&format!(
            "{} can be written by others than root{why}",
            lib.display()
        )),
        "{e}"
    );

    let w = world();
    let home = w.l.home().join("obeya");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(annex_releases(&w.l, SPEC).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&home, annex_releases(&w.l, SPEC)).unwrap();
    let e = refused(&w);
    // The clear of the kept sets runs at the very top and speaks first:
    // nothing is deleted through a link, so the run stops at that check
    // and its reason (#2527 A2).
    assert!(
        e.contains(&format!(
            "{}: a link where the releases folder should be",
            annex_releases(&w.l, SPEC).display()
        )),
        "{e}"
    );
}

#[test]
fn a_kept_release_is_checked_again_and_not_downloaded() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let digest = digest_of(&f);

    let again = fake();
    fresh(&again);
    again.running(Service::Obeya);
    running(&again);
    applied(&again, &digest);
    let said = run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&again), 0);
    let [tarball, _, _] = files(TAG, "x86_64");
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
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let tarball = w.kept().join(tarball_of(TAG, "x86_64"));
    std::fs::write(&tarball, "something else").unwrap();
    let again = fake();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&again), 5);
    assert_eq!(
        std::fs::read(&tarball).unwrap(),
        obeya_fixture(&tarball_of(TAG, "x86_64"))
    );
}

/// A dangling link and a plain file where the program goes are cleared,
/// and the install goes on from the kept release.
#[test]
fn whatever_is_at_bin_is_cleared_and_the_install_goes_on() {
    let w = world();
    let f = fake();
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
        let again = fake();
        fresh(&again);
        run(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(downloads(&again), 0, "{what}");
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

/// A link where the release is kept is refused, and followed by nothing:
/// the kept sets are root's alone and the apply runs as root, so the clear
/// of the kept sets never goes through a link, and the run stops before
/// anything of the release is asked for (#2527 A2).
#[test]
fn a_link_for_the_kept_release_is_refused_and_not_followed() {
    let w = world();
    let kept = w.kept();
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    let target = w.root.join("elsewhere");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("vouched.json"), r#"{"tag":"v1.1.0-beta.1"}"#).unwrap();
    std::os::unix::fs::symlink(&target, &kept).unwrap();
    let f = fake();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("link"), "{e}"),
        other => panic!("not refused as a failure: {other:?}"),
    }
    assert_eq!(downloads(&f), 0, "the refused run downloaded past the link");
    assert!(
        target.join("vouched.json").exists(),
        "something was deleted through the link"
    );
    assert!(
        std::fs::symlink_metadata(&kept)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link itself was taken instead"
    );
}

#[test]
fn a_kept_sha256_changed_since_is_downloaded_again() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [_, sum, _] = files(TAG, "x86_64");
    std::fs::write(w.kept().join(&sum), format!("{}\n", "0".repeat(64))).unwrap();
    let again = fake();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&again), 5);
    assert_eq!(
        std::fs::read_to_string(w.kept().join(&sum)).unwrap(),
        good_sum()
    );
}

fn refused_before_any_container(f: &Fake, w: &World) -> String {
    let got = run(f, w);
    let calls = f.port().calls();
    assert!(calls.is_empty(), "{calls:#?}");
    match got {
        Err(Stop::Failed(e)) => e,
        other => panic!("not refused as a failure: {other:?}"),
    }
}

#[test]
fn a_release_not_signed_as_obeyas_is_refused_before_any_container() {
    // Signed with the right key as industry's file.
    let w = world();
    let f = fake();
    fresh_signed(&f, &obeya_fixture("as-industry.minisig"));
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("not as \"tehas-obeya v1.1.0-beta.1"), "{e}");

    // Industry's own signature, made with another key.
    let w = world();
    let f = fake();
    fresh_signed(&f, fixture("release.txt.minisig").as_bytes());
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("Obeya v1.1.0-beta.1"), "{e}");
    assert!(!w.kept().join("bin").exists());

    // Signed by Obeya's key, and the settings name another key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = fake();
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("the signature does not hold"), "{e}");
}

#[test]
fn a_release_not_on_github_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v2.0.0\"");
    let f = fake();
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("Obeya v2.0.0"), "{e}");
}

/// v1.1.0-beta.1's tarball and signature, released as v1.1.0-beta.2 with a `.sha256` that
/// holds: the signature names its own tag, so it does not stand for another.
#[test]
fn a_release_signed_for_another_tag_is_refused_before_anything_is_unpacked() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    let f = fake();
    let [old_tarball, _, old_sig] = files(TAG, "x86_64");
    let [tarball, sum, sig] = files("v1.1.0-beta.2", "x86_64");
    let data = obeya_fixture(&old_tarball);
    let line = sum_line(&tarball, &data);
    let signature = obeya_fixture(&old_sig);
    let [requires, requires_sig] = requires_files("v1.1.0-beta.2");
    let (text, text_sig) = declared("v1.1.0-beta.2");
    let _ = f.code().clone().release(
        "v1.1.0-beta.2",
        &[
            (tarball.as_str(), data.as_slice()),
            (sig.as_str(), signature.as_slice()),
            (sum.as_str(), line.as_bytes()),
            (requires.as_str(), text.as_slice()),
            (requires_sig.as_str(), text_sig.as_slice()),
        ],
    );
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(
        e.contains(&format!("not as \"tehas-obeya v1.1.0-beta.2 {tarball}\"")),
        "{e}"
    );
    assert!(
        !annex_releases(&w.l, SPEC)
            .join("v1.1.0-beta.2")
            .join("bin")
            .exists()
    );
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
    let f = fake();
    let [_, _, sig] = files(TAG, "x86_64");
    fresh_with(&f, &obeya_fixture(&sig), sum.map(str::as_bytes));
    let e = refused_unpacked_nothing(&f, &w);
    assert!(e.starts_with("Obeya v1.1.0-beta.1: "), "{e}");
    assert!(e.contains(want), "{sum:?}: {e}");
}

#[test]
fn a_sha256_that_does_not_match_the_tarball_is_refused_before_anything_is_unpacked() {
    let [tarball, _, _] = files(TAG, "x86_64");
    let other = format!("{}  {tarball}\n", "0".repeat(64));
    let want = format!("{tarball}: its SHA-256 is not the one {tarball}.sha256 names");
    refused_for_sum(Some(&other), &want);
    // The hash of another file, in the right shape.
    let other = format!("{}  {tarball}\n", sha256_hex(b"something else"));
    refused_for_sum(Some(&other), &want);
}

#[test]
fn a_release_with_no_sha256_is_refused_before_anything_is_unpacked() {
    let [_, sum, _] = files(TAG, "x86_64");
    refused_for_sum(None, &format!("the release v1.1.0-beta.1 has no {sum}"));
}

#[test]
fn a_malformed_sha256_is_refused_before_anything_is_unpacked() {
    let [tarball, sum, _] = files(TAG, "x86_64");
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
        format!("{hex}  tehas-obeya-v1.1.0-beta.2-linux-x86_64.tar.gz\n"),
        format!("SHA256 ({tarball}) = {hex}\n"),
    ] {
        refused_for_sum(Some(&bad), &want);
    }
}

// --- The declaration ------------------------------------------------------------

/// A release with no declaration, as every Obeya release before
/// v2.0.0-alpha.4: the tag is refused as a setting (78), naming the missing
/// file, before any container and with nothing unpacked
/// (docs/specs/2026-12-01-ui-layer.md, section 11.4).
#[test]
fn a_release_that_declares_nothing_is_refused_as_a_setting_before_any_container() {
    let [_, _, sig] = files(TAG, "x86_64");
    let [requires, requires_sig] = requires_files(TAG);
    let (text, _) = declared(TAG);
    for (what, given, missing) in [
        ("no declaration", None, &requires),
        (
            "a declaration with no signature",
            Some(text.clone()),
            &requires_sig,
        ),
    ] {
        let w = world();
        let f = fake();
        let sum = good_sum();
        if let Some(text) = &given {
            // A release with the declaration and not its signature.
            let [tarball, sum_name, _] = files(TAG, "x86_64");
            let data = obeya_fixture(&tarball);
            let signature = obeya_fixture(&sig);
            let _ = f.code().clone().release(
                TAG,
                &[
                    (tarball.as_str(), data.as_slice()),
                    (sig.as_str(), signature.as_slice()),
                    (sum_name.as_str(), sum.as_bytes()),
                    (requires.as_str(), text.as_slice()),
                ],
            );
        } else {
            released_declaring(&f, TAG, &obeya_fixture(&sig), Some(sum.as_bytes()), None);
        }
        f.answer(&["uname -m"], 0, "x86_64\n");
        common::well_host(&f, &SUITE, ADDRESS);
        let got = run(&f, &w);
        let calls = f.port().calls();
        assert!(calls.is_empty(), "{what}: {calls:#?}");
        let e = match got {
            Err(Stop::Settings(e)) => e,
            other => panic!("{what}: not refused as a setting: {other:?}"),
        };
        assert_eq!(
            e,
            format!(
                "industry.toml: [annex.obeya.release] tag {TAG}: this release does not say \
                 which industry it fits (the release {TAG} has no {missing}); set a tag of an \
                 Obeya release that declares it (deploy/README.md, \"Obeya\")"
            ),
            "{what}"
        );
        assert!(!w.kept().join("bin").exists(), "{what}");
    }
}

/// The refusal of a release with no declaration comes from what the release
/// carries, read as a value, and not from the words of a failed download:
/// the run is refused before any file of the release is asked for, and
/// leaves nothing of it on the host's disk (#2499).
#[test]
fn a_release_that_declares_nothing_is_refused_before_its_files_are_asked_for() {
    let w = world();
    let f = fake();
    let [_, _, sig] = files(TAG, "x86_64");
    released_declaring(
        &f,
        TAG,
        &obeya_fixture(&sig),
        Some(good_sum().as_bytes()),
        None,
    );
    fresh(&f);
    let [requires, _] = requires_files(TAG);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(
            e.contains(&format!("(the release {TAG} has no {requires})")),
            "{e}"
        ),
        other => panic!("not refused as a setting: {other:?}"),
    }
    let calls = f.port().calls();
    assert!(calls.is_empty(), "{calls:#?}");
    assert_eq!(downloads(&f), 0);
    assert!(
        !w.kept().exists(),
        "a release refused for carrying no declaration leaves no folder: {}",
        w.kept().display()
    );
}

/// The declaration is checked as the tarball is: signed with Obeya's key,
/// its trusted comment naming that file of that tag. Signed as industry's,
/// or for another tag, it is refused before any container, with nothing
/// unpacked.
#[test]
fn a_declaration_not_signed_as_obeyas_for_its_tag_is_refused_before_any_container() {
    let [requires, _] = requires_files(TAG);
    let [_, _, sig] = files(TAG, "x86_64");
    let (text, _) = declared(TAG);

    // Signed with the right key as industry's file.
    let w = world();
    let f = fake();
    let as_industry = obeya_fixture("as-industry.requires.minisig");
    released_declaring(
        &f,
        TAG,
        &obeya_fixture(&sig),
        Some(good_sum().as_bytes()),
        Some((text.clone(), as_industry)),
    );
    fresh(&f);
    let e = refused_unpacked_nothing(&f, &w);
    assert!(
        e.contains(&format!("not as \"tehas-obeya {TAG} {requires}\"")),
        "{e}"
    );

    // v1.1.0-beta.2's declaration, released as v1.1.0-beta.1's.
    let w = world();
    let f = fake();
    let (other, other_sig) = declared("v1.1.0-beta.2");
    released_declaring(
        &f,
        TAG,
        &obeya_fixture(&sig),
        Some(good_sum().as_bytes()),
        Some((other, other_sig)),
    );
    fresh(&f);
    let e = refused_unpacked_nothing(&f, &w);
    assert!(
        e.contains(&format!("not as \"tehas-obeya {TAG} {requires}\"")),
        "{e}"
    );
}

/// The release `TAG` declaring the fixture `name` (signed as `TAG`'s
/// declaration), refused as a setting before any container, with nothing
/// unpacked: the refusal.
fn misfit_refused(name: &str) -> String {
    let w = world();
    let f = fake();
    let [_, _, sig] = files(TAG, "x86_64");
    released_declaring(
        &f,
        TAG,
        &obeya_fixture(&sig),
        Some(good_sum().as_bytes()),
        Some((
            obeya_fixture(name),
            obeya_fixture(&format!("{name}.minisig")),
        )),
    );
    fresh(&f);
    let got = run(&f, &w);
    let calls = f.port().calls();
    assert!(calls.is_empty(), "{calls:#?}");
    assert!(!w.kept().join("bin").exists());
    match got {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    }
}

/// A release that needs a later minor of an API than industry serves is
/// refused with 78, naming the API and both versions, before any container
/// and with nothing unpacked (docs/specs/2026-12-01-ui-layer.md, 11.4).
#[test]
fn a_release_that_does_not_fit_is_refused_as_a_setting_before_any_container() {
    assert_eq!(
        misfit_refused("misfit.requires.json"),
        format!(
            "industry.toml: [annex.obeya.release] tag {TAG} does not fit this industry: it \
             needs obeya 2.1, and this industry serves obeya 2.0"
        )
    );
}

/// A release that does not fit is refused before its tarball is asked for:
/// the declaration and its signature come first, and nothing of a release
/// that will be refused is downloaded (#2500).
#[test]
fn a_release_that_does_not_fit_downloads_no_tarball() {
    let w = world();
    let f = fake();
    let [_, _, sig] = files(TAG, "x86_64");
    released_declaring(
        &f,
        TAG,
        &obeya_fixture(&sig),
        Some(good_sum().as_bytes()),
        Some((
            obeya_fixture("misfit.requires.json"),
            obeya_fixture("misfit.requires.json.minisig"),
        )),
    );
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(
            e.contains(
                "does not fit this industry: it needs obeya 2.1, and this industry serves \
                 obeya 2.0"
            ),
            "{e}"
        ),
        other => panic!("not refused as a setting: {other:?}"),
    }
    let calls = f.port().calls();
    assert!(calls.is_empty(), "{calls:#?}");
    let kept = w.kept();
    let [tarball, sum, sig] = files(TAG, "x86_64");
    for file in [tarball, sum, sig] {
        assert!(!kept.join(&file).exists(), "{file} was downloaded");
    }
    // The declaration and its signature are there: they are what was read
    // and refused on.
    let [requires, requires_sig] = requires_files(TAG);
    assert_eq!(
        std::fs::read(kept.join(&requires)).unwrap(),
        obeya_fixture("misfit.requires.json")
    );
    assert_eq!(
        std::fs::read(kept.join(&requires_sig)).unwrap(),
        obeya_fixture("misfit.requires.json.minisig")
    );
    assert!(!kept.join("bin").exists());
}

/// A declaration of a shape this industry does not read fails closed.
#[test]
fn a_declaration_of_another_shape_is_refused_as_a_setting_before_any_container() {
    assert_eq!(
        misfit_refused("requires-2.requires.json"),
        format!(
            "industry.toml: [annex.obeya.release] tag {TAG} does not fit this industry: its \
             declaration is \"requires\" 2, and this industry reads 1"
        )
    );
}

/// A tarball signed as Obeya's whose `.sha256` holds, which holds a
/// `README` beside the program: the unpack's own refusal stops the run.
#[test]
fn a_signed_tarball_that_holds_more_than_the_program_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    let f = fake();
    let [tarball, _, sig] = files("v1.1.0-beta.2", "x86_64");
    let sum = sum_line(&tarball, &obeya_fixture(&tarball));
    released(
        &f,
        "v1.1.0-beta.2",
        &obeya_fixture(&sig),
        Some(sum.as_bytes()),
    );
    fresh(&f);
    let e = refused_before_any_container(&f, &w);
    assert!(
        e.contains(&format!(
            "{tarball} holds \"README\": besides tehas-obeya it may hold only files under plugin/"
        )),
        "{e}"
    );
    let kept = annex_releases(&w.l, SPEC).join("v1.1.0-beta.2");
    assert!(kept.join(&tarball).is_file());
    assert!(!kept.join("bin").exists());
}

/// A repository the stranger is shown is read on the stranger's eye:
/// every read goes out as a stranger, no token is minted, and the tarball
/// and the declaration land checked. No child stands here.
#[test]
fn a_shown_repository_is_read_on_the_strangers_eye_and_nothing_is_minted() {
    let w = world();
    let f = Fake::new(Some((SPEC.repo, CodeWorld::new().named(SPEC.repo))));
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        f.eyes(),
        [(SPEC.repo.to_owned(), true)],
        "asked of the runner"
    );
    // The asking, the carried list, the release once per download, five files.
    assert_eq!(f.code().sent_by(&Actor::Anonymous), 9, "each read once");
    assert_eq!(
        f.code().sent(),
        f.code().sent_by(&Actor::Anonymous),
        "every read went out as a stranger"
    );
    assert_eq!(
        f.code().sent_by(&Actor::Ours(Scope::Files)),
        0,
        "no read carried a token"
    );
    assert!(
        f.code().minted().is_empty(),
        "a shown repository mints nothing"
    );
    let [tarball, sum, sig] = files(TAG, "x86_64");
    let [requires, requires_sig] = requires_files(TAG);
    for name in [&tarball, &sum, &sig, &requires, &requires_sig] {
        assert!(w.kept().join(name).is_file(), "{name} did not land");
    }
    assert_eq!(
        std::fs::read(w.kept().join(&tarball)).unwrap(),
        obeya_fixture(&tarball)
    );
    assert_eq!(
        std::fs::read(w.kept().join(&requires)).unwrap(),
        obeya_fixture(&requires)
    );
    assert!(said.contains(&checked_line(&tarball)), "{said:#?}");
    let declared = format!("{requires}: signed with Obeya's key");
    assert!(said.contains(&declared), "{said:#?}");
}

/// A repository the stranger is not shown is read on the lent eye, and a
/// refusal of that eye ends the run: the run names its refusal, nothing is
/// downloaded, and no read goes out on the stranger's eye after the mint.
#[test]
fn a_refused_lent_eye_ends_the_run_with_no_try_as_a_stranger() {
    let w = world();
    let f = fake();
    f.refuse_lent_eye();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains(&format!("Obeya {TAG}")), "{e}");
            assert!(e.contains("no longer good"), "{e}");
        }
        other => panic!("the refused eye did not end the run: {other:?}"),
    }
    assert_eq!(
        f.eyes(),
        [(SPEC.repo.to_owned(), false)],
        "the asking answered on the lent eye"
    );
    let at_mint = f.stranger_reads_at_mint().expect("the mint stood");
    assert_eq!(
        f.code().sent_by(&Actor::Anonymous),
        at_mint,
        "no read went out on the stranger's eye after the mint"
    );
    assert_eq!(
        f.code().sent_by(&Actor::Ours(Scope::Files)),
        0,
        "the refused lent eye answered no read"
    );
    assert_eq!(downloads(&f), 0, "nothing was downloaded");
    assert!(!w.kept().exists(), "the refused run left no release folder");
}

#[test]
fn an_architecture_with_no_release_is_refused() {
    let w = world();
    let f = fake();
    fresh(&f);
    f.answer(&["uname -m"], 0, "riscv64\n");
    let e = refused_before_any_container(&f, &w);
    assert!(e.contains("no release is built for riscv64"), "{e}");
    assert_eq!(downloads(&f), 0);
}

// --- No factory is touched ----------------------------------------------------

#[test]
fn create_touches_no_factory() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
}

#[test]
fn with_obeya_off_everywhere_its_container_is_turned_off() {
    let w = world();
    w.industry_toml("annexes = [\"obeya\"]\n", "annexes = []\n");
    let f = fake();
    fresh(&f);
    there(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
    let ran = f.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl disable --now tehas-obeya.service")),
        "{ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.starts_with("launch ")), "{ran:#?}");
    // Nothing to run, so nothing downloaded.
    assert_eq!(downloads(&f), 0);
}

// --- Refused before any machine ----------------------------------------------

fn refused_before_any_machine(w: &World) -> String {
    let f = fake();
    fresh(&f);
    let got = run(&f, w);
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
    assert_eq!(f.code().sent(), 0);
    match got {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    }
}

#[test]
fn a_bad_secret_stops_create_before_any_machine() {
    let w = world();
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_ANNEX_OBEYA_KEY");
    w.write_secrets(&s);
    assert!(refused_before_any_machine(&w).contains("INDUSTRY_ANNEX_OBEYA_KEY"));

    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_ANNEX_OBEYA_KEY");
    s.push(("INDUSTRY_ANNEX_OBEYA_KEY", "short".to_owned()));
    w.write_secrets(&s);
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("INDUSTRY_ANNEX_OBEYA_KEY") && !e.contains("short"),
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

    // No [annex.obeya.release]: nothing to run.
    let w = world();
    w.industry_toml(
        "\n[annex.obeya.release]\ntag = \"v1.1.0-beta.1\"\nkey = \"obeya-minisign.pub\"\n",
        "",
    );
    // The sentence names the verb that runs it, 2.1's.
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("[annex.obeya.release] is needed for annex apply obeya: "),
        "{e}"
    );

    // A key file that holds no key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), "a placeholder\n").unwrap();
    let e = refused_before_any_machine(&w);
    assert!(e.contains("not a minisign public key"), "{e}");

    // A key file gone since the settings were loaded.
    let w = world();
    let loaded = w.loaded();
    std::fs::remove_file(loaded.dir().join("obeya-minisign.pub")).unwrap();
    let f = fake();
    fresh(&f);
    match annex_create(
        &f,
        &w.l,
        &loaded,
        &w.secrets,
        AnnexPair {
            industry_version: INDUSTRY_VERSION,
            served_apis: SERVED,
            plugin_list: &[],
            answer_retries: ANNEX_ANSWER_RETRIES,
        },
        SPEC,
        &mut |_| {},
    ) {
        Err(Stop::Settings(e)) => assert!(e.contains("obeya-minisign.pub"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
}

/// The apply reads Obeya's release key from root's own copy of the
/// settings, never from the checkout the industry user can change: a key
/// written into the checkout after the load does not vouch for the release
/// (#2357).
#[test]
fn the_release_key_is_read_from_roots_copy() {
    let w = world();
    let loaded = w.loaded();
    assert_ne!(loaded.dir(), w.repo, "root loads from a copy");
    std::fs::write(
        w.repo.join("obeya-minisign.pub"),
        TestKey::from_seed(13).public_text(),
    )
    .unwrap();
    let f = fake();
    fresh(&f);
    clone_pulled(&f, &w);
    annex_create(
        &f,
        &w.l,
        &loaded,
        &w.secrets,
        AnnexPair {
            industry_version: INDUSTRY_VERSION,
            served_apis: SERVED,
            plugin_list: &[],
            answer_retries: ANNEX_ANSWER_RETRIES,
        },
        SPEC,
        &mut |_| {},
    )
    .unwrap_or_else(|e| panic!("the checkout was read after the copy: {e:?}"));
}

// --- The container -------------------------------------------------------------

#[test]
fn the_container_is_pinned_and_filtered_at_obeyas_address() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    let launch = ran
        .iter()
        .find(|l| l.starts_with(&format!("launch {CONTAINER} ")))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        launch.contains(&format!("isolated at {ADDRESS} filtered")),
        "{launch}"
    );
    let install = ran
        .iter()
        .find(|l| l.contains("apt-get install"))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        install.contains(" --no-install-recommends ") && install.ends_with(" ca-certificates"),
        "{install}"
    );
    assert!(!ran.iter().any(|l| l.contains("vipune")), "no vipune yet");
}

#[test]
fn the_unit_runs_tehas_obeya_serve_in_its_sandbox() {
    let w = world();
    let f = fake();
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

/// Files of a user are written as that user: asked of every step that makes
/// the container and applies its files.
#[test]
fn files_of_a_user_are_written_as_that_user() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let lines = f.guest_lines();
    let owned = provision::users_folders(&lines);
    assert_eq!(owned, ["/var/lib/tehas-obeya"]);
    let roots = provision::roots_in(&lines, &owned, &[]);
    assert!(roots.is_empty(), "{roots:#?}");
}

#[test]
fn no_secret_is_on_a_command_line() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for l in f.every_line() {
        for secret in [GATEWAY_KEY, OBEYA_KEY, "BEGIN", common::MINTED] {
            assert!(!l.contains(secret), "{l}");
        }
    }
    // And each call as the adapter writes it: no secret in a line, and
    // only the length of what went on its standard input kept.
    let lines = f.adapter_lines();
    let key = lines
        .iter()
        .find(|(argv, given)| given.is_some() && argv.iter().any(|w| w == KEY_FILE))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(key.1.is_some_and(|n| n > 0), "{key:?}");
    for (argv, _) in &lines {
        for secret in [GATEWAY_KEY, OBEYA_KEY, "BEGIN", common::MINTED] {
            assert!(!argv.iter().any(|w| w.contains(secret)), "{argv:?}");
        }
    }
    let key = f.input_of(KEY_FILE).unwrap();
    assert_eq!(key, format!("INDUSTRY_ANNEX_OBEYA_KEY={OBEYA_KEY}\n"));
    let put = f
        .inputs()
        .into_iter()
        .find(|(l, _)| l.contains(KEY_FILE))
        .map(|(l, _)| l)
        .unwrap();
    let put = f.ran().into_iter().find(|l| l.starts_with(&put)).unwrap();
    assert!(
        put.ends_with(&format!("{KEY_FILE} root:obeya 0600")),
        "{put}"
    );
    let gateway = f
        .input_of(&format!("{SECRETS}/INDUSTRY_GATEWAY_KEY_MILLWRIGHT"))
        .unwrap();
    assert_eq!(gateway.trim(), GATEWAY_KEY);
    assert!(
        f.input_of(&format!("{SECRETS}/INDUSTRY_ANNEX_OBEYA_KEY"))
            .is_none()
    );
    // Nor the app's key, nor the token the release was read with.
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    for (line, text) in f.inputs() {
        for key in ["PRIVATE KEY", b64.as_str(), common::MINTED] {
            assert!(!text.contains(key), "{key} goes in with {line}");
        }
    }
}

#[test]
fn the_config_has_the_specs_names_and_no_more() {
    let w = world();
    // A version that is no crate's, and a table that is no build's: the
    // config has the ones it is given.
    let served: &[(&str, &str)] = &[("obeya", "2.4"), ("gateway", "2.1"), ("a2ui", "3.0")];
    let pair = AnnexPair {
        industry_version: "9.8.7",
        served_apis: served,
        plugin_list: &[],
        answer_retries: ANNEX_ANSWER_RETRIES,
    };
    let text = obeya::config_json(&w.obeya(), pair).unwrap_or_else(|e| panic!("{e:?}"));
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
            // What industry serves, for Obeya to check at start (spec 11.3).
            "industry_apis": {"obeya": "2.4", "gateway": "2.1", "a2ui": "3.0"},
            // acme-api turns Obeya off for itself.
            "factories": {"acme-web": {"dashboard": "http://acme-web.tehas"}},
        })
    );
    assert!(v["gateway_url"].as_str().unwrap().starts_with("http"));
    // The table in the order industry serves it, after industry_version.
    let order = |key: &str| text.find(&format!("\"{key}\"")).unwrap();
    assert!(order("industry_version") < order("industry_apis"), "{text}");
    assert!(order("industry_apis") < order("factories"), "{text}");
    assert!(
        text.contains(
            "\"industry_apis\": {\n    \"obeya\": \"2.4\",\n    \"gateway\": \"2.1\",\n    \"a2ui\": \"3.0\"\n  }"
        ),
        "{text}"
    );
    for secret in [GATEWAY_KEY, OBEYA_KEY] {
        assert!(!text.contains(secret));
    }
    let f = fake();
    fresh(&f);
    // create writes the config with the version and the table it is given;
    // Obeya's declaration fits that table too.
    let served: &[(&str, &str)] = &[("obeya", "2.4"), ("gateway", "2.1"), ("a2ui", "3.0")];
    clone_pulled(&f, &w);
    annex_create(
        &f,
        &w.l,
        &w.loaded(),
        &w.secrets,
        AnnexPair {
            industry_version: "9.8.7",
            served_apis: served,
            plugin_list: &[],
            answer_retries: ANNEX_ANSWER_RETRIES,
        },
        SPEC,
        &mut |_: &str| {},
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.input_of(CONFIG).unwrap(), text);
}

#[test]
fn off_then_on_again_starts_obeya_again() {
    let w = world();
    let digest = applied_digest(&w);

    w.industry_toml("annexes = [\"obeya\"]\n", "annexes = []\n");
    let off = fake();
    fresh(&off);
    there(&off);
    run(&off, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = off.ran();
    let forgot = ran
        .iter()
        .position(|l| l == "exec obeya: rm -f /var/lib/tehas-obeya.applied")
        .unwrap_or_else(|| panic!("{ran:#?}"));
    let disabled = ran
        .iter()
        .position(|l| l.contains("systemctl disable --now tehas-obeya.service"))
        .unwrap();
    assert!(forgot < disabled, "{ran:#?}");

    w.industry_toml("annexes = []\n", "annexes = [\"obeya\"]\n");
    let on = fake();
    fresh(&on);
    on.running(Service::Obeya);
    applied(&on, &digest);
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
    let f = fake();
    fresh(&f);
    f.running(Service::Obeya);
    applied(&f, &digest);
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
    provision::layout::save(
        &w.l,
        &provision::layout::Answers {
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
        e.contains("annex \"obeya\" url \"http://obeya.tehas\" is not on obeya.lan"),
        "{e}"
    );
    let o = w.obeya();
    assert!(names_problems(&o, "tehas").is_empty());
    assert_eq!(names_problems(&o, "example.org").len(), 2);
}

/// Where the program has the people's address the annexes have a port of their
/// own, but only once `workshop create` has handed the workshop its sockets:
/// until then nobody hears that port.
#[test]
fn on_a_host_whose_names_match_caddy_gets_obeyas_site() {
    for handed in [false, true] {
        let w = world();
        with_names(&w, "tehas");
        let f = fake();
        fresh(&f);
        if handed {
            f.made(Service::Workshop, provision::create::ISOLATED);
            let hands_over = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
            f.seed(Service::Workshop, hands_over, "[Service]\n");
        }
        run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
        let caddy = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
        assert!(caddy.contains("http://obeya.tehas {"), "{caddy}");
        assert!(caddy.contains("path_regexp ^/annex/obeya/"), "{caddy}");
        let on = handed && SERVED_BY == ServedBy::Program;
        assert_eq!(caddy.contains("port 811\n"), on, "{caddy}");
    }
}

/// The workshop is asked whom it serves where it answers annexes in this
/// release: on their own port where the program has the people's address.
#[test]
fn the_workshop_is_asked_where_it_answers_annexes() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let port = match SERVED_BY {
        ServedBy::Workshop => 8490,
        ServedBy::Program => 811,
    };
    let asked = format!("http://127.0.0.1:{port}/annex/obeya/");
    let lines = f.every_line();
    assert!(lines.iter().any(|l| l.contains(&asked)), "{lines:#?}");
}

#[test]
fn a_factory_turned_on_that_the_workshop_does_not_serve_is_named() {
    let w = world();
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("annexes = []", "annexes = [\"obeya\"]")).unwrap();
    let f = fake();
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
    // The ask names the annex beside its key, as the door asks of every
    // annex (#2261), on the route the door serves it under (#2263).
    let ask = f.input_of("/annex/obeya/serves").unwrap();
    assert!(ask.contains(&format!("x-industry-annex-key: {OBEYA_KEY}")));
    assert!(ask.contains("x-industry-annex: obeya\n"), "{ask}");
    assert!(ask.contains("Host: industry.tehas"));
}

#[test]
fn when_the_workshop_cannot_be_asked_the_run_fails() {
    let w = world();
    let f = fake();
    fresh(&f);
    f.answer(&["exec workshop:", "/annex/obeya/serves"], 7, "");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("could not be asked"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_address_filter_is_checked_on_every_run() {
    let w = world();
    let f = fake();
    fresh(&f);
    // A filter the check does not see: the device is read for the three
    // steps that keep it, then at the check.
    f.port()
        .fail(Op::Nic, Times::Nth(3), provision::times_out(Op::Nic));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("security.ipv4_filtering"), "{e}"),
        other => panic!("{other:?}"),
    }
    let f = fake();
    fresh(&f);
    f.answer(&["exec obeya: hostname -I"], 0, "192.0.2.77");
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
        let f = fake();
        fresh(&f);
        f.fail(failing);
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))), "{failing}");
        assert_eq!(f.factory_lines(), Vec::<String>::new(), "{failing}");
        assert!(f.input_of("tehas-obeya.applied").is_none(), "{failing}");
    }
    let w = world();
    let f = fake();
    fresh(&f);
    f.answer(&["exec obeya: sh -c cat /proc/"], 0, "NoNewPrivs:\t0\n");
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
    // Obeya's release is pinned, so its view site is named (#2528).
    assert_eq!(Sites::of(&s, bridge).annex_views, [SPEC.name]);
}

/// An annex with no release pinned has no view files to serve, so the
/// settings name no view site for it (#2528).
#[test]
fn an_annex_with_no_release_has_no_view_site() {
    let w = world();
    let text = std::fs::read_to_string(w.repo.join("industry.toml")).unwrap();
    let release = format!("[annex.{}.release]", SPEC.name);
    let start = text.find(&release).expect("a pinned release");
    let end = text[start + 1..]
        .find("\n[")
        .map_or(text.len(), |i| start + 1 + i + 1);
    let without = format!("{}{}", &text[..start], &text[end..]);
    std::fs::write(w.repo.join("industry.toml"), without).unwrap();
    let s = w.settings();
    let (bridge, _) = settings::bridge::bridge(&s).unwrap();
    assert!(Sites::of(&s, bridge).annex_views.is_empty());
}

/// The `[Service]` lines of a unit that are not about which program runs.
fn sandbox_lines(unit: &str) -> Vec<&str> {
    unit.lines()
        .skip_while(|l| *l != "[Service]")
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .filter(|l| !l.starts_with("User=") && !l.starts_with("ExecStart="))
        .collect()
}

/// The sandbox of Obeya's unit and its drop-in, every line but which
/// program runs and as whom, pinned whole.
#[test]
fn the_units_sandbox_is_pinned_line_for_line() {
    use service_containers::obeya::obeya_units;
    let unit = [
        "[Service]",
        "Type=exec",
        "EnvironmentFile=/etc/tehas-obeya/key.env",
        "Restart=always",
        "RestartSec=30",
        "ProtectSystem=strict",
        "ReadWritePaths=/var/lib/tehas-obeya",
        "ReadOnlyPaths=/run/lock /dev/shm /dev/mqueue",
        "PrivateTmp=yes",
        "ProtectHome=yes",
        "PrivateDevices=yes",
        "ProtectProc=invisible",
        "SystemCallFilter=@system-service",
        "NoNewPrivileges=yes",
        "CapabilityBoundingSet=",
        "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX",
        "RestrictNamespaces=yes",
        "RestrictSUIDSGID=yes",
        "RestrictRealtime=yes",
        "LockPersonality=yes",
        "MemoryDenyWriteExecute=yes",
        "SystemCallArchitectures=native",
        "UMask=0077",
        "[Install]",
        "WantedBy=multi-user.target",
    ];
    let drop_in = ["[Service]", "NoNewPrivileges=yes", "ProtectProc=invisible"];
    let obeya = obeya_units().unwrap();
    assert_eq!(obeya.len(), 2);
    for ((name, o), want) in obeya.iter().zip([&unit[..], &drop_in[..]]) {
        assert_eq!(sandbox_lines(o), want, "{name}");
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
    let pair = AnnexPair {
        industry_version: INDUSTRY_VERSION,
        served_apis: SERVED_NOW,
        plugin_list: &[],
        answer_retries: ANNEX_ANSWER_RETRIES,
    };
    let text = obeya::config_json(&w.obeya(), pair).unwrap_or_else(|e| panic!("{e:?}"));
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["industry_version"] = json!("0.0.0");
    sample(
        "config.json",
        &format!("{}\n", serde_json::to_string_pretty(&v).unwrap()),
    );
    let units = service_containers::obeya::obeya_units().unwrap();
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
    let files = ["x86_64", "aarch64"].map(|a| files("v1.2.3", a));
    let install = json!({
        "exec_start": line("ExecStart="),
        "environment_file": line("EnvironmentFile="),
        "config": CONFIG,
        "secrets": SECRETS,
        "key_file": KEY_FILE,
        "key_variable": settings::view::annex::ANNEX_OBEYA_KEY,
        "gateway_key_file": format!(
            "{SECRETS}/{}",
            settings::gateway_key_env(settings::MILLWRIGHT)
        ),
        "program": SPEC.program,
        "release": {
            "files": files,
            // As `release::verify_signed` wants it: product, tag, file.
            "trusted_comment": format!("{} v1.2.3 {}", SPEC.program, files[0][0]),
            "program_in_tarball": SPEC.program,
        },
    });
    sample(
        "install.json",
        &format!("{}\n", serde_json::to_string_pretty(&install).unwrap()),
    );
}

// --- memory = "vipune", refused until Obeya builds it (#2479) ------------------

/// The sentence `annex apply` stops with for `memory = "vipune"`.
const VIPUNE_REFUSED: &str = "industry.toml: [annex.obeya.plant] memory \"vipune\" is \
    refused: no Obeya release starts with it yet, and vipune waits on an Obeya that builds \
    it (tehas-app/tehas-annex-obeya#571); set memory = \"local\" or leave it out";

/// `memory = "vipune"` in Obeya's `[annex.obeya.plant]` of `w`.
fn vipune_on(w: &World) {
    let toml = w.repo.join("industry.toml");
    let plant = "[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains(plant), "{text}");
    std::fs::write(
        &toml,
        text.replace(plant, &format!("{plant}memory = \"vipune\"\n")),
    )
    .unwrap();
}

/// No Obeya release starts with `memory = "vipune"`, so `annex apply`
/// refuses it first, as a setting: nothing is downloaded, kept or run, and
/// no container is touched.
#[test]
fn a_vipune_memory_stops_the_apply_before_anything() {
    let w = world();
    vipune_on(&w);
    let f = fake();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert_eq!(e, VIPUNE_REFUSED),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    assert_eq!(downloads(&f), 0);
    assert!(!annex_releases(&w.l, SPEC).exists());
}

/// Obeya's container gets nothing of vipune: no program, no model, and no
/// C++ runtime for it. The package step installs the trusted roots alone.
#[test]
fn obeyas_container_gets_nothing_of_vipune() {
    let w = world();
    let f = fake();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.every_line();
    for word in ["vipune", "libstdc++6"] {
        assert!(!said.iter().any(|l| l.contains(word)), "{word}: {said:#?}");
        assert!(!ran.iter().any(|l| l.contains(word)), "{word}: {ran:#?}");
    }
    assert!(
        said.iter().any(|l| l == "install the trusted roots"),
        "{said:#?}"
    );
}

// --- The vouched set of a package's plugin/ folder ------------------------------------

/// The key the made releases of these tests are signed with: one made here
/// from a fixed seed, so the signed bytes are always these. The fixtures'
/// key is kept for the fixtures, and these tests sign nothing with it and
/// verify nothing of it: no test reads the fixtures' files under this key,
/// or a made file under the fixtures' key.
struct TestKey {
    pair: ring::signature::Ed25519KeyPair,
    key_id: [u8; 8],
}

impl TestKey {
    fn new() -> TestKey {
        TestKey::from_seed(7)
    }

    /// A key made from a fixed seed, so its signatures are always these.
    /// Every test of these makes its own seed: the fixtures' key is kept
    /// for the fixtures alone, and no key here replaces it.
    fn from_seed(seed: u8) -> TestKey {
        let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let mut key_id = [0u8; 8];
        key_id.copy_from_slice(&pair.public_key().as_ref()[..8]);
        TestKey { pair, key_id }
    }

    /// The 42 bytes the key's base64 line holds: the algorithm, the key id
    /// and the key, as minisign writes them.
    fn public_bytes(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"Ed");
        raw.extend_from_slice(&self.key_id);
        raw.extend_from_slice(self.pair.public_key().as_ref());
        raw
    }

    /// The public half as a key file with `comment` as its untrusted
    /// comment, its lines ending in `end`, and a final line ending only
    /// when `final_newline`: two such files of one key may differ in the
    /// comment and the endings alone.
    fn public_text_as(&self, comment: &str, end: &str, final_newline: bool) -> String {
        format!(
            "{comment}{end}{}{}",
            base64::engine::general_purpose::STANDARD.encode(self.public_bytes()),
            if final_newline { end } else { "" }
        )
    }

    /// The public half as a key file: the comment, and the base64 of the
    /// algorithm, the key id and the key, as minisign writes them.
    fn public_text(&self) -> String {
        let id: String = self.key_id.iter().map(|b| format!("{b:02X}")).collect();
        self.public_text_as(
            &format!("untrusted comment: minisign public key {id}"),
            "\n",
            true,
        )
    }

    /// `data` signed as Obeya's release key signs `file` of `tag`: the raw
    /// signature and the global one over it and the trusted comment, in
    /// minisign's four lines.
    fn sign(&self, data: &[u8], comment: &str) -> String {
        // Prehash mode, as `minisign` signs a release: the raw signature is
        // over the blake2b-512 of the file, and the algorithm says "ED".
        use blake2::{Blake2b512, Digest};
        let sig = self.pair.sign(&Blake2b512::digest(data));
        let mut raw = Vec::new();
        raw.extend_from_slice(b"ED");
        raw.extend_from_slice(&self.key_id);
        raw.extend_from_slice(sig.as_ref());
        let mut global_msg = sig.as_ref().to_vec();
        global_msg.extend_from_slice(comment.as_bytes());
        let global = self.pair.sign(&global_msg);
        format!(
            "untrusted comment: signature from a test key\n{}\ntrusted comment: {comment}\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(&raw),
            base64::engine::general_purpose::STANDARD.encode(global.as_ref())
        )
    }
}

/// The annex and release the made package's plugin claims (the release,
/// the tag's `<major>.<minor>`, never the tag), and what its manifest
/// carries of its build.
const ANNEX: &str = "obeya";
const VERSION: &str = "1.1";
const REPO_ID: &str = "MDEwOlJlcG9zaXRvcnk0MjA3";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The manifest of the embedded plugin `name`: its annex and release version in
/// `requires.annex`, and the repository and commit it was built from.
fn named_manifest(name: &str, annex: &str, version: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "plugin": 2,
        "name": name,
        "label": "Room",
        "asks": [],
        "requires": {"annex": {(annex): version}},
        "repo_id": REPO_ID,
        "commit": COMMIT,
        "skills": ["skills/read"],
    }))
    .unwrap()
}

/// The index of the folder: one sha256sum line for every file but itself,
/// sorted by path as bytes.
fn room_index(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut lines: Vec<(&str, String)> = files
        .iter()
        .filter(|(p, _)| p != "tehas-package.sha256")
        .map(|(p, b)| (p.as_str(), sha256_hex(b)))
        .collect();
    lines.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut out = Vec::new();
    for (path, sum) in lines {
        out.extend_from_slice(sum.as_bytes());
        out.extend_from_slice(b"  ");
        out.extend_from_slice(path.as_bytes());
        out.push(b'\n');
    }
    out
}

/// The files of one plugin folder, as its release workflow packs them: the
/// manifest, its `dist/`, a skill file, and the index naming them all.
fn room_files(annex: &str, version: &str) -> Vec<(String, Vec<u8>)> {
    named_files("room", annex, version)
}

/// [`room_files`] for the plugin `name`.
fn named_files(name: &str, annex: &str, version: &str) -> Vec<(String, Vec<u8>)> {
    let mut files = vec![
        (
            "tehas-plugin.json".to_owned(),
            named_manifest(name, annex, version),
        ),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
        ("skills/read/SKILL.md".to_owned(), b"# room skill".to_vec()),
    ];
    let index = room_index(&files);
    files.push(("tehas-package.sha256".to_owned(), index));
    files
}

/// The release tarball: the program, and the files of the one plugin
/// folder at their paths under `plugin/`.
fn plugin_tarball(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    plugins_tarball(&[("room", files.to_vec())])
}

/// The files of one plugin folder: each path in it and its bytes.
type Files = Vec<(String, Vec<u8>)>;

/// The release tarball: the program, and each plugin folder of `folders`,
/// its name and its files, at their paths under `plugin/<name>/`.
fn plugins_tarball(folders: &[(&str, Files)]) -> Vec<u8> {
    use std::io::Write;
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_path("tehas-obeya").unwrap();
    h.set_mode(0o755);
    h.set_size(PROGRAM.len() as u64);
    h.set_cksum();
    b.append(&h, PROGRAM.as_bytes()).unwrap();
    for (name, files) in folders {
        for (path, bytes) in files {
            let mut h = tar::Header::new_gnu();
            h.set_path(format!("plugin/{name}/{path}")).unwrap();
            h.set_mode(0o644);
            h.set_size(bytes.len() as u64);
            h.set_cksum();
            b.append(&h, bytes.as_slice()).unwrap();
        }
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&b.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

/// A host with no Obeya container yet, and a release of [`TAG`] made here
/// on GitHub: its tarball `data` signed by `tar_key` as Obeya's of that
/// tag, its `.sha256` matching those bytes, and its declaration signed by
/// `requires_key`.
fn fresh_made(f: &Fake, tar_key: &TestKey, requires_key: &TestKey, data: &[u8], requires: &[u8]) {
    let [tarball, sum_name, sig_name] = files(TAG, "x86_64");
    let [requires_name, requires_sig] = requires_files(TAG);
    let sum = sum_line(&tarball, data);
    let sig = tar_key.sign(data, &format!("tehas-obeya {TAG} {tarball}"));
    let requires_sig_text =
        requires_key.sign(requires, &format!("tehas-obeya {TAG} {requires_name}"));
    let files: Vec<(&str, &[u8])> = vec![
        (tarball.as_str(), data),
        (sum_name.as_str(), sum.as_bytes()),
        (sig_name.as_str(), sig.as_bytes()),
        (requires_name.as_str(), requires),
        (requires_sig.as_str(), requires_sig_text.as_bytes()),
    ];
    let _ = f.code().clone().release(TAG, &files);
    f.answer(&["uname -m"], 0, "x86_64\n");
    common::well_host(f, &SUITE, ADDRESS);
}

/// A host whose settings pin the made key, and the made release on GitHub:
/// what [`run`] refuses with the plugin fault of `files`, which must leave
/// `want` in the refusal and no vouched set kept.
fn refused_made(files: Vec<(String, Vec<u8>)>, want: &str) {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&files);
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains(want), "{want}: {e}");
            assert!(!w.kept().join("vouched.json").exists(), "{e}");
            assert!(!w.kept().join("bin").exists(), "{e}");
        }
        other => panic!("not refused as a failure: {other:?}"),
    }
}

/// The made package's plugin passes every check, and its vouched set goes
/// beside the kept release: the annex, the tag, the tag's release
/// (`<major>.<minor>`, the value passed on to the factory), the digest of
/// the key the package was verified with, and one entry per plugin of the
/// package.
#[test]
fn the_vouched_set_is_written_beside_the_kept_release() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let files = room_files(ANNEX, VERSION);
    let index = files
        .iter()
        .find(|(p, _)| p == "tehas-package.sha256")
        .unwrap()
        .1
        .clone();
    let data = plugin_tarball(&files);
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(said.iter().any(|l| l == "write vouched.json"), "{said:#?}");
    let text = std::fs::read_to_string(w.kept().join("vouched.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["annex"], ANNEX);
    assert_eq!(v["tag"], TAG);
    assert_eq!(v["annex_release"], VERSION);
    assert_eq!(v["key_sha256"], sha256_hex(&key.public_bytes()));
    let plugins = v["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 1, "{text}");
    assert_eq!(plugins[0]["name"], "room");
    assert_eq!(plugins[0]["repo_id"], REPO_ID);
    assert_eq!(plugins[0]["commit"], COMMIT);
    assert_eq!(plugins[0]["package_sha256"], sha256_hex(&index));
    // No half-written file: the set was renamed in, and nothing is left
    // of its name on the way.
    let left: Vec<String> = std::fs::read_dir(w.kept())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !left.iter().any(|n| n.starts_with('.')),
        "a temporary name was left: {left:?}"
    );
    // And the kept release is there beside it.
    assert!(w.kept().join(tarball_of(TAG, "x86_64")).exists());
}

/// The workshop reads the view copies where the apply writes them
/// (#2528): the folder and the set's name are each named once in this
/// crate and once in the workshop's, and the two agree, so a drift fails
/// here and not on a host, where every view site would answer 404.
#[test]
fn the_workshop_reads_the_view_copies_where_the_apply_writes_them() {
    let reader = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../workshop/src/web/annex_view.rs"
    );
    let text = std::fs::read_to_string(reader).unwrap();
    for (name, value) in [("FOLDER", ANNEX_VIEWS), ("SET_BESIDE", ANNEX_VIEW_SET)] {
        let named: Vec<&str> = text
            .lines()
            .filter(|l| l.contains(&format!("const {name}: &str")))
            .collect();
        let want = format!("const {name}: &str = {value:?};");
        assert!(
            named.len() == 1 && named[0].ends_with(&want),
            "{reader} names {name} {named:?}, not {want}"
        );
    }
}

/// After the vouch, the apply keeps the view copy of the annex beside its
/// kept release: the pinned set with its tag, which the workshop holds
/// against the pin, and the plugin files of the checked package, byte for
/// byte. It then pushes it into the workshop's container beside
/// the copy there, makes it root's and read only, and swaps it in, so the
/// workshop never sees a half-written copy (#2528).
#[test]
fn the_view_copy_goes_read_only_into_the_workshop_after_the_vouch() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let files = room_files(ANNEX, VERSION);
    let index = files
        .iter()
        .find(|(p, _)| p == "tehas-package.sha256")
        .unwrap()
        .1
        .clone();
    let data = plugin_tarball(&files);
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let copy = w.kept().join("view").join(SPEC.name);
    let text = std::fs::read_to_string(copy.join("vouched.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["annex"], ANNEX);
    assert_eq!(v["tag"], TAG, "the set names no pinned tag: {text}");
    assert_eq!(v["annex_release"], VERSION);
    assert_eq!(v["plugins"][0]["name"], "room");
    assert_eq!(v["plugins"][0]["package_sha256"], sha256_hex(&index));
    for (path, bytes) in &files {
        let at = copy.join("plugin/room").join(path);
        assert_eq!(&std::fs::read(&at).unwrap(), bytes, "{}", at.display());
    }
    assert!(
        !w.kept().join(".view.new").exists(),
        "the half-written copy stayed"
    );
    let ran = f.ran();
    let at = |part: &str| {
        ran.iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("no {part:?} in {ran:#?}"))
    };
    let beside = format!("{ANNEX_VIEWS}/.{}.new", SPEC.name);
    let push = at(&format!("push tree {} workshop:{beside}/", copy.display()));
    let owned = at(&format!("chown -R root:root -- {beside}"));
    let read_only = at(&format!("chmod -R a-w -- {beside}"));
    let swapped = at(&format!("{ANNEX_VIEWS} {}", SPEC.name));
    assert!(
        push < owned && owned < read_only && read_only < swapped,
        "{ran:#?}"
    );
    assert!(ran[swapped].contains("mv -T"), "{}", ran[swapped]);
    // After the vouch: the set and the copy were written before anything
    // was pushed.
    let told = |part: &str| {
        said.iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("no {part:?} in {said:#?}"))
    };
    let vouched = told("write vouched.json");
    let written = told(&format!("write {}'s view copy", SPEC.guide));
    let pushed = told(&format!("push {}'s view copy", SPEC.name));
    assert!(vouched < written && written < pushed, "{said:#?}");
}

/// After the swap the apply brings the workshop's settings clone up to
/// date, so the clone pins the tag this run vouched for and the workshop,
/// which reads the pin from it at serve time, serves the new copy at once
/// with no restart (#2528).
#[test]
fn the_workshops_settings_clone_is_pulled_after_the_view_copy_is_swapped_in() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    let at = |part: &str| {
        ran.iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("no {part:?} in {ran:#?}"))
    };
    let swapped = at(&format!("{ANNEX_VIEWS} {}", SPEC.name));
    let pulled = at("systemctl start industry-workshop-pull.service");
    assert!(swapped < pulled, "{ran:#?}");
    assert!(
        !ran[pulled].contains("|| true"),
        "a failed pull is not named: {}",
        ran[pulled]
    );
}

/// A pull of the workshop's settings clone that fails is named and the
/// run refused: until the clone pins this run's tag the workshop serves
/// none of the new copy (#2528).
#[test]
fn a_pull_of_the_workshops_settings_clone_that_fails_is_named() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    f.fail("systemctl start industry-workshop-pull.service");
    let e = match run(&f, &w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("a failed pull was not named: {other:?}"),
    };
    assert!(
        e.contains("the workshop's settings clone could not be brought up to date"),
        "{e}"
    );
}

/// After the pull the apply reads the tag the workshop's settings clone
/// pins: a clone that pins another tag than this run's is named, the
/// sentence saying the view site serves nothing until it does, and the
/// run is refused, never a success (#2528).
#[test]
fn a_clone_that_pins_another_tag_after_the_pull_is_named() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    clone_pins(&f, &w, "v1.0.0");
    let e = match run(&f, &w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("a clone at another tag was not named: {other:?}"),
    };
    assert!(
        e.contains(&format!(
            "the workshop's settings clone pins v1.0.0, not {TAG}: its view site serves \
             nothing until it pins {TAG}"
        )),
        "{e}"
    );
    let lines = f.every_line();
    let at = |part: &str| {
        lines
            .iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("no {part:?} in {lines:#?}"))
    };
    assert!(
        at("systemctl start industry-workshop-pull.service") < at(&clone_read()),
        "the clone's pin is read after the pull: {lines:#?}"
    );
}

/// A clone that pins this run's tag after the pull is the success it was.
#[test]
fn a_clone_that_pins_this_tag_after_the_pull_is_a_success() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    clone_pins(&f, &w, TAG);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
}

/// The workshop's user, who runs the sessions, can neither change nor
/// rename what the view site serves (#2528): the folder of the copies is
/// root's, mode 0755, and no folder of the workshop's own state, which is
/// that user's; the copy is made root's and read only before it is swapped
/// in; and the set each serve checks against, the copy's set beside it and
/// not inside it, is written in the same swap, root's and read only.
#[test]
fn the_view_copy_and_its_set_are_roots_where_the_workshops_user_cannot_write() {
    assert!(
        !ANNEX_VIEWS.starts_with(&format!("{}/", service_containers::workshop::STATE)),
        "{ANNEX_VIEWS} is under the workshop's state"
    );
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    let at = |part: &str| {
        ran.iter()
            .position(|l| l.contains(part))
            .unwrap_or_else(|| panic!("no {part:?} in {ran:#?}"))
    };
    let parent = at(&format!("install -d -m 0755 -o root -g root {ANNEX_VIEWS}"));
    let push = at("push tree");
    assert!(parent < push, "{ran:#?}");
    let beside = format!("{ANNEX_VIEWS}/.{}.new", SPEC.name);
    at(&format!("install -d -m 0755 -o root -g root {beside}"));
    let swapped = at(&format!("{ANNEX_VIEWS} {}", SPEC.name));
    // The script names the set `$3`, from its arguments: the annex's name
    // with the one set's name after it.
    let set = "\"$3\"";
    let script = &ran[swapped];
    assert!(
        script.ends_with(&format!(
            " {ANNEX_VIEWS} {} {}{ANNEX_VIEW_SET}",
            SPEC.name, SPEC.name
        )),
        "{script}"
    );
    let body = &script[..script.rfind(&format!(" {ANNEX_VIEWS} ")).unwrap()];
    assert!(
        !body.contains(ANNEX_VIEW_SET),
        "the script spells the set's name: {script}"
    );
    assert!(script.contains(set), "no set beside the copy: {script}");
    assert!(
        script.contains("chmod 0444"),
        "the set is not read only: {script}"
    );
    // The old set goes first, the new one is renamed in last of all.
    let first = script.find(set).unwrap();
    let last = script.rfind(set).unwrap();
    let copy_in = script.find("mv -T -- \".$2.new/$2\"").unwrap();
    assert!(first < copy_in && copy_in < last, "{script}");
}

/// With the annex on for no factory the copy in the workshop's container
/// is taken away, as the container is turned off (#2528).
#[test]
fn with_obeya_off_the_view_copy_is_taken_away() {
    let w = world();
    w.industry_toml("annexes = [\"obeya\"]\n", "annexes = []\n");
    let f = fake();
    fresh(&f);
    there(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    no_view_copy_left(&f);
}

/// The apply as `industry annex apply` runs it: the view copy in the
/// workshop's container taken away first, beside the kept sets and before
/// the settings load, then the annex applied (#2528).
fn run_as_industry(f: &Fake, w: &World) -> (Vec<String>, Result<Vec<String>, Stop>) {
    let mut said = Vec::new();
    annex_clear_view(f, SPEC, &mut |l: &str| said.push(l.to_owned()))
        .unwrap_or_else(|e| panic!("the clear refused: {e}"));
    (said, run(f, w))
}

/// No view copy of the annex is left served in the workshop's container:
/// its set beside it went first, then the copy, and nothing was pushed or
/// swapped in after.
fn no_view_copy_left(f: &Fake) {
    let ran = f.ran();
    let set = format!("{ANNEX_VIEWS}/{}{ANNEX_VIEW_SET}", SPEC.name);
    let copy = format!("{ANNEX_VIEWS}/{}", SPEC.name);
    let clear = ran
        .iter()
        .find(|l| l.contains("rm -rf --") && l.contains(&set))
        .unwrap_or_else(|| panic!("the view copy was left in place: {ran:#?}"));
    let after = &clear[clear.find(&set).unwrap()..];
    assert!(after.contains(&format!("{copy} ")), "{clear}");
    assert!(!ran.iter().any(|l| l.starts_with("push tree")), "{ran:#?}");
    assert!(!ran.iter().any(|l| l.contains("mv -T")), "{ran:#?}");
}

/// A refused apply leaves no view copy served (#2528): a moved pin whose
/// release key is refused, the plant's own refusal and a names problem
/// each stop the run after the clear that took the copy away.
#[test]
fn a_refused_apply_leaves_no_view_copy_served() {
    // The pin moved to a release the key the settings name refuses.
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = fake();
    released(
        &f,
        "v1.1.0-beta.2",
        &obeya_fixture(&files(TAG, "x86_64")[2]),
        None,
    );
    fresh(&f);
    let (_, got) = run_as_industry(&f, &w);
    assert!(matches!(got, Err(Stop::Failed(_))), "{got:?}");
    no_view_copy_left(&f);

    // The plant's own refusal.
    let w = world();
    vipune_on(&w);
    let f = fake();
    fresh(&f);
    let (_, got) = run_as_industry(&f, &w);
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
    no_view_copy_left(&f);

    // A names problem.
    let w = world();
    with_names(&w, "lan");
    let f = fake();
    fresh(&f);
    let (_, got) = run_as_industry(&f, &w);
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
    no_view_copy_left(&f);
}

/// With the annex on and the workshop's container not running, the view
/// copy is not pushed into it: the run asks first, as the off path does,
/// and names what to do instead of stopping on a failed push (#2528).
#[test]
fn with_the_workshop_not_running_no_view_copy_is_pushed() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    f.answer(&["exec workshop: true"], 1, "");
    let e = match run(&f, &w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("not refused as a failure: {other:?}"),
    };
    assert!(
        e.contains("the workshop is not running, so Obeya's view copy is not in it"),
        "{e}"
    );
    let ran = f.ran();
    assert!(!ran.iter().any(|l| l.starts_with("push tree")), "{ran:#?}");
    assert!(!ran.iter().any(|l| l.contains(ANNEX_VIEWS)), "{ran:#?}");
}

/// A workshop whose probe fails is not taken for one with nothing to
/// clear (#2528): its container runs, so the clear takes the copy and its
/// set away, and the refused run after it leaves none served. The
/// adversarial lens's test of round 2.
#[test]
fn a_failed_probe_of_the_workshop_still_takes_the_view_copy_away() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = fake();
    released(
        &f,
        "v1.1.0-beta.2",
        &obeya_fixture(&files(TAG, "x86_64")[2]),
        None,
    );
    fresh(&f);
    f.answer(&["exec workshop: true"], 1, "");
    let mut said = Vec::new();
    let cleared = annex_clear_view(&f, SPEC, &mut |l: &str| said.push(l.to_owned()));
    let got = run(&f, &w);
    assert!(
        cleared.is_ok() && matches!(got, Err(Stop::Failed(_))),
        "clear: {cleared:?} said: {said:?} run: {got:?}"
    );
    let ran = f.ran();
    let copy = format!("{ANNEX_VIEWS}/{}", SPEC.name);
    assert!(
        ran.iter()
            .any(|l| l.contains("rm -rf --") && l.contains(&copy)),
        "refused run, probe failed: the old view copy and its set stay: {ran:#?}"
    );
}

/// The view copy and its set in the workshop's container, as an earlier
/// apply left them.
fn view_copy_in(f: &Fake) -> provision::Target {
    let t = provision::Target::Service(Service::Workshop);
    for path in [
        format!("{ANNEX_VIEWS}/{}{ANNEX_VIEW_SET}", SPEC.name),
        format!("{ANNEX_VIEWS}/{}/vouched.json", SPEC.name),
        format!("{ANNEX_VIEWS}/{}/plugin/room/dist/main.js", SPEC.name),
    ] {
        f.port()
            .file(&t, &provision::GuestPath::new(&path).unwrap(), b"{}");
    }
    t
}

/// What of the view copies is left in the workshop's container.
fn views_left(f: &Fake, t: &provision::Target) -> Vec<String> {
    f.port()
        .files(t)
        .keys()
        .map(|p| p.as_str().to_owned())
        .filter(|p| p.starts_with(ANNEX_VIEWS))
        .collect()
}

/// A stopped workshop keeps its disk, and would serve the old copy when it
/// starts again: the clear takes the copy and its set away all the same,
/// so a refused apply leaves no copy of a release it did not vouch for
/// served. When that clear itself fails the run stops and says so, and
/// the workshop serves the old copy only while its set names the tag the
/// settings pin (#2528).
#[test]
fn a_stopped_workshop_loses_its_view_copy_through_a_refused_apply() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = fake();
    released(
        &f,
        "v1.1.0-beta.2",
        &obeya_fixture(&files(TAG, "x86_64")[2]),
        None,
    );
    fresh(&f);
    f.there(Service::Workshop, provision::Presence::Stopped);
    let t = view_copy_in(&f);
    let (said, got) = run_as_industry(&f, &w);
    assert!(matches!(got, Err(Stop::Failed(_))), "{got:?}");
    assert_eq!(views_left(&f, &t), Vec::<String>::new(), "{said:#?}");
}

/// With no workshop's container at all there is nothing to clear: the
/// clear says so and is no failure (#2528).
#[test]
fn with_no_workshop_container_the_view_clear_says_so() {
    let f = fake();
    let mut said = Vec::new();
    annex_clear_view(&f, SPEC, &mut |l: &str| said.push(l.to_owned()))
        .unwrap_or_else(|e| panic!("the clear refused: {e}"));
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    assert!(
        said.iter()
            .any(|l| l.contains("there is no workshop container")),
        "{said:#?}"
    );
}

/// A clear that cannot tell whether the workshop's container is there, or
/// cannot take the copy out of a stopped one, refuses with its reason, so
/// the apply stops before the settings load (#2528).
#[test]
fn a_view_clear_that_cannot_finish_refuses() {
    let f = fake();
    fresh(&f);
    f.port().fail(
        Op::State,
        Times::Always,
        provision::refuses(provision::Refusal::Invalid),
    );
    let e = annex_clear_view(&f, SPEC, &mut |_: &str| {}).unwrap_err();
    assert!(
        e.contains("whether the workshop's container is there"),
        "{e}"
    );

    let f = fake();
    fresh(&f);
    f.there(Service::Workshop, provision::Presence::Stopped);
    let t = view_copy_in(&f);
    f.port().fail(
        Op::Remove,
        Times::Always,
        provision::refuses(provision::Refusal::Invalid),
    );
    let e = annex_clear_view(&f, SPEC, &mut |_: &str| {}).unwrap_err();
    assert!(e.contains("Obeya's view copy"), "{e}");
    assert!(!views_left(&f, &t).is_empty());
}

/// The key digest the set vouches with is taken over the decoded bytes of
/// the key, not over the file's bytes: two key files of one key that
/// differ only in their comment line and in their line endings, with and
/// without a final one, give one and the same `key_sha256`, the sha256 of
/// the 42 decoded bytes of the key's base64 line.
#[test]
fn the_vouched_key_digest_ignores_the_comment_and_the_line_endings() {
    let key = TestKey::new();
    let digest = |comment: &str, end: &str, final_newline: bool| {
        let w = world();
        std::fs::write(
            w.repo.join("obeya-minisign.pub"),
            key.public_text_as(comment, end, final_newline),
        )
        .unwrap();
        let data = plugin_tarball(&room_files(ANNEX, VERSION));
        let f = fake();
        let [requires, _] = requires_files(TAG);
        fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
        run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
        let text = std::fs::read_to_string(w.kept().join("vouched.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["key_sha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let lf = digest(
        "untrusted comment: minisign public key DEADBEEF",
        "\n",
        true,
    );
    let crlf = digest(
        "untrusted comment: Obeya says something else",
        "\r\n",
        false,
    );
    assert_eq!(lf, crlf, "the comment or the endings changed the digest");
    assert_eq!(lf, sha256_hex(&key.public_bytes()));
}

/// A key file whose base64 line does not decode to the 42 bytes of a
/// minisign public key refuses the run, before anything of the release is
/// kept: no folder of the tag at all, so no set and no unpacked program.
#[test]
fn a_key_that_is_not_forty_two_decoded_bytes_refuses_and_keeps_nothing() {
    let key = TestKey::new();
    let w = world();
    // The key's own bytes with three more behind them: 45, not 42.
    let mut raw = key.public_bytes();
    raw.extend_from_slice(b"###");
    std::fs::write(
        w.repo.join("obeya-minisign.pub"),
        format!(
            "untrusted comment: not a key\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(&raw)
        ),
    )
    .unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert!(e.contains("not a minisign public key"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(!w.kept().exists(), "the refused key left a kept folder");
}

/// A package with no plugin folder vouches for the empty set: an annex UI
/// is optional, and the set is still there for the factory to read.
#[test]
fn a_release_with_no_plugin_folder_vouches_for_the_empty_set() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let text = std::fs::read_to_string(w.kept().join("vouched.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["annex"], "obeya");
    assert_eq!(v["tag"], TAG);
    assert_eq!(v["annex_release"], "1.1");
    // The digest is taken over the 42 decoded bytes of the key's base64
    // line, read here the same way, from the fixture's bytes.
    let line = String::from_utf8(obeya_fixture("key.pub"))
        .unwrap()
        .lines()
        .nth(1)
        .unwrap()
        .to_owned();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&line)
        .unwrap();
    assert_eq!(v["key_sha256"], sha256_hex(&decoded));
    assert_eq!(v["plugins"].as_array().unwrap().len(), 0, "{text}");
}

#[test]
fn a_plugin_whose_dist_no_longer_matches_its_index_refuses_the_package() {
    let mut files = room_files(ANNEX, VERSION);
    for (path, bytes) in &mut files {
        if path == "dist/driver/main.js" {
            bytes.push(b'!');
        }
    }
    refused_made(files, "is not the digest its index names");
}

#[test]
fn a_plugin_whose_manifest_is_not_in_its_index_refuses_the_package() {
    let files: Vec<(String, Vec<u8>)> = room_files(ANNEX, VERSION)
        .into_iter()
        .filter(|(p, _)| p != "tehas-package.sha256")
        .collect();
    refused_made(files, "holds no tehas-package.sha256");
}

#[test]
fn a_plugin_naming_another_annex_refuses_the_package() {
    refused_made(
        room_files("yokoten", VERSION),
        "requires.annex names yokoten",
    );
}

#[test]
fn a_plugin_naming_another_release_version_refuses_the_package() {
    refused_made(room_files(ANNEX, "9.9.9"), "at 9.9.9: the release is");
}

/// A host with [`TAG`]'s release kept on disk here: `data` signed by a
/// fresh key as Obeya's of the tag, `.sha256` and declaration beside it.
/// The kept files answer every check, so the run never asks the code host
/// and must refuse with `want`, keeping neither bin nor vouched.
fn refused_kept(data: &[u8], want: &str) {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let kept = w.kept();
    std::fs::create_dir_all(&kept).unwrap();
    let [tarball, sum_name, sig_name] = files(TAG, "x86_64");
    let [requires_name, requires_sig] = requires_files(TAG);
    std::fs::write(kept.join(&tarball), data).unwrap();
    std::fs::write(kept.join(&sum_name), sum_line(&tarball, data)).unwrap();
    let sig = key.sign(data, &format!("tehas-obeya {TAG} {tarball}"));
    std::fs::write(kept.join(&sig_name), sig).unwrap();
    let requires = obeya_fixture(&requires_name);
    std::fs::write(kept.join(&requires_name), &requires).unwrap();
    let sig = key.sign(&requires, &format!("tehas-obeya {TAG} {requires_name}"));
    std::fs::write(kept.join(&requires_sig), sig).unwrap();
    let f = fake();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains(want), "{want}: {e}");
            assert!(!kept.join("vouched.json").exists(), "{e}");
            assert!(!kept.join("bin").exists(), "{e}");
        }
        other => panic!("not refused as a failure: {other:?}"),
    }
}

/// The release tarball of the one plugin room holding a manifest, `files`,
/// and an index naming them all.
fn capped_tarball(files: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let manifest = named_manifest("room", ANNEX, VERSION);
    let mut all = vec![("tehas-plugin.json".to_owned(), manifest)];
    all.extend(files);
    let index = room_index(&all);
    all.push(("tehas-package.sha256".to_owned(), index));
    plugins_tarball(&[("room", all)])
}

/// The caps of size are answered with a plain refusal: a plugin folder of
/// more than a thousand entries, or of more than sixty four MiB under
/// `plugin/`, ends the run named by what it broke, and nothing is kept.
#[test]
fn the_caps_of_size_are_answered_with_a_plain_refusal() {
    let many = (0..1023)
        .map(|i| (format!("dist/f{i}"), b"x".to_vec()))
        .collect();
    refused_kept(&capped_tarball(many), "1024 entries under plugin/");
    let fat = vec![("dist/fat".to_owned(), vec![0u8; 64 * 1024 * 1024 + 1])];
    refused_kept(&capped_tarball(fat), "67108864 bytes under plugin/");
}

/// A declaration that fits this industry's served table, made here for a
/// release signed with a test key: what the settings' check and the
/// fixtures hold for [`TAG`], said again for any tag.
const MADE_REQUIRES: &[u8] =
    br#"{"requires":1,"apis":{"gateway":"2.0","obeya":"2.0"},"serves":{}}"#;

/// `fresh_made` for any tag: the made release stands at `tag` on the fake
/// GitHub, signed by `tar_key` as its tarball and its declaration.
fn fresh_made_at(f: &Fake, tag: &str, tar_key: &TestKey, data: &[u8]) {
    let [tarball, sum_name, sig_name] = files(tag, "x86_64");
    let [requires_name, requires_sig] = requires_files(tag);
    let sum = sum_line(&tarball, data);
    let sig = tar_key.sign(data, &format!("tehas-obeya {tag} {tarball}"));
    let requires_sig_text =
        tar_key.sign(MADE_REQUIRES, &format!("tehas-obeya {tag} {requires_name}"));
    let files: Vec<(&str, &[u8])> = vec![
        (tarball.as_str(), data),
        (sum_name.as_str(), sum.as_bytes()),
        (sig_name.as_str(), sig.as_bytes()),
        (requires_name.as_str(), MADE_REQUIRES),
        (requires_sig.as_str(), requires_sig_text.as_bytes()),
    ];
    let _ = f.code().clone().release(tag, &files);
    f.answer(&["uname -m"], 0, "x86_64\n");
    common::well_host(f, &SUITE, ADDRESS);
}

/// The claim in an embedded plugin's manifest is the pinned tag's
/// `<major>.<minor>` and nothing else (tehas-pm7 rulings of 2026-12-09):
/// a "2.0" claim is accepted against the tag `v2.0.0-rc.2`, and a "2.0.0"
/// claim, one written as the tag ("v2.0.0-rc.2" or "2.0.0-rc.2"), a bare
/// major "2", "2.0.x" and another minor "2.1" are each refused, with no
/// vouched set kept. The set carries the release beside the tag.
#[test]
fn the_claim_is_the_pinned_tags_major_and_minor() {
    // Accepted: "2.0" against v2.0.0-rc.2, and the set keeps both.
    let key = TestKey::from_seed(71);
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v2.0.0-rc.2\"");
    let data = plugin_tarball(&room_files(ANNEX, "2.0"));
    let f = fake();
    fresh_made_at(&f, "v2.0.0-rc.2", &key, &data);
    run(&f, &w).unwrap_or_else(|e| panic!("a 2.0 claim against v2.0.0-rc.2 was refused: {e:?}"));
    let kept = annex_releases(&w.l, SPEC).join("v2.0.0-rc.2");
    let text = std::fs::read_to_string(kept.join("vouched.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["tag"], "v2.0.0-rc.2");
    assert_eq!(v["annex_release"], "2.0");
    // Refused: everything else, each without a kept set.
    for claim in ["2.0.0", "2.0.0-rc.2", "v2.0.0-rc.2", "2", "2.0.x", "2.1"] {
        let key = TestKey::from_seed(72);
        let w = world();
        std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
        w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v2.0.0-rc.2\"");
        let data = plugin_tarball(&room_files(ANNEX, claim));
        let f = fake();
        fresh_made_at(&f, "v2.0.0-rc.2", &key, &data);
        match run(&f, &w) {
            Err(Stop::Failed(e)) => assert!(
                e.contains(&format!("at {claim}: the release is 2.0")),
                "{claim}: {e}"
            ),
            other => panic!("{claim}: not refused as a failure: {other:?}"),
        }
        let kept = annex_releases(&w.l, SPEC).join("v2.0.0-rc.2");
        assert!(!kept.join("vouched.json").exists(), "{claim}: kept a set");
    }
}

#[test]
fn a_plugin_without_its_repository_or_commit_refuses_the_package() {
    // A manifest with no repo_id: nothing to vouch for the build by.
    let mut files = room_files(ANNEX, VERSION);
    for (path, bytes) in &mut files {
        if path == "tehas-plugin.json" {
            *bytes = serde_json::to_vec(&json!({
                "plugin": 2,
                "name": "room",
                "requires": {"annex": {(ANNEX): VERSION}},
                "commit": COMMIT,
                "skills": [],
            }))
            .unwrap();
        }
    }
    let index = room_index(
        &files
            .iter()
            .filter(|(p, _)| p != "tehas-package.sha256")
            .cloned()
            .collect::<Vec<_>>(),
    );
    for (path, bytes) in &mut files {
        if path == "tehas-package.sha256" {
            *bytes = index.clone();
        }
    }
    refused_made(files, "repo_id is needed");
}

/// A refused re check clears the kept set: a good run writes vouched.json,
/// and a second run this host refuses before the unpack, because the
/// release no longer fits the APIs it is asked to fit, leaves no old set:
/// a release this host refuses is vouched for by nothing on it until it
/// passes again.
#[test]
fn a_refused_recheck_leaves_no_kept_vouched_set() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let files = room_files(ANNEX, VERSION);
    let data = plugin_tarball(&files);
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run wrote no set"
    );
    // The same host, asked again for an industry the release does not fit:
    // a setting, refused on the kept release before anything is unpacked.
    match annex_create(
        &f,
        &w.l,
        &w.loaded(),
        &w.secrets,
        AnnexPair {
            industry_version: INDUSTRY_VERSION,
            served_apis: &[],
            plugin_list: &[],
            answer_retries: ANNEX_ANSWER_RETRIES,
        },
        SPEC,
        &mut |_| {},
    ) {
        Err(Stop::Settings(e)) => assert!(e.contains("does not fit this industry"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(
        !w.kept().join("vouched.json").exists(),
        "the refused re check kept the old set"
    );
}

// --- The trust guard against the set the run vouches for (#2527 A3) ----------

/// The one sentence the guard says of `plugin`, the annex named from the
/// registry.
fn listed_refusal(plugin: &str) -> String {
    format!(
        "{plugin} comes with annex {}; it has no entry of its own",
        SPEC.name
    )
}

/// A host whose settings pin the made key, and a release of `tag` made
/// here on GitHub whose package embeds one plugin folder per name of
/// `embedded`, each claiming the tag's `version`.
fn made_embedding(w: &World, tag: &str, version: &str, embedded: &[&str]) -> Fake {
    let key = TestKey::from_seed(81);
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let folders: Vec<(&str, Files)> = embedded
        .iter()
        .map(|n| (*n, named_files(n, ANNEX, version)))
        .collect();
    let f = fake();
    fresh_made_at(&f, tag, &key, &plugins_tarball(&folders));
    f
}

/// What the guard refuses `run_listing` with: a setting (78), the one
/// sentence per listed embedded plugin and nothing else, no container
/// touched, and no set and no unpacked program kept at `tag`.
fn listed_refused_run(f: &Fake, w: &World, tag: &str, listed: &[&str], want: &[&str]) {
    let got = run_listing(f, w, listed);
    let calls = f.port().calls();
    assert!(calls.is_empty(), "a container was touched: {calls:#?}");
    let kept = annex_releases(&w.l, SPEC).join(tag);
    match got {
        Err(Stop::Settings(e)) => {
            let lines: Vec<&str> = e.lines().collect();
            let want: Vec<String> = want.iter().map(|n| listed_refusal(n)).collect();
            assert_eq!(lines, want, "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(
        !kept.join("vouched.json").exists(),
        "a refused run kept a set"
    );
    assert!(!kept.join("bin").exists(), "a refused run kept its program");
}

/// The bypass the guard of the kept set alone left open, made a test
/// (the adversarial run of the first review): a host that applied a
/// release embedding `room` and `board` and kept its set, then a
/// `[[plugin]]` entry `board` added, and the same apply run twice with
/// the settings unchanged. Both runs are refused with the one sentence,
/// before any container, and neither keeps a set: the guard reads the set
/// each run vouches for, not the one an earlier run left.
#[test]
fn an_apply_run_twice_refuses_a_listed_embedded_plugin_both_times() {
    let w = world();
    let f = made_embedding(&w, TAG, VERSION, &["room", "board"]);
    run_listing(&f, &w, &["roomy"]).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run kept no set"
    );
    for at in ["first", "second"] {
        let f = made_embedding(&w, TAG, VERSION, &["room", "board"]);
        eprintln!("the {at} run with board listed");
        listed_refused_run(&f, &w, TAG, &["board", "roomy"], &["board"]);
    }
}

/// A fresh host, no set kept by any run before: the release's own set
/// refuses each listed embedded name, exactly and in the list's order,
/// and a list of names that only look alike passes and keeps the set.
#[test]
fn a_fresh_host_refuses_a_listed_embedded_plugin() {
    let w = world();
    assert!(!w.kept().exists(), "the host is not fresh");
    let f = made_embedding(&w, TAG, VERSION, &["room", "board"]);
    listed_refused_run(&f, &w, TAG, &["board", "roo", "room"], &["board", "room"]);

    let w = world();
    let f = made_embedding(&w, TAG, VERSION, &["room", "board"]);
    let said = run_listing(&f, &w, &["roomy", "roo", "boards", "Room"])
        .unwrap_or_else(|e| panic!("names only alike were refused: {e:?}"));
    assert!(said.iter().any(|l| l == "write vouched.json"), "{said:#?}");
}

/// A new pin whose release adds a listed name: the old pin's release
/// embeds `room` alone and passes with `board` listed; the pin moved to
/// a release that embeds `board` too is refused, and keeps no set under
/// either tag.
#[test]
fn a_new_pin_whose_release_adds_a_listed_name_is_refused() {
    let w = world();
    let f = made_embedding(&w, TAG, VERSION, &["room"]);
    run_listing(&f, &w, &["board"]).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run kept no set"
    );
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v2.0.0-rc.2\"");
    let f = made_embedding(&w, "v2.0.0-rc.2", "2.0", &["room", "board"]);
    listed_refused_run(&f, &w, "v2.0.0-rc.2", &["board"], &["board"]);
    assert!(
        !w.kept().join("vouched.json").exists(),
        "the old pin's set outlived the refused run"
    );
}

/// The refusal of a package signed by another key, before its `plugin/`
/// folder is read at all: the kept set goes with it, none is left.
#[test]
fn an_unsigned_package_refuses_before_the_plugin_folder_is_read() {
    let key = TestKey::new();
    let other = TestKey::from_seed(11);
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let files = room_files(ANNEX, VERSION);
    let data = plugin_tarball(&files);
    let f = fake();
    let [requires, _] = requires_files(TAG);
    // The tarball signed by a key the settings do not name.
    fresh_made(&f, &other, &key, &data, &obeya_fixture(&requires));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains("the signature does not hold"), "{e}");
        }
        other => panic!("not refused as a failure: {other:?}"),
    }
    assert!(!w.kept().join("vouched.json").exists());
    assert!(!w.kept().join("bin").exists());
}

/// The vouched set follows the generic recipe and counts for the release the
/// settings pin alone: the settings moved from another tag, and a set an
/// earlier run left there does not stand. The only set on the host when a
/// run ends is the pinned tag's (#2527 A2).
#[test]
fn only_the_pinned_tag_keeps_a_vouched_set() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    // A set an earlier run left for a tag the settings no longer name.
    let old = annex_releases(&w.l, SPEC).join("v1.0.0");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("vouched.json"),
        "{\"annex\":\"obeya\",\"tag\":\"v1.0.0\",\"key_sha256\":\"old\",\"plugins\":[]}",
    )
    .unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!old.join("vouched.json").exists(), "the old tag kept a set");
    let text = std::fs::read_to_string(w.kept().join("vouched.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["tag"], TAG);
    assert_eq!(v["plugins"].as_array().unwrap().len(), 1, "{text}");
}

/// The clear of the kept sets comes before every check that can refuse, the
/// key decode and the architecture of this host among them: a host that
/// refuses at uname of all things leaves no old set standing, pinned tag or
/// old tag (#2527 A2).
#[test]
fn the_kept_sets_are_cleared_before_the_earliest_refusal() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run wrote no set"
    );
    // A set an earlier run left for a tag the settings no longer name.
    let old = annex_releases(&w.l, SPEC).join("v1.0.0");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("vouched.json"),
        r#"{"annex":"obeya","tag":"v1.0.0"}"#,
    )
    .unwrap();
    // This host now answers with an architecture no release is built for:
    // a refusal this early downloads nothing, checks nothing and unpacks
    // nothing.
    f.answer(&["uname -m"], 0, "riscv64\n");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("no release is built for riscv64"), "{e}"),
        other => panic!("not refused as a failure: {other:?}"),
    }
    assert!(
        !w.kept().join("vouched.json").exists(),
        "the refused run kept the pinned tag's set"
    );
    assert!(
        !old.join("vouched.json").exists(),
        "the refused run kept the old tag's set"
    );
}

/// A run refused at the settings leaves no kept set at any tag: a good run
/// on one tag writes `vouched.json`; the settings then move the pin to
/// another tag whose key file is not a key, and that run is refused at the
/// release key read, before its key is even asked of the code host: the
/// old tag's set and a set an earlier run left for the new tag both go
/// with it, because the clear runs at the very top of the apply (#2527 A2).
#[test]
fn a_settings_refusal_leaves_no_vouched_set_at_either_tag() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run wrote no set"
    );
    // The settings move to another tag, and its key file is not a key.
    let moved = annex_releases(&w.l, SPEC).join("v1.1.0-beta.2");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::write(moved.join("vouched.json"), r#"{"tag":"v1.1.0-beta.2"}"#).unwrap();
    std::fs::write(w.repo.join("not-a-key.pub"), "not a minisign key\n").unwrap();
    w.industry_toml(
        "tag = \"v1.1.0-beta.1\"\nkey = \"obeya-minisign.pub\"",
        "tag = \"v1.1.0-beta.2\"\nkey = \"not-a-key.pub\"",
    );
    let again = fake();
    match run(&again, &w) {
        Err(Stop::Settings(e)) => assert!(e.contains("not a minisign public key"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert_eq!(downloads(&again), 0, "the refused run asked the code host");
    assert!(
        !w.kept().join("vouched.json").exists(),
        "the old tag kept the set the good run wrote"
    );
    assert!(
        !moved.join("vouched.json").exists(),
        "the new tag kept a set an earlier run left"
    );
}

/// A run refused by the settings load keeps no kept set either: the load
/// `industry annex apply` runs first refuses a tag move that names a key
/// file which is not there, and the set of the good run must be gone all
/// the same, because the clear of the kept sets runs before that load
/// (#2527 A2). This test re-enacts that order at the crate's interface,
/// since the binary is not reachable from here: industry's unit test
/// `annex_apply_load_refusal_keeps_no_kept_set` is what guards the order
/// inside `annex_apply`, that the clear runs before the load.
#[test]
fn a_load_refusal_keeps_no_vouched_set_at_either_tag() {
    let key = TestKey::new();
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    let data = plugin_tarball(&room_files(ANNEX, VERSION));
    let f = fake();
    let [requires, _] = requires_files(TAG);
    fresh_made(&f, &key, &key, &data, &obeya_fixture(&requires));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        w.kept().join("vouched.json").exists(),
        "the good run wrote no set"
    );
    // The settings move the pin to another tag and name a key file that
    // is not there; a set an earlier run left stands at the new tag too.
    let moved = annex_releases(&w.l, SPEC).join("v1.1.0-beta.2");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::write(moved.join("vouched.json"), r#"{"tag":"v1.1.0-beta.2"}"#).unwrap();
    w.industry_toml(
        "tag = \"v1.1.0-beta.1\"\nkey = \"obeya-minisign.pub\"",
        "tag = \"v1.1.0-beta.2\"\nkey = \"gone.pub\"",
    );
    // What industry's annex_apply does before the settings load: every
    // kept set of the annex goes first.
    service_containers::annex_clear_kept(&w.l, SPEC).expect("the clear refused");
    match provision::layout::load_settings(&w.l, &w.repo) {
        Ok(_) => panic!("the load took a missing key file"),
        Err(p) => assert!(
            p.0.iter()
                .any(|s| s.contains("gone.pub") && s.contains("not a file")),
            "refused for another reason: {:?}",
            p.0
        ),
    }
    assert!(
        !w.kept().join("vouched.json").exists(),
        "the run was refused at the settings and the old tag's set still stands"
    );
    assert!(
        !moved.join("vouched.json").exists(),
        "the run was refused at the settings and the new tag's set still stands"
    );
}

/// The apply takes the lock of the proxy's names while it has the workshop's
/// container, and never the other way round.
#[test]
fn an_apply_takes_the_names_after_the_container() {
    let w = world();
    let answers = provision::layout::Answers {
        settings_url: "https://git.example.org/acme/settings".to_owned(),
        settings_dir: None,
        names: Some("tehas".to_owned()),
    };
    provision::layout::save(&w.l, &answers).unwrap();
    std::fs::create_dir_all(w.l.names_lock().parent().unwrap()).unwrap();
    let mut names = Some(files::Lock::new().take(&w.l.names_lock()).unwrap());
    let f = fake();
    fresh(&f);
    clone_pulled(&f, &w);
    let pair = AnnexPair {
        industry_version: INDUSTRY_VERSION,
        served_apis: SERVED,
        plugin_list: &[],
        answer_retries: ANNEX_ANSWER_RETRIES,
    };
    annex_create(&f, &w.l, &w.loaded(), &w.secrets, pair, SPEC, &mut |line| {
        if line.contains("waiting for it") {
            assert!(workshop::alone(&w.l, "secrets unset").is_err(), "{line}");
            names = None;
        }
    })
    .unwrap();
    assert!(names.is_none(), "it never asked for the names");
}
