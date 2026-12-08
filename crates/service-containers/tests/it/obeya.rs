//! `industry annex apply obeya` against a fake runner and a fake GitHub, as
//! `tests/it/wizard.rs` runs `wizard create`: what is refused before any
//! machine, that the program comes only from a release signed with Obeya's
//! key, that no factory is touched, and that no secret is on a command line.

use crate::common::{self, Fake, World};

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use base64::Engine;
use provision::{Op, Service, Times};
use serde_json::json;
use service_containers::obeya::{
    self, CONFIG, CONTAINER, KEY_FILE, ModelFile, SECRETS, VipuneBuild, VipunePin, vipune_kept,
};
use service_containers::workshop::Stop;
use settings::view::Obeya;
use settings::view::{ObeyaNames, Sites};
use tehas_ports::fake::World as CodeWorld;
use tehas_ports::{Actor, Scope};

const APP_KEY: &str = common::APP_KEY;
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../provision/tests/fixtures");
/// Obeya's releases for these tests, made as its `scripts/pack-release.sh`
/// makes them and signed with a key made for them, whose secret half was
/// thrown away: `key.pub`; v1.1.0-beta.1's tarball, which holds [`PROGRAM`] as
/// `tehas-obeya` alone, signed as Obeya's and, in `as-industry.minisig`, as
/// industry's; and v1.1.0-beta.2's, signed as Obeya's, which holds a `README` too.
const OBEYA_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/obeya");
const GATEWAY_KEY: &str = common::GATEWAY_KEY;
const OBEYA_KEY: &str = "obeya-key-0123456789abcdefghijklmnopqrstu";
const SANDBOXED: &str = "Name:\ttehas-obeya\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// Obeya's fixed address on the example's bridge, below the wizard's.
const ADDRESS: &str = "192.0.2.252";
/// The release the fixtures above were signed for. The tests pass it to
/// `create` as the pin ([`run_pin`]), so it need not be the release
/// industry names, `industry::COMPATIBLE_OBEYA`: the fixtures' key has no
/// secret half left to sign another tag with.
const TAG: &str = "v1.1.0-beta.1";
/// The version main.rs passes in, industry's; a version that is no crate's.
const INDUSTRY_VERSION: &str = "9.8.7";
/// The program in the release's tarball.
const PROGRAM: &str = "the program";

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
fn fake() -> Fake {
    Fake::new(Some((
        provision::layout::OBEYA_REPO,
        CodeWorld::new()
            .named(provision::layout::OBEYA_REPO)
            .private(),
    )))
}

/// Each file downloaded from the release, the one read of it aside.
fn downloads(f: &Fake) -> u64 {
    f.code()
        .sent_by(&Actor::Ours(Scope::Files))
        .saturating_sub(1)
}

/// The container there from an earlier run, and running.
fn there(f: &Fake) {
    common::there(f, &SUITE);
}

/// The digest a run recorded, as the container keeps it.
fn applied(f: &Fake, digest: &str) {
    common::applied(f, &SUITE, digest);
}

/// The Obeya suite: its section, its names, its key and its release pin,
/// against the fixture the wizard's suite shares.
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
        obeya::releases(&self.l).join(TAG)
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
/// signed as `signature` says, with `sum` as its `.sha256`, or none.
fn released(f: &Fake, tag: &str, signature: &[u8], sum: Option<&[u8]>) {
    let [tarball, sum_name, sig] = provision::layout::obeya_files(tag, "x86_64");
    let data = obeya_fixture(&tarball);
    let mut files = vec![
        (tarball.as_str(), data.as_slice()),
        (sig.as_str(), signature),
    ];
    if let Some(sum) = sum {
        files.push((sum_name.as_str(), sum));
    }
    let _ = f.code().clone().release(tag, &files);
}

/// The `.sha256` of [`TAG`]'s tarball, as its release writes it.
fn good_sum() -> String {
    let [tarball, _, _] = provision::layout::obeya_files(TAG, "x86_64");
    sum_line(&tarball, &obeya_fixture(&tarball))
}

/// A well host with no Obeya container yet, and the release on GitHub.
fn fresh(f: &Fake) {
    let [_, _, sig] = provision::layout::obeya_files(TAG, "x86_64");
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
    vipune_released(f, VIPUNE_TARBALL, VIPUNE_PROGRAM, MODEL_FILES);
}

