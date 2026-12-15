//! The 2.0 to 2.1 update path driven host free over the recorded GitHub
//! replay: what is taken and in which order, what carries over, and what is
//! refused by name. The corpus records the read of the releases of
//! tehas-app/tehas-rec-releases; the laws ask the update the same read the
//! corpus recorded and stand the releases themselves with the ports' fake,
//! as the release module's own laws do. No network, no adapter host.

use super::testing::{dir, Dir};
use super::{output, release, steps, Host, Plan, Undo};
use std::env;
use std::fs;
use std::os::unix::fs as unix_fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tehas_core::home::{Home, State};
use tehas_core::{release as built_in, sum};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Actor, Caller, CodeHost, Got, Scope, Site};

/// The instance the replay corpus recorded the releases read for, as the
/// instance's TEHAS_RELEASE_REPO names it.
const RECORDED_REPO: &str = "tehas-app/tehas-rec-releases";

/// The head of the REST route the corpus recorded, read as parts: the route
/// itself belongs to the module that owns GitHub.
const REST: &str = "/repos/";

/// The recorded exchanges, beside the corpus in the adapter's fixtures.
const EXCHANGES: &str =
    include_str!("../../../adapter/tests/fixtures/github-replay/exchanges.json");

/// Where the laws keep their stubs: the build's scratch of the package, beside
/// the test binaries and off the tests' TMPDIR, which the gate holds empty.
fn scratch() -> PathBuf {
    env::var_os("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("CARGO_TARGET_DIR").map(|d| PathBuf::from(d).join("tmp")))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/tmp"))
        .join("rehearsal")
}

/// The stubs every law runs against, in one directory of its own that outlives
/// the laws' own: the minisign that only accepts the key built into tehas and
/// refuses a signature saying so, a docker that answers nothing, and the
/// instance whose settings every law carries over alike. All laws ask the same
/// values, so the process-wide settings they set answer alike whichever of
/// them runs. The instance directory comes back for the law that reads the
/// settings by path: another module's laws set and unset the setting in this
/// process too.
fn stubs() -> PathBuf {
    let dir = scratch();
    fs::create_dir_all(&dir).unwrap();
    let key = dir.join("built-in.pub");
    put(&key, built_in::KEY, false);
    let script = format!(
        "#!/bin/sh\nk=\nx=\nwhile [ $# -gt 0 ]; do\n  [ \"$1\" != -p ] || k=$2\n  [ \"$1\" != -x ] || x=$2\n  shift\ndone\ncmp -s \"$k\" '{}' || exit 1\ngrep -q refused \"$x\" && exit 1\nexit 0\n",
        key.display()
    );
    put(&dir.join("minisign"), &script, true);
    put(
        &dir.join(tehas_core::testing::DOCKER_BIN),
        "#!/bin/sh\nexit 1\n",
        true,
    );
    let path = env::var("PATH").unwrap_or_default();
    let prefix = format!("{}:", dir.display());
    if !path.starts_with(&prefix) {
        env::set_var("PATH", format!("{prefix}{path}"));
    }
    let instance = dir.join("instance");
    fs::create_dir_all(&instance).unwrap();
    put(&instance.join("instance.env"), "TEHAS_KNOWN=1\n", false);
    // Set once for the process: other laws of this crate set and unset these
    // settings too, and every writer of them widens the window of the others.
    static ONCE: std::sync::Once = std::sync::Once::new();
    let inst = instance.clone();
    ONCE.call_once(move || {
        env::set_var("TEHAS_INSTANCE_DIR", &inst);
        env::set_var("TEHAS_RELEASE_REPO", RECORDED_REPO);
    });
    instance
}