/// create with the obeya pin the caller names, for the pair's exactness.
fn run_pin(f: &Fake, w: &World, obeya_pin: &str) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    obeya::create(
        f,
        &w.l,
        &w.loaded(),
        &w.secrets,
        obeya::Pair {
            industry_version: INDUSTRY_VERSION,
            obeya_pin,
            vipune: vipune_pin(),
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

/// The good case: one regular file, its `.sha256` matching, its signature
/// Obeya's.
#[test]
fn the_program_comes_from_the_pinned_release_signed_with_obeyas_key() {
    let w = world();
    let f = fake();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [tarball, sum, _] = provision::layout::obeya_files(TAG, "x86_64");
    assert_eq!(downloads(&f), 3, "each file once");
    // A private repository: read with a token of industry's app.
    assert_eq!(f.code().sent_by(&Actor::Operator), 0);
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
    assert_eq!(obeya::releases(&w.l), roots);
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
/// folder above it others can write, and a link in place of root's folder
/// to a folder in the industry user's home, each stop the run with the
/// path and the reason before any container is touched.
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
    std::fs::create_dir_all(obeya::releases(&w.l).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&home, obeya::releases(&w.l)).unwrap();
    let e = refused(&w);
    assert!(
        e.contains(&format!(
            "{} is a link{why}",
            obeya::releases(&w.l).display()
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
    let [tarball, _, _] = provision::layout::obeya_files(TAG, "x86_64");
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
    let tarball = w
        .kept()
        .join(provision::layout::obeya_tarball(TAG, "x86_64"));
    std::fs::write(&tarball, "something else").unwrap();
    let again = fake();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&again), 3);
    assert_eq!(
        std::fs::read(&tarball).unwrap(),
        obeya_fixture(&provision::layout::obeya_tarball(TAG, "x86_64"))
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

/// A dangling link where the release is kept is cleared, and the release
/// downloaded again.
#[test]
fn a_dangling_link_for_the_kept_release_is_cleared() {
    let w = world();
    let kept = w.kept();
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(kept.with_file_name("nowhere"), &kept).unwrap();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&f), 3);
    assert!(std::fs::symlink_metadata(&kept).unwrap().is_dir());
}

#[test]
fn a_kept_sha256_changed_since_is_downloaded_again() {
    let w = world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let [_, sum, _] = provision::layout::obeya_files(TAG, "x86_64");
    std::fs::write(w.kept().join(&sum), format!("{}\n", "0".repeat(64))).unwrap();
    let again = fake();
    fresh(&again);
    run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(downloads(&again), 3);
    assert_eq!(
        std::fs::read_to_string(w.kept().join(&sum)).unwrap(),
        good_sum()
    );
}

fn refused_before_any_container(f: &Fake, w: &World, obeya_pin: &str) -> String {
    let got = run_pin(f, w, obeya_pin);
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
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("not as \"tehas-obeya v1.1.0-beta.1"), "{e}");

    // Industry's own signature, made with another key.
    let w = world();
    let f = fake();
    fresh_signed(&f, fixture("release.txt.minisig").as_bytes());
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("Obeya v1.1.0-beta.1"), "{e}");
    assert!(!w.kept().join("bin").exists());

    // Signed by Obeya's key, and the settings name another key.
    let w = world();
    std::fs::write(w.repo.join("obeya-minisign.pub"), fixture("test-key.pub")).unwrap();
    let f = fake();
    fresh(&f);
    let e = refused_before_any_container(&f, &w, TAG);
    assert!(e.contains("the signature does not hold"), "{e}");
}

#[test]
fn a_release_not_on_github_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v2.0.0\"");
    let f = fake();
    fresh(&f);
    // The pin is the tag the world names, so the exact-pin check lets the
    // create through and the missing release on GitHub is what refuses it.
    let e = refused_before_any_container(&f, &w, "v2.0.0");
    assert!(e.contains("Obeya v2.0.0"), "{e}");
}

/// v1.1.0-beta.1's tarball and signature, released as v1.1.0-beta.2 with a `.sha256` that
/// holds: the signature names its own tag, so it does not stand for another.
#[test]
fn a_release_signed_for_another_tag_is_refused_before_anything_is_unpacked() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    let f = fake();
    let [old_tarball, _, old_sig] = provision::layout::obeya_files(TAG, "x86_64");
    let [tarball, sum, sig] = provision::layout::obeya_files("v1.1.0-beta.2", "x86_64");
    let data = obeya_fixture(&old_tarball);
    let line = sum_line(&tarball, &data);
    let signature = obeya_fixture(&old_sig);
    let _ = f.code().clone().release(
        "v1.1.0-beta.2",
        &[
            (tarball.as_str(), data.as_slice()),
            (sig.as_str(), signature.as_slice()),
            (sum.as_str(), line.as_bytes()),
        ],
    );
    fresh(&f);
    let e = refused_before_any_container(&f, &w, "v1.1.0-beta.2");
    assert!(
        e.contains(&format!("not as \"tehas-obeya v1.1.0-beta.2 {tarball}\"")),
        "{e}"
    );
    assert!(
        !obeya::releases(&w.l)
            .join("v1.1.0-beta.2")
            .join("bin")
            .exists()
    );
}

/// Refused before any container, with nothing unpacked.
fn refused_unpacked_nothing(f: &Fake, w: &World, obeya_pin: &str) -> String {
    let e = refused_before_any_container(f, w, obeya_pin);
    assert!(!w.kept().join("bin").exists(), "{e}");
    e
}

/// `sum` as [`TAG`]'s `.sha256`, refused with `want` in the refusal.
fn refused_for_sum(sum: Option<&str>, want: &str) {
    let w = world();
    let f = fake();
    let [_, _, sig] = provision::layout::obeya_files(TAG, "x86_64");
    fresh_with(&f, &obeya_fixture(&sig), sum.map(str::as_bytes));
    let e = refused_unpacked_nothing(&f, &w, TAG);
    assert!(e.starts_with("Obeya v1.1.0-beta.1: "), "{e}");
    assert!(e.contains(want), "{sum:?}: {e}");
}

#[test]
fn a_sha256_that_does_not_match_the_tarball_is_refused_before_anything_is_unpacked() {
    let [tarball, _, _] = provision::layout::obeya_files(TAG, "x86_64");
    let other = format!("{}  {tarball}\n", "0".repeat(64));
    let want = format!("{tarball}: its SHA-256 is not the one {tarball}.sha256 names");
    refused_for_sum(Some(&other), &want);
    // The hash of another file, in the right shape.
    let other = format!("{}  {tarball}\n", sha256_hex(b"something else"));
    refused_for_sum(Some(&other), &want);
}

#[test]
fn a_release_with_no_sha256_is_refused_before_anything_is_unpacked() {
    let [_, sum, _] = provision::layout::obeya_files(TAG, "x86_64");
    refused_for_sum(None, &format!("the release v1.1.0-beta.1 has no {sum}"));
}