/// Write `body` when the file is not there with it already, through a name of
/// the writer's own and a rename, so a move over it cannot be refused as an
/// overwrite and a reader never sees half a file: the laws run in parallel and
/// all of them ask for the same bytes.
fn put(path: &Path, body: &str, exe: bool) {
    if fs::read_to_string(path).is_ok_and(|have| have == body) {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = path.with_extension(format!(
        "{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::write(&temp, body).unwrap();
    if exe {
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::rename(&temp, path).unwrap();
}

/// The host of a 2.0 install: its version on the host, current pointing at
/// it, and the history the switch to it left behind.
fn home_2_0(d: &Dir) -> Host {
    d.file("versions/v2.0.0/VERSION", "v2.0.0\n");
    d.file(
        Home::new(d.0.path()).state(State::ReleaseHistory),
        "v2.0.0\n",
    );
    unix_fs::symlink("versions/v2.0.0", d.0.join("current")).unwrap();
    Host {
        home: d.0.path().to_path_buf(),
        image: "tehas/pi-rukas:uid1000".to_string(),
        from: "release".to_string(),
    }
}

/// The target's settings rules: it loads and asks nothing this instance
/// lacks, and it names the one setting the instance sets.
const SETTINGS_OK: &str = "TEHAS_KNOWN\n# the release's own settings rules\ntehas_load() { :; }\ntehas_require_instance_settings() { true; }\n";

/// The 2.1 tree staged beside the 2.0 one, so the run switches instead of
/// downloading.
fn stage_2_1(d: &Dir) {
    d.file("versions/v2.1.0/VERSION", "v2.1.0\n");
    d.file("versions/v2.1.0/lib/config.sh", SETTINGS_OK);
}

/// The releases as the recorded instance has them for a 2.0 host: 2.1 is the
/// newest published, beside a prerelease of it, a draft ahead of it, and a
/// name that is no version.
fn world_2_1() -> World {
    World::new()
        .release("v1.9.0", &[])
        .release("v2.0.0", &[])
        .release("v2.1.0", &[])
        .release_as("v2.1.1-rc.1", false, true, &[])
        .release_as("v2.2.0", true, false, &[])
        .release("nightly", &[])
}

/// The asks a law's site answered, as the code host port saw them.
type Asks = Arc<Mutex<Vec<(Actor, String, Duration)>>>;

/// A handle maker on the fake, recording every ask it answered.
type Maker<'a> = Box<dyn Fn(&Actor, &str, Duration) -> Got<Box<dyn CodeHost + Send>> + 'a>;

fn recorder(world: &World) -> (Asks, Maker<'_>) {
    let asks: Asks = Arc::default();
    let handle = FakeSite::new(world);
    let site: Maker = Box::new({
        let asks = Arc::clone(&asks);
        move |by: &Actor, repo: &str, limit: Duration| {
            asks.lock()
                .unwrap()
                .push((by.clone(), repo.to_string(), limit));
            handle.code_host(by, Caller::new("update"))
        }
    });
    (asks, site)
}

fn history(d: &Dir) -> String {
    fs::read_to_string(Home::new(d.0.path()).state(State::ReleaseHistory)).unwrap()
}

fn current_names(d: &Dir) -> PathBuf {
    fs::read_link(d.0.join("current")).unwrap()
}

/// One exchange of the corpus, as it reads.
type Exchange = serde_json::Value;

/// The exchanges the corpus recorded for the releases read of the recorded
/// instance.
fn recorded_releases() -> Vec<Exchange> {
    let root: Exchange = serde_json::from_str(EXCHANGES).expect("the replay corpus reads");
    root["exchanges"]
        .as_array()
        .expect("the corpus holds its exchanges")
        .iter()
        .filter(|e| {
            e["operation"] == "code_host.releases"
                && e["instance"]["owner"] == "tehas-app"
                && e["instance"]["repo"] == "tehas-rec-releases"
        })
        .cloned()
        .collect()
}

/// A 2.1 update asked from a 2.0 install: the read it makes is the one the
/// replay recorded for the instance, the switch and the plan say 2.1 from
/// 2.0, and the steps the run owes run in the order the path defines them.
#[test]
fn a_2_1_update_asked_from_a_2_0_install_is_taken_and_its_steps_run_in_the_order_the_path_defines()
{
    stubs();
    let d = dir("rehearsal-taken");
    let host = home_2_0(&d);
    stage_2_1(&d);
    let world = world_2_1();
    let (asks, site) = recorder(&world);
    let mut plan = Plan::default();
    assert_eq!(release::go(&site, &host, None, &mut plan), 0);

    // The first ask is the read the corpus recorded, and the only handle it
    // needs: the factory's own at read scope, on the instance's project,
    // inside the update's own bound for one call out.
    let asked = asks.lock().unwrap().clone();
    assert!(!asked.is_empty());
    assert_eq!(asked[0].0, Actor::Ours(Scope::Read));
    assert_eq!(asked[0].1, RECORDED_REPO);
    assert_eq!(asked[0].2, Duration::from_secs(60));
    assert!(
        asked.iter().all(|(by, ..)| *by == Actor::Ours(Scope::Read)),
        "the anonymous handle is made only when the factory's refuses the read"
    );

    // The same read the corpus recorded for this instance: the releases of
    // the repository, GET, paged at a hundred to the first page, with the
    // anonymous entry beside it for a host with no credential.
    let recorded = recorded_releases();
    let body = recorded
        .iter()
        .find(|e| e["form"] == "body")
        .expect("the corpus recorded the signed-in releases read");
    assert_eq!(body["outbound"]["origin"], "api");
    assert_eq!(body["outbound"]["method"], "GET");
    assert_eq!(
        body["outbound"]["path"],
        format!("{REST}{{owner}}/{{repo}}/releases")
    );
    assert_eq!(
        body["sent"]["path"],
        format!("{REST}{RECORDED_REPO}/releases")
    );
    assert_eq!(body["sent"]["query"], "per_page=100&page=1");
    assert_eq!(
        body["query"].as_array().unwrap().len(),
        2,
        "the page and the size are both recorded"
    );
    assert!(recorded.iter().any(|e| e["form"] == "http"
        && e["sent"]["path"].as_str() == Some(format!("{REST}{RECORDED_REPO}/releases").as_str())
        && e["recording"]
            .as_str()
            .is_some_and(|r| r.starts_with("anonymous/"))),);
    assert_eq!(
        asked[0].1,
        format!(
            "{}/{}",
            body["instance"]["owner"].as_str().unwrap(),
            body["instance"]["repo"].as_str().unwrap()
        )
    );

    // The host is switched, and the plan says what the next step runs and
    // what an unfinished one puts back.
    assert_eq!(current_names(&d), Path::new("versions/v2.1.0"));
    assert_eq!(release::installed(&host), "v2.1.0");
    assert_eq!(plan.tree, host.current().display().to_string());
    assert_eq!(
        plan.undo,
        Some(Undo {
            to: "v2.1.0".to_string(),
            was: "v2.0.0".to_string(),
            image: None,
        })
    );
    assert_eq!(history(&d), "v2.0.0\nv2.1.0\n");

    // The steps these sources call for are every step of the path, each one
    // known, and the record of them runs in the order the path defines.
    let sources: Vec<String> = [
        "env.sh",
        "versions.env",
        "edge/docs.yml",
        "edge/router.yml",
        "labels.tsv",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let owed = steps::steps_for(&sources);
    let ids: Vec<&str> = owed.iter().map(|l| steps::words(l)[0]).collect();
    assert_eq!(ids, ["units", "sandbox", "docs", "edge", "labels"]);
    for line in &owed {
        assert!(steps::valid(line), "{line} is not a step of this path");
    }
    steps::record_lines(&host.home, &owed).unwrap();
    let from_the_record = steps::read_record(&host.home).unwrap();
    assert_eq!(from_the_record, steps::sorted(&owed));
    assert_eq!(from_the_record, owed);
}

/// What the 2.1 run carries over, by name: the instance's settings file as it
/// was, and the history that keeps every version it named and appends the
/// switch to 2.1.
#[test]
fn the_2_1_run_carries_the_instance_settings_and_appends_to_the_history() {
    let settings = stubs().join("instance.env");
    let d = dir("rehearsal-carries");
    let host = home_2_0(&d);
    stage_2_1(&d);
    let before = fs::read(&settings).unwrap();
    let world = world_2_1();
    let (_asks, site) = recorder(&world);
    let mut plan = Plan::default();
    assert_eq!(release::go(&site, &host, None, &mut plan), 0);

    // The settings survive the run byte for byte, and the run that needs them
    // names the one the instance sets.
    assert_eq!(fs::read(&settings).unwrap(), before);
    let carried = fs::read_to_string(d.0.join("versions/v2.1.0/lib/config.sh")).unwrap();
    assert!(
        carried.contains("TEHAS_KNOWN"),
        "the target must know the setting the instance has"
    );

    // The history keeps what it named and appends the move: the version the
    // host ran is still there to go back to.
    assert_eq!(history(&d), "v2.0.0\nv2.1.0\n");
    assert_eq!(current_names(&d), Path::new("versions/v2.1.0"));
    assert_eq!(
        fs::read_to_string(d.0.join("versions/v2.0.0/VERSION")).unwrap(),
        "v2.0.0\n"
    );
    assert_eq!(
        fs::read_to_string(d.0.join("versions/v2.1.0/VERSION")).unwrap(),
        "v2.1.0\n"
    );
}

/// The download of 2.1 verifies only against its own .sha256 and the key
/// built into tehas: an honest one switches the host, a tampered tarball, a
/// sum naming another file, and a refused signature all stop the run before
/// anything is unpacked, and the key a release left on the host is never read.
#[test]
fn the_2_1_download_verifies_only_against_its_sha256_and_the_key_built_into_tehas() {
    stubs();
    const T: &str = "tehas-v2.1.0-linux-x86_64.tar.gz";
    let honest = tarball_of_2_1("build-honest");
    let hex = sum::sha256_hex(&honest);

    // Honest, with a key a release left beside the versions: the built-in key
    // is the only one asked, and the host switches.
    let (d, host, rc) = download_case("honest", T, &honest, &format!("{hex}  {T}\n"), b"signed");
    assert_eq!(rc, 0);
    assert_eq!(current_names(&d), Path::new("versions/v2.1.0"));
    assert_eq!(release::installed(&host), "v2.1.0");
    assert_eq!(history(&d), "v2.0.0\nv2.1.0\n");
    assert!(d.0.join("versions/v2.1.0/lib/config.sh").is_file());

    // A byte changed after the sum was written: refused, and nothing changed.
    let mut tampered = honest.clone();
    tampered[0] ^= 0x01;
    let (d, host, rc) = download_case(
        "tampered",
        T,
        &tampered,
        &format!("{hex}  {T}\n"),
        b"signed",
    );
    assert_eq!(rc, 1);
    assert_refused(&d, &host);
    assert!(
        !d.0.join("versions/v2.1.0").exists(),
        "a refused release left a tree on the host"
    );

    // A sum that names another file is refused before it is read as a sum.
    let (d, host, rc) = download_case(
        "wrong-sum-name",
        T,
        &honest,
        &format!("{hex}  tehas-v9.9.9-linux-x86_64.tar.gz\n"),
        b"signed",
    );
    assert_eq!(rc, 1);
    assert_refused(&d, &host);
    assert!(
        !d.0.join("versions/v2.1.0").exists(),
        "a refused release left a tree on the host"
    );

    // A signature the key refuses: refused, and nothing changed.
    let (d, host, rc) = download_case(
        "bad-signature",
        T,
        &honest,
        &format!("{hex}  {T}\n"),
        b"refused",
    );
    assert_eq!(rc, 1);
    assert_refused(&d, &host);
    assert!(
        !d.0.join("versions/v2.1.0").exists(),
        "a refused release left a tree on the host"
    );

    // A file of the three missing: refused.
    let (d, host, rc) = download_case_missing("missing-file", T, &honest, &format!("{hex}  {T}\n"));
    assert_eq!(rc, 1);
    assert_refused(&d, &host);
    assert!(
        !d.0.join("versions/v2.1.0").exists(),
        "a refused release left a tree on the host"
    );
}

/// A release's tarball as the release workflow builds it: everything under
/// tehas-2.1.0/, saying its own version, with the settings rules that ask
/// nothing this instance lacks.
fn tarball_of_2_1(name: &str) -> Vec<u8> {
    let d = dir(name);
    d.file("build/tehas-v2.1.0/VERSION", "v2.1.0\n");
    d.file("build/tehas-v2.1.0/lib/config.sh", SETTINGS_OK);
    let out = d.0.join("tehas-v2.1.0-linux-x86_64.tar.gz");
    let (rc, said) = output(
        Command::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(d.0.join("build"))
            .arg("tehas-v2.1.0"),
    );
    assert_eq!(rc, 0, "{said}");
    fs::read(&out).unwrap()
}

/// One run against a 2.1 release whose files hold these bytes, from a 2.0
/// host that has never seen 2.1. The third file of the release is dropped
/// before the download, standing for a release that does not hold it.
fn download_case(
    name: &str,
    tarball: &str,
    bytes: &[u8],
    sum: &str,
    signature: &[u8],
) -> (Dir, Host, u8) {
    download_case_with(name, tarball, bytes, Some(sum), Some(signature))
}

fn download_case_missing(name: &str, tarball: &str, bytes: &[u8], sum: &str) -> (Dir, Host, u8) {
    download_case_with(name, tarball, bytes, Some(sum), None)
}

fn download_case_with(
    name: &str,
    tarball: &str,
    bytes: &[u8],
    sum: Option<&str>,
    signature: Option<&[u8]>,
) -> (Dir, Host, u8) {
    let d = dir(name);
    let host = home_2_0(&d);
    // A key a release left on the host, which no check may read.
    d.file("home/release/minisign.pub", "a key a release left\n");
    let names = [
        tarball.to_string(),
        format!("{tarball}.sha256"),
        format!("{tarball}.minisig"),
    ];
    let mut files: Vec<(&str, &[u8])> = vec![(names[0].as_str(), bytes)];
    if let Some(sums) = sum {
        files.push((names[1].as_str(), sums.as_bytes()));
    }
    if let Some(sig) = signature {
        files.push((names[2].as_str(), sig));
    }
    let world = World::new()
        .release("v2.0.0", &[])
        .release("v2.1.0", &files);
    let (_asks, site) = recorder(&world);
    let mut plan = Plan::default();
    let rc = release::go(&site, &host, None, &mut plan);
    (d, host, rc)
}

/// What a refused update leaves: the host on 2.0, the history as it was, and
/// current unmoved.
fn assert_refused(d: &Dir, host: &Host) {
    assert_eq!(current_names(d), Path::new("versions/v2.0.0"));
    assert_eq!(history(d), "v2.0.0\n");
    assert_eq!(release::installed(host), "v2.0.0");
}

/// A record written by the 2.0 update runs on 2.1: the retired unit names are
/// dropped by name and never come back, the line that named only retired
/// units is owed nothing, and the steps 2.1 owes merge in the order the path
/// defines.
#[test]
fn a_record_written_by_2_0_runs_on_2_1_without_the_retired_unit_names() {
    stubs();
    let d = dir("rehearsal-retired");
    let home = d.0.path();
    for retired in [
        "tehas-refresh.timer",
        "tehas-review.timer",
        "tehas-wiki.timer",
        "tehas-protolab.timer",
    ] {
        assert!(
            steps::RETIRED_UNITS.contains(&retired),
            "{retired} must stay on the retired list"
        );
    }
    let seed = [
        "labels",
        "units tehas-refresh.timer tehas-wiki.timer",
        "sandbox",
        "units tehas-dispatch.timer tehas-review.timer tehas-mcp.service tehas-protolab.timer",
        "edge --force-recreate",
    ];
    let text = seed.join("\n") + "\n";
    d.file(Home::new(home).state(State::UpdatePending), &text);

    // As 2.1 reads it: the names it retired are gone from the lines, the line
    // that named nothing live is gone, and what is left is all a step.
    let owed = steps::read_record(home).unwrap();
    assert_eq!(
        owed,
        [
            "labels",
            "sandbox",
            "units tehas-dispatch.timer tehas-mcp.service",
            "edge --force-recreate",
        ]
    );
    for line in &owed {
        assert!(steps::valid(line), "{line} is not a step of this path");
    }

    // What 2.1 owes merges in front of it: one units line, every line known,
    // the ids in the order the path defines, and no retired name revived.
    let sources: Vec<String> = [
        "systemd/tehas-dispatch.timer",
        "edge/docs.json",
        "labels.tsv",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mine = steps::steps_for(&sources);
    steps::record_lines(home, &mine).unwrap();
    let owed = steps::read_record(home).unwrap();
    let ids: Vec<&str> = owed.iter().map(|l| steps::words(l)[0]).collect();
    assert_eq!(ids, ["units", "sandbox", "docs", "edge", "labels"]);
    assert_eq!(owed[0], format!("units {}", steps::UNITS.join(" ")));
    let text = owed.join("\n");
    for retired in [
        "tehas-refresh",
        "tehas-review",
        "tehas-wiki",
        "tehas-protolab",
    ] {
        assert!(!text.contains(retired), "a retired name came back: {text}");
    }
}

/// A 2.1 that is refused is refused by name and changes nothing: an
/// unpublished version named by --to, a repository with nothing published, and
/// a target that asks for a setting this instance lacks all leave the host on
/// 2.0 with the history as it was; a switch that install.sh does not finish is
/// put back.
#[test]
fn a_refused_2_1_is_refused_by_name_and_changes_nothing() {
    stubs();

    // --to names a version that is not published.
    {
        let d = dir("rehearsal-refused-unpublished");
        let host = home_2_0(&d);
        stage_2_1(&d);
        let world = world_2_1();
        let (_asks, site) = recorder(&world);
        let mut plan = Plan::default();
        assert_eq!(release::go(&site, &host, Some("v9.9.9"), &mut plan), 1);
        assert_refused(&d, &host);
    }

    // The repository holds nothing published.
    {
        let d = dir("rehearsal-refused-empty");
        let host = home_2_0(&d);
        stage_2_1(&d);
        let world = World::new();
        let (_asks, site) = recorder(&world);
        let mut plan = Plan::default();
        assert_eq!(release::go(&site, &host, None, &mut plan), 1);
        assert_refused(&d, &host);
    }

    // The target asks for a setting this instance lacks: 78, said by name,
    // and current never moves.
    {
        let d = dir("rehearsal-refused-settings");
        let host = home_2_0(&d);
        d.file("versions/v2.1.0/VERSION", "v2.1.0\n");
        d.file(
            "versions/v2.1.0/lib/config.sh",
            "TEHAS_KNOWN\ntehas_load() { :; }\ntehas_require_instance_settings() { echo 'tehas: TEHAS_NEW_KNOB is not set' >&2; return 78; }\n",
        );
        let world = world_2_1();
        let (_asks, site) = recorder(&world);
        let mut plan = Plan::default();
        assert_eq!(release::go(&site, &host, None, &mut plan), 78);
        assert_refused(&d, &host);
        assert!(plan.undo.is_none(), "a refused run owes no undo");
    }

    // A switch whose install.sh does not finish is put back to 2.0.
    {
        let d = dir("rehearsal-undo");
        let host = home_2_0(&d);
        stage_2_1(&d);
        let world = world_2_1();
        let (_asks, site) = recorder(&world);
        let mut plan = Plan::default();
        assert_eq!(release::go(&site, &host, None, &mut plan), 0);
        assert_eq!(current_names(&d), Path::new("versions/v2.1.0"));
        let undo = plan.undo.take().expect("the switch is owed an undo");
        release::undo(&host, &undo);
        assert_eq!(current_names(&d), Path::new("versions/v2.0.0"));
        assert_eq!(release::installed(&host), "v2.0.0");
    }
}