#[test]
fn a_malformed_sha256_is_refused_before_anything_is_unpacked() {
    let [tarball, sum, _] = provision::layout::obeya_files(TAG, "x86_64");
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

/// A tarball signed as Obeya's whose `.sha256` holds, which holds a
/// `README` beside the program: the unpack's own refusal stops the run.
#[test]
fn a_signed_tarball_that_holds_more_than_the_program_is_refused_before_any_container() {
    let w = world();
    w.industry_toml("tag = \"v1.1.0-beta.1\"", "tag = \"v1.1.0-beta.2\"");
    let f = fake();
    let [tarball, _, sig] = provision::layout::obeya_files("v1.1.0-beta.2", "x86_64");
    let sum = sum_line(&tarball, &obeya_fixture(&tarball));
    released(
        &f,
        "v1.1.0-beta.2",
        &obeya_fixture(&sig),
        Some(sum.as_bytes()),
    );
    fresh(&f);
    let e = refused_before_any_container(&f, &w, "v1.1.0-beta.2");
    assert!(
        e.contains(&format!(
            "{tarball} holds more than tehas-obeya: \"README\" too"
        )),
        "{e}"
    );
    let kept = obeya::releases(&w.l).join("v1.1.0-beta.2");
    assert!(kept.join(&tarball).is_file());
    assert!(!kept.join("bin").exists());
}

#[test]
fn an_architecture_with_no_release_is_refused() {
    let w = world();
    let f = fake();
    fresh(&f);
    f.answer(&["uname -m"], 0, "riscv64\n");
    let e = refused_before_any_container(&f, &w, TAG);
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
    match obeya::create(
        &f,
        &w.l,
        &loaded,
        &w.secrets,
        obeya::Pair {
            industry_version: INDUSTRY_VERSION,
            obeya_pin: TAG,
            vipune: vipune_pin(),
        },
        &mut |_| {},
    ) {
        Err(Stop::Settings(e)) => assert!(e.contains("obeya-minisign.pub"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
}

/// The pair is exact (tehas-industry#2105): industry names the one obeya
/// release it runs, so a `[annex.obeya.release]` tag other than that release is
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
            .replace("tag = \"v1.1.0-beta.1\"", "tag = \"v9.9.9\""),
    )
    .unwrap();
    let f = fake();
    fresh(&f);
    let e = match run_pin(&f, &w, TAG) {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    };
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
    assert!(
        e.contains("v9.9.9") && e.contains(TAG) && e.contains("[annex.obeya.release]"),
        "{e}"
    );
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
        install.ends_with("--no-install-recommends ca-certificates libstdc++6"),
        "{install}"
    );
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
        .find(|(argv, _)| argv.iter().any(|w| w == KEY_FILE))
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
    let f = fake();
    fresh(&f);
    // create writes the config with the version it is given.
    obeya::create(
        &f,
        &w.l,
        &w.loaded(),
        &w.secrets,
        obeya::Pair {
            industry_version: "9.8.7",
            obeya_pin: TAG,
            vipune: vipune_pin(),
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
    assert!(obeya::names_problems(&o, "tehas").is_empty());
    assert_eq!(obeya::names_problems(&o, "example.org").len(), 2);
}

#[test]
fn on_a_host_whose_names_match_caddy_gets_obeyas_site() {
    let w = world();
    with_names(&w, "tehas");
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let caddy = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    assert!(caddy.contains("http://obeya.tehas {"), "{caddy}");
    assert!(caddy.contains("path_regexp ^/annex/obeya/"), "{caddy}");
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
    let files = ["x86_64", "aarch64"].map(|a| provision::layout::obeya_files("v1.2.3", a));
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
        "program": provision::layout::OBEYA_PROGRAM,
        "release": {
            "files": files,
            // As `release::verify_obeya` wants it: product, tag, file.
            "trusted_comment": format!("{} v1.2.3 {}", provision::layout::OBEYA_PROGRAM, files[0][0]),
            "program_in_tarball": provision::layout::OBEYA_PROGRAM,
        },
    });
    sample(
        "install.json",
        &format!("{}\n", serde_json::to_string_pretty(&install).unwrap()),
    );
}

// --- memory = "vipune", refused until Obeya builds it (#2479) ------------------

/// The sentence `annex apply` stops with for `memory = "vipune"`, naming
/// `pin`, the Obeya release `create` is given.
fn vipune_refused(pin: &str) -> String {
    format!(
        "industry.toml: [annex.obeya.plant] memory \"vipune\" is refused: Obeya {pin}, \
         the release this industry runs, does not start with it, and vipune waits on an \
         Obeya that builds it (tehas-app/tehas-annex-obeya#571); set memory = \"local\" \
         or leave it out"
    )
}

/// The pinned Obeya refuses `memory = "vipune"` at start, so `annex apply`
/// refuses it first, as a setting, naming the pin it is given: nothing is
/// downloaded, kept or run, and no container is touched.
#[test]
fn a_vipune_memory_stops_the_apply_before_anything() {
    let w = world();
    vipune_on(&w);
    let f = fake();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Settings(e)) => assert_eq!(e, vipune_refused(TAG)),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    assert!(f.fetched().is_empty(), "{:?}", f.fetched());
    assert_eq!(downloads(&f), 0);
    assert!(!obeya::releases(&w.l).exists());
    // The sentence names the pin it was given, not a word of its own.
    let f = fake();
    fresh(&f);
    match run_pin(&f, &w, "v9.9.9") {
        Err(Stop::Settings(e)) => assert_eq!(e, vipune_refused("v9.9.9")),
        other => panic!("{other:?}"),
    }
}

// --- vipune and its model (#2364) ---------------------------------------------

/// The tarball of vipune these tests serve, the program `xz` gives back
/// from it, and the model's files: the test pin ([`vipune_pin`]) holds
/// their sums.
const VIPUNE_TARBALL: &[u8] = b"vipune's release tarball, as the tests serve it";
const VIPUNE_PROGRAM: &str = "vipune's program";
const MODEL_FILES: [(&str, &str); 2] = [
    ("onnx/model.onnx", "the model's graph"),
    ("tokenizer.json", "the model's tokenizer"),
];
const VIPUNE_REPO: &str = "randomm/vipune";
const MODEL_REVISION: &str = "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a";
/// Where the model is placed in the container, and where it is put
/// together first.
const MODELS: &str = "/var/lib/tehas-obeya/vipune-models";
const STAGED: &str = "/var/lib/tehas-obeya-vipune-models.new";
const SNAPSHOT: &str =
    "hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a";
const REF: &str =
    "hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a";

/// The pin the tests pass, as `obeya::VIPUNE_PIN` is shaped, its sums those of
/// the files above.
fn vipune_pin() -> &'static VipunePin<'static> {
    static PIN: std::sync::OnceLock<VipunePin<'static>> = std::sync::OnceLock::new();
    PIN.get_or_init(|| {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let builds = Box::leak(Box::new([VipuneBuild {
            arch: "x86_64",
            tarball_sha256: leak(sha256_hex(VIPUNE_TARBALL)),
            program_sha256: leak(sha256_hex(VIPUNE_PROGRAM.as_bytes())),
        }]));
        let files = Box::leak(Box::new(MODEL_FILES.map(|(path, text)| ModelFile {
            path,
            sha256: leak(sha256_hex(text.as_bytes())),
        })));
        VipunePin {
            repo: VIPUNE_REPO,
            version: "0.20.3",
            builds,
            model: "BAAI/bge-small-en-v1.5",
            revision: MODEL_REVISION,
            files,
        }
    })
}

/// The tarball `xz` unpacks, as vipune's release packs it: a folder named
/// for the build, the program in it with its text files.
fn unpacked(program: &str) -> String {
    let mut b = tar::Builder::new(Vec::new());
    for (name, text) in [
        ("vipune-x86_64-unknown-linux-gnu/README.md", "read me"),
        ("vipune-x86_64-unknown-linux-gnu/vipune", program),
    ] {
        let mut h = tar::Header::new_gnu();
        h.set_size(text.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, name, text.as_bytes()).unwrap();
    }
    String::from_utf8(b.into_inner().unwrap()).unwrap()
}

/// vipune's release on the fake GitHub holding `tarball`, `xz` giving back
/// `program` from it, the model's files served as `files` say, and no
/// model placed in the container yet.
fn vipune_released(f: &Fake, tarball: &[u8], program: &str, files: [(&str, &str); 2]) {
    f.also(
        VIPUNE_REPO,
        CodeWorld::new()
            .named(VIPUNE_REPO)
            .release("v0.20.3", &[(&VipunePin::tarball("x86_64"), tarball)]),
    );
    f.answer(&["xz --decompress --stdout --"], 0, &unpacked(program));
    for (path, text) in files {
        f.serve(&vipune_pin().model_url(path), text.as_bytes());
    }
    f.answer(&[&format!("test ! -L {MODELS}")], 1, "");
}

/// The example settings of [`world`], Obeya's `memory = "vipune"`: only
/// then does industry give Obeya's container vipune and its model.
fn vipune_world() -> World {
    let w = world();
    vipune_on(&w);
    w
}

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

/// A host that is well, vipune's release and the model as `vipune_as` says.
fn fresh_vipune(f: &Fake, vipune_as: impl FnOnce(&Fake)) {
    vipune_as(f);
    let [_, _, sig] = provision::layout::obeya_files(TAG, "x86_64");
    released(f, TAG, &obeya_fixture(&sig), Some(good_sum().as_bytes()));
    f.answer(&["uname -m"], 0, "x86_64\n");
    common::well_host(f, &SUITE, ADDRESS);
}

/// The line of a step that ran holding every one of `parts`, and where.
fn ran_at(ran: &[String], parts: &[&str]) -> usize {
    ran.iter()
        .position(|l| parts.iter().all(|p| l.contains(p)))
        .unwrap_or_else(|| panic!("no line holds {parts:?}: {ran:#?}"))
}

/// vipune is installed in Obeya's container from the pinned release, its
/// program checked on the host against the pinned sums of the tarball and
/// of the program, and again in place; the model is put together in a
/// folder of root's, checked there, and only then moved to where Obeya
/// reads it, root's and read only, its ref holding the revision with no
/// newline. All of it before Obeya is started with what was written.
#[test]
fn vipune_and_its_model_are_installed_and_checked() {
    let w = vipune_world();
    let f = fake();
    fresh(&f);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let (dir, model) = vipune_kept(&w.l, vipune_pin());
    // On the host: the tarball as released, read with no credential, and
    // the program from it; each model file from its pinned revision.
    assert_eq!(
        std::fs::read(dir.join(VipunePin::tarball("x86_64"))).unwrap(),
        VIPUNE_TARBALL
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("bin/vipune")).unwrap(),
        VIPUNE_PROGRAM
    );
    assert!(f.reaches.borrow().contains(&"anonymous"), "{:?}", f.reaches);
    for (path, text) in MODEL_FILES {
        assert_eq!(std::fs::read_to_string(model.join(path)).unwrap(), text);
    }
    assert_eq!(
        f.fetched(),
        MODEL_FILES.map(|(p, _)| format!(
            "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/{MODEL_REVISION}/{p}"
        ))
    );
    for at in [&dir, &model] {
        assert!(at.starts_with(obeya::releases(&w.l)), "{}", at.display());
        let mode = std::fs::metadata(at).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", at.display());
    }
    assert!(
        said.iter()
            .any(|l| l == "vipune-x86_64-unknown-linux-gnu.tar.xz: the SHA-256 industry pins"),
        "{said:#?}"
    );
    // In the container, in this order.
    let ran = f.ran();
    let pin = vipune_pin();
    let program = ran_at(
        &ran,
        &[
            "install ",
            &dir.join("bin/vipune").display().to_string(),
            "/usr/local/bin/vipune",
        ],
    );
    let checked = ran_at(
        &ran,
        &[
            &format!(
                "printf '%s  %s\\n' {} /usr/local/bin/vipune",
                pin.builds[0].program_sha256
            ),
            "sha256sum --check --strict --quiet",
        ],
    );
    let room = ran_at(&ran, &[&format!("rm -rf {STAGED}")]);
    let dirs = ran_at(&ran, &["install -d -m 0755 -o root -g root", STAGED]);
    let pushes: Vec<usize> = MODEL_FILES
        .iter()
        .map(|(path, _)| {
            ran_at(
                &ran,
                &[
                    "push ",
                    &model.join(path).display().to_string(),
                    &format!("obeya:{STAGED}/{SNAPSHOT}/{path}"),
                ],
            )
        })
        .collect();
    let reference = ran_at(
        &ran,
        &["put ", &format!("{STAGED}/{REF}"), "root:root 0644"],
    );
    let owned = ran_at(&ran, &["chown -R --no-dereference root:root", STAGED]);
    let read_only = ran_at(&ran, &["chmod -R u=rwX,go=rX", STAGED]);
    let sums = format!(
        "printf '%s  %s\\n' {} onnx/model.onnx {} tokenizer.json | sha256sum --check --strict --quiet",
        pin.files[0].sha256, pin.files[1].sha256
    );
    let model_checked = ran_at(&ran, &[&format!("cd {STAGED}/{SNAPSHOT} && {sums}")]);
    let placed = ran_at(
        &ran,
        &[&format!("rm -rf {MODELS} && mv -T {STAGED} {MODELS}")],
    );
    let restart = ran_at(&ran, &["systemctl restart tehas-obeya.service"]);
    let mut order = vec![program, checked, room, dirs];
    order.extend(&pushes);
    order.extend([reference, owned, read_only, model_checked, placed, restart]);
    assert!(order.is_sorted(), "{order:?}: {ran:#?}");
    assert_eq!(
        f.input_of(&format!("{STAGED}/{REF}")).as_deref(),
        Some(MODEL_REVISION),
        "the ref holds the revision, with no newline"
    );
}

/// Only the program's own folder, `bin`, is pushed for vipune: the
/// tarball and the model's files are not on the program's path.
#[test]
fn the_vipune_program_is_the_one_file_of_its_folder() {
    let w = vipune_world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let (dir, _) = vipune_kept(&w.l, vipune_pin());
    let names: Vec<_> = std::fs::read_dir(dir.join("bin"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["vipune"]);
}

/// A run whose files are all kept with their pinned sums downloads none
/// again; a placed model that checks out in the container is not placed
/// again, while the program is installed and checked as before.
#[test]
fn what_is_kept_and_placed_is_not_fetched_or_placed_again() {
    let w = vipune_world();
    let first = fake();
    fresh(&first);
    run(&first, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let f = fake();
    fresh_vipune(&f, |f| {
        // Nothing is served: a download would find nothing.
        f.also(VIPUNE_REPO, CodeWorld::new().named(VIPUNE_REPO));
        f.answer(
            &["xz --decompress --stdout --"],
            0,
            &unpacked(VIPUNE_PROGRAM),
        );
        // The model placed in the container checks out.
        f.answer(&[&format!("test ! -L {MODELS}")], 0, "");
    });
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(f.fetched().is_empty(), "{:?}", f.fetched());
    let ran = f.ran();
    ran_at(&ran, &["/usr/local/bin/vipune", "sha256sum --check"]);
    // The staging folder an earlier run may have left goes on every run,
    // and nothing else is done with it while the placed model checks out.
    let staged: Vec<&String> = ran.iter().filter(|l| l.contains(STAGED)).collect();
    assert_eq!(
        staged,
        [&format!("exec obeya: rm -rf {STAGED}")],
        "{ran:#?}"
    );
}

/// The placed model is kept only when everything in it is root's, written
/// by no group and no other user, and a plain file or folder: the check
/// finds that first, and only then reads the files and their sums, so Obeya's
/// user can neither keep a copy of its own there nor have root read a
/// FIFO or a device it planted.
#[test]
fn the_placed_model_is_seen_to_be_roots_before_it_is_read() {
    let w = vipune_world();
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.asked();
    let probe = ran
        .iter()
        .find(|l| l.contains(&format!("test ! -L {MODELS}")))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    let find = format!(
        "test -z \"$(find {MODELS} \\( ! -user root -o ! -group root -o -perm /022 -o ! \\( -type f -o -type d \\) \\) -print -quit)\""
    );
    let at = |part: &str| {
        probe
            .find(part)
            .unwrap_or_else(|| panic!("{part} is not in {probe}"))
    };
    assert!(at(&format!("test -d {MODELS}")) < at(&find), "{probe}");
    assert!(at(&format!("test ! -L {MODELS}")) < at(&find), "{probe}");
    assert!(at(&find) < at(&format!("cd {MODELS}/")), "{probe}");
    assert!(at(&find) < at("sha256sum"), "{probe}");
    assert!(at(&find) < at("$(cat "), "{probe}");
}

/// With `memory = "local"`, Obeya's default, nothing of vipune is fetched,
/// kept or put in the container: a host that does not use vipune needs
/// neither vipune's release nor the model's site.
#[test]
fn a_local_memory_gets_no_vipune() {
    let w = world();
    assert_eq!(w.obeya().section.memory, settings::view::Memory::Local);
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(f.fetched().is_empty(), "{:?}", f.fetched());
    let (dir, model) = vipune_kept(&w.l, vipune_pin());
    assert!(!dir.exists() && !model.exists());
    let every = f.every_line();
    assert!(!every.iter().any(|l| l.contains("vipune")), "{every:#?}");
    ran_at(&f.ran(), &["systemctl restart tehas-obeya.service"]);
}

/// Turning vipune on is a settings change alone: the next apply, its
/// config changed, fetches and places vipune and its model.
#[test]
fn turning_vipune_on_installs_it_at_the_next_apply() {
    let w = world();
    let first = fake();
    fresh(&first);
    run(&first, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(first.fetched().is_empty());
    vipune_on(&w);
    let f = fake();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.fetched().len(), MODEL_FILES.len(), "{:?}", f.fetched());
    ran_at(&f.ran(), &[&format!("mv -T {STAGED} {MODELS}")]);
}

/// What a refused vipune file leaves: the run stops before any container
/// is touched, says the file and both sums, and the file is not kept.
fn refused(f: &Fake, w: &World, names: &str) {
    let e = match run(f, w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("{other:?}"),
    };
    assert!(e.contains(names), "{e}");
    assert!(
        e.contains("not ") && e.contains("the one industry pins"),
        "{e}"
    );
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.starts_with(&format!("launch {CONTAINER} "))),
        "{ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.contains("vipune")), "{ran:#?}");
}

#[test]
fn a_vipune_tarball_whose_sum_is_not_pinned_stops_the_apply() {
    let w = vipune_world();
    let f = fake();
    fresh_vipune(&f, |f| {
        vipune_released(f, b"another tarball", VIPUNE_PROGRAM, MODEL_FILES);
    });
    refused(
        &f,
        &w,
        "vipune-x86_64-unknown-linux-gnu.tar.xz: its SHA-256 is",
    );
    let (dir, _) = vipune_kept(&w.l, vipune_pin());
    assert!(!dir.join(VipunePin::tarball("x86_64")).exists());
}

#[test]
fn a_vipune_program_whose_sum_is_not_pinned_stops_the_apply() {
    let w = vipune_world();
    let f = fake();
    fresh_vipune(&f, |f| {
        vipune_released(f, VIPUNE_TARBALL, "another program", MODEL_FILES);
    });
    refused(
        &f,
        &w,
        "vipune-x86_64-unknown-linux-gnu/vipune in vipune-x86_64-unknown-linux-gnu.tar.xz: its SHA-256 is",
    );
    let (dir, _) = vipune_kept(&w.l, vipune_pin());
    assert!(!dir.join("bin/vipune").exists());
}

#[test]
fn a_model_file_whose_sum_is_not_pinned_stops_the_apply() {
    let w = vipune_world();
    let f = fake();
    fresh_vipune(&f, |f| {
        vipune_released(
            f,
            VIPUNE_TARBALL,
            VIPUNE_PROGRAM,
            [MODEL_FILES[0], ("tokenizer.json", "another tokenizer")],
        );
    });
    refused(
        &f,
        &w,
        "BAAI/bge-small-en-v1.5 tokenizer.json: its SHA-256 is",
    );
    let (_, model) = vipune_kept(&w.l, vipune_pin());
    assert!(!model.join("tokenizer.json").exists());
}

/// A tarball that holds no program where the build's folder puts it is
/// refused, with nothing installed.
#[test]
fn a_vipune_tarball_with_no_program_stops_the_apply() {
    let w = vipune_world();
    let f = fake();
    fresh_vipune(&f, |f| {
        vipune_released(f, VIPUNE_TARBALL, VIPUNE_PROGRAM, MODEL_FILES);
        f.answer(&["xz --decompress --stdout --", "x86_64"], 0, "");
    });
    let e = match run(&f, &w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("{other:?}"),
    };
    assert!(
        e.contains("holds no vipune-x86_64-unknown-linux-gnu/vipune"),
        "{e}"
    );
}

/// The model's file is fetched from the pinned revision on the model's
/// site, and a model file missing there stops the apply.
#[test]
fn a_model_file_that_is_not_there_stops_the_apply() {
    let w = vipune_world();
    let f = fake();
    fresh_vipune(&f, |f| {
        f.also(
            VIPUNE_REPO,
            CodeWorld::new().named(VIPUNE_REPO).release(
                "v0.20.3",
                &[(&VipunePin::tarball("x86_64"), VIPUNE_TARBALL)],
            ),
        );
        f.answer(
            &["xz --decompress --stdout --"],
            0,
            &unpacked(VIPUNE_PROGRAM),
        );
    });
    let e = match run(&f, &w) {
        Err(Stop::Failed(e)) => e,
        other => panic!("{other:?}"),
    };
    assert!(e.contains("onnx/model.onnx: missing or refused"), "{e}");
}

/// The pin industry runs names what Obeya v1.1.0-beta.2's `MANIFEST`
/// names, a build for each architecture Obeya is released for, and sums
/// that read as SHA-256.
#[test]
fn the_pin_is_vipune_0_20_3_and_the_manifests_model() {
    let p = obeya::VIPUNE_PIN;
    assert_eq!(p.version, "0.20.3");
    assert_eq!(p.model, "BAAI/bge-small-en-v1.5");
    assert_eq!(p.revision, MODEL_REVISION);
    let arches: Vec<&str> = p.builds.iter().map(|b| b.arch).collect();
    assert_eq!(arches, ["x86_64", "aarch64"]);
    let paths: Vec<&str> = p.files.iter().map(|f| f.path).collect();
    assert_eq!(paths, ["onnx/model.onnx", "tokenizer.json"]);
    let hex = |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    for b in p.builds {
        assert!(hex(b.tarball_sha256) && hex(b.program_sha256), "{b:?}");
    }
    for f in p.files {
        assert!(hex(f.sha256), "{f:?}");
    }
}

/// The vipune version, the model, its revision and each file's sum are the
/// ones the vendored tehas pins for vipune
/// (`vendor/tehas/host/versions.env`): a change to either is seen here, not
/// on a host.
#[test]
fn the_pin_agrees_with_the_vendored_versions() {
    let env: std::collections::HashMap<&str, &str> = service_containers::toolchain::VENDORED
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .collect();
    let named = |k: &str| {
        *env.get(k)
            .unwrap_or_else(|| panic!("versions.env has no {k}"))
    };
    let p = obeya::VIPUNE_PIN;
    assert_eq!(p.version, named("VIPUNE_VERSION"));
    assert_eq!(p.model, named("VIPUNE_MODEL"));
    assert_eq!(p.revision, named("VIPUNE_MODEL_REVISION"));
    let sums: Vec<(&str, &str)> = p.files.iter().map(|f| (f.path, f.sha256)).collect();
    assert_eq!(
        sums,
        [
            ("onnx/model.onnx", named("VIPUNE_MODEL_SHA256_ONNX")),
            ("tokenizer.json", named("VIPUNE_MODEL_SHA256_TOKENIZER")),
        ]
    );
}
