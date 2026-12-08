//! `industry annex apply obeya` (tehas-obeya's spec `2026-11-18-obeya.md`, "How
//! industry runs it"): the Incus system container `obeya` that runs
//! `tehas-obeya`. The Obeya item in each factory's menu comes from the host
//! bridge, which the workshop answers for each factory it serves Obeya for,
//! so no factory is touched here. This is the wizard's container recipe
//! ([`crate::service`]) with Obeya's names, and one difference: Obeya is
//! released from its own repository, so its program comes from the release
//! `[annex.obeya.release]` pins, checked against the public key that names, not
//! from industry's tarball.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings, the secrets and the release key. Then:
//!
//! 1. With Obeya on for any factory: the release the settings name,
//!    downloaded once into a folder of root's alone and checked on every
//!    run against its `.sha256` and Obeya's key, its signed declaration of
//!    the APIs it needs fitting the ones industry serves (a misfit is a
//!    setting, refused before anything is unpacked, and its declaration is
//!    downloaded and checked before its tarball is asked for at all; a
//!    release that carries no declaration is refused from the list of files
//!    the release carries, by that value and not by a failed download), and
//!    its program unpacked from it, the package holding only the program
//!    and files under `plugin/` ([`unpack`]), the plugin folders checked
//!    and vouched for ([`vouch`]) as `vouched.json` beside the kept release
//!    (#2527), and the program seen to be root's alone and those
//!    bytes right before it is installed ([`as_checked`]); [`container_steps`], the container at
//!    its fixed address on the bridge, which Caddy lets reach the workshop's
//!    `/annex/obeya/*` and nothing else; then [`steps`] and [`start_steps`] unless
//!    the container says it has applied exactly them (a digest); Caddy's
//!    names. With Obeya on for no factory, a container that is there is
//!    turned off.
//! 2. The workshop is asked which factories it serves Obeya for. One it does
//!    not serve yet is named, so the workshop is restarted.
//!
//! Every secret reaches the container on a command's standard input, never
//! on its command line (AGENTS.md rule 5).

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde_json::json;
use settings::Settings;
use settings::view::Obeya;
use settings::view::annex::Release;

mod fits;
mod vouch;

use crate::machine;
use crate::service::{self, Recipe};
use crate::workshop::{Put, Stop, asked, strings};
use provision::Service;
use provision::create::{self, Runner, Step};
use provision::layout::Layout;
use provision::layout::Loaded;
use settings::bridge::obeya_address;

/// The container, and the user that runs the service in it.
pub const CONTAINER: &str = settings::view::annex::NAME;
pub const USER: &str = settings::view::annex::NAME;
/// The service's state: the shared store and each person's.
pub const STATE: &str = "/var/lib/tehas-obeya";
/// What the service reads and cannot write: root's, read through its group.
const SETTINGS: &str = "/etc/tehas-obeya";
/// What `tehas-obeya serve` reads.
pub const CONFIG: &str = "/etc/tehas-obeya/config.json";
/// The secrets the service reads, as files of mode 640 named by their
/// variables.
pub const SECRETS: &str = "/etc/tehas-obeya/secrets";
/// `INDUSTRY_ANNEX_OBEYA_KEY` for the unit's environment, which systemd reads as
/// root before the service starts. Only root reads the file.
pub const KEY_FILE: &str = "/etc/tehas-obeya/key.env";
/// The program, from Obeya's release.
pub const PROGRAM: &str = provision::layout::OBEYA_PROGRAM;
const UNIT: &str = "tehas-obeya.service";
const DROP_INS: &str = "/etc/systemd/system/tehas-obeya.service.d";
const STATUS_SH: &str = "cat /proc/$(systemctl show -p MainPID --value tehas-obeya.service)/status";
/// Obeya keeps no checkout: its trusted roots are all it needs.
const PACKAGES: [&str; 1] = ["ca-certificates"];
const HAS_ROOTS: &str = "test -s /etc/ssl/certs/ca-certificates.crt";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct ObeyaMachine<'a> {
    pub image: &'a str,
    /// The directory that holds the program.
    pub bin: &'a Path,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
}

/// Obeya's words for the shared recipe: its names, its paths, and the step
/// names and refusals it says about itself.
fn recipe() -> Recipe<'static> {
    Recipe {
        service: Service::Obeya,
        user: USER,
        state: STATE,
        state_mode: "0700",
        settings_dir: SETTINGS,
        config: CONFIG,
        secrets: SECRETS,
        key_file: KEY_FILE,
        key_env: settings::view::annex::ANNEX_OBEYA_KEY,
        key_words: "Obeya's key",
        program: PROGRAM,
        unit: UNIT,
        drop_ins: DROP_INS,
        status_sh: STATUS_SH,
        packages: &PACKAGES,
        has_packages: HAS_ROOTS,
        install_words: "install the trusted roots",
        user_words: "make Obeya's user",
        enable_words: "start Obeya at boot",
        restart_words: "start Obeya with what was written",
        answer_words: "see Obeya answer",
        turn_off_words: "turn Obeya off",
        container_words: "Obeya's container",
        no_sandbox_words: "Obeya did not run under its sandbox (NoNewPrivs and no capabilities), so it is stopped, will not start at boot, and nothing is recorded as applied",
        applied_words: "Obeya's files and program: already applied",
        served_route: "/annex/obeya/serves",
        header: settings::view::annex::ANNEX_KEY_HEADER,
        names_itself: Some(settings::view::annex::NAME),
        workshop_calls_words: "Obeya's calls would not reach it",
        workshop_needed_words: "Obeya",
    }
}

/// The container, its trusted roots, its user and its directories. As the
/// wizard's: no shell for its user, and no setuid file left.
pub fn container_steps(image: &str, address: Ipv4Addr) -> Result<Vec<Step>, String> {
    service::container_steps(&recipe(), image, address)
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub fn steps(c: &ObeyaMachine<'_>) -> Result<Vec<Step>, String> {
    service::steps(&recipe(), c.bin, &c.puts)
}

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub fn start_steps(
    c: &ObeyaMachine<'_>,
    address: Ipv4Addr,
    port: u16,
) -> Result<Vec<Step>, String> {
    service::start_steps(&recipe(), &c.puts, address, port)
}

/// Obeya's page of `factory`, which its menu item opens.
pub fn page(o: &Obeya, factory: &str) -> String {
    format!("{}/f/{factory}", o.section.url)
}

/// `config.json`: what `tehas-obeya serve` reads, for the factories Obeya is
/// on for (the spec's section 2). No secret is in it, and nothing of
/// `[annex.obeya.release]`, which is industry's. Each factory's dashboard is the
/// one origin that may frame its pages. The workshop is reached through Caddy
/// on the bridge, as the landing site. From `pair`: `industry_version`, the
/// release industry runs, the binary's, and `industry_apis`, the APIs
/// industry serves and the version of each, in the table's order, which
/// Obeya checks at start (docs/specs/2026-12-01-ui-layer.md, section 11.3).
pub fn config_json(o: &Obeya, pair: Pair<'_>) -> Result<String, Stop> {
    let setting = |e: &str| Stop::Settings(e.to_owned());
    let f = o.workshop.as_ref().ok_or_else(|| {
        setting(&format!(
            "industry.toml: {} needs a [workshop]",
            settings::view::annex::section(settings::view::annex::NAME, None)
        ))
    })?;
    let landing = f.url.as_deref().ok_or_else(|| {
        setting(
            "industry.toml: [workshop] url is needed for Obeya: it is the landing site \
             Obeya signs people in through",
        )
    })?;
    let g = o
        .gateway
        .as_ref()
        .ok_or_else(|| setting("industry.toml has no [gateway]"))?;
    let bridge = o.bridge().map_err(Stop::Settings)?;
    let factories: serde_json::Map<String, serde_json::Value> = o
        .factories
        .iter()
        .map(|name| {
            // None frames no page: Obeya then serves the factory in a full
            // page alone.
            let dashboard = settings::dashboard_origin(landing, name);
            (name.clone(), json!({ "dashboard": dashboard }))
        })
        .collect();
    // The map is built by hand, not with the json! macro, so the annex's
    // key can come from the annex module (#2259). The insertion order is
    // the file's order: serde_json keeps it (preserve_order).
    let mut object = serde_json::Map::new();
    object.insert(settings::view::annex::NAME.to_owned(), json!(o.section));
    object.insert("gateway_url".to_owned(), json!(g.url));
    object.insert(
        "workshop".to_owned(),
        json!({"url": format!("http://{bridge}"), "landing": landing}),
    );
    object.insert("industry_version".to_owned(), json!(pair.industry_version));
    let apis: serde_json::Map<_, _> = pair
        .served_apis
        .iter()
        .map(|(api, v)| ((*api).to_owned(), json!(v)))
        .collect();
    object.insert("industry_apis".to_owned(), json!(apis));
    object.insert("factories".to_owned(), json!(factories));
    let v = serde_json::Value::Object(object);
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| Stop::Failed(format!("config.json: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// What is wrong with the names, on a host whose Caddy serves `suffix`:
/// Obeya sends the workshop's site the landing site's host, so `[workshop]
/// url` must be `industry.<suffix>`, the name Caddy's door is written for,
/// and `[annex.obeya] url` must be `obeya.<suffix>`, the name its site has.
pub fn names_problems(o: &Obeya, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    service::workshop_names(
        &recipe(),
        &mut out,
        o.workshop.as_ref().and_then(|f| f.url.as_deref()),
        suffix,
    );
    let want = format!("{}.{suffix}", settings::view::annex::NAME);
    if service::host_of(&o.section.url) != want {
        out.push(format!(
            "industry.toml: annex {:?} url {:?} is not on {want}, the name Caddy gives Obeya here",
            settings::view::annex::NAME,
            o.section.url
        ));
    }
    out
}

/// The shortest key the workshop takes from Obeya.
pub const KEY_MIN: usize = service::KEY_MIN;

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: Obeya acts as each person, through the workshop.
fn service_secrets(tokens: &str) -> Result<(Vec<(String, String)>, String), Stop> {
    service::service_secrets(&recipe(), tokens)
}

/// The release `[annex.obeya.release]` pins, and the public key its file holds,
/// read from the tree of the settings `repo`, root's copy of them, and
/// checked to be a key.
fn release_key<'a>(o: &'a Obeya, repo: &Path) -> Result<(&'a Release, String), Stop> {
    let r = o.section.release.as_ref().ok_or_else(|| {
        Stop::Settings(format!(
            "industry.toml: {} is needed for annex apply {}: the tag of tehas-obeya \
             to run and the file of its public key (deploy/README.md, \"Obeya\")",
            settings::view::annex::section(settings::view::annex::NAME, Some("release")),
            settings::view::annex::NAME
        ))
    })?;
    let path = repo.join(&r.key);
    let key = std::fs::read_to_string(&path)
        .map_err(|e| Stop::Settings(format!("{}: {e}", path.display())))?;
    if !provision::layout::is_key(&key) {
        return Err(Stop::Settings(format!(
            "{}: not a minisign public key; it is the public half of the key Obeya's \
             releases are signed with",
            path.display()
        )));
    }
    Ok((r, key))
}

/// Where Obeya's releases are kept on the host, a directory per tag: a
/// folder of root's alone, outside the industry user's home, as root
/// installs the program it unpacks there.
pub fn releases(l: &Layout) -> PathBuf {
    l.obeya_releases()
}

/// A release of `tag` in `dir`, checked: the tarball for `arch` and the
/// declaration of what the release needs of industry.
struct Checked {
    /// The tarball's bytes, which are what is unpacked, so what is unpacked
    /// is what was checked.
    tarball: Vec<u8>,
    /// The declaration's bytes, `tehas-obeya-<tag>-requires.json`.
    requires: Vec<u8>,
}

/// The tarball of `tag` for `arch` in `dir`, once its checks hold on their
/// own: its SHA-256 is the one its `.sha256` names, and it is signed with
/// Obeya's `key` as the tarball of that tag, each signature naming its own
/// file of that tag.
fn checked_tarball(dir: &Path, key: &str, tag: &str, arch: &str) -> Result<Vec<u8>, String> {
    let [tarball, sum, sig] = provision::layout::obeya_files(tag, arch);
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(&sum)).map_err(|e| format!("{sum}: {e}"))?;
    provision::layout::sum_matches(&line, &tarball, &data)?;
    let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| format!("{sig}: {e}"))?;
    provision::layout::verify_obeya(key, &data, &signature, tag, &tarball)?;
    Ok(data)
}

/// The declaration of `tag` in `dir`, once it is signed with Obeya's `key`
/// as that tag's declaration.
fn checked_requires(dir: &Path, key: &str, tag: &str) -> Result<Vec<u8>, String> {
    let [requires, requires_sig] = provision::layout::obeya_requires(tag);
    let declared = std::fs::read(dir.join(&requires)).map_err(|e| format!("{requires}: {e}"))?;
    let signature = std::fs::read_to_string(dir.join(&requires_sig))
        .map_err(|e| format!("{requires_sig}: {e}"))?;
    provision::layout::verify_obeya(key, &declared, &signature, tag, &requires)?;
    Ok(declared)
}

/// The release of `tag` for `arch` in `dir`, both of its parts checked: the
/// tarball and the declaration ([`checked_tarball`], [`checked_requires`]).
fn checked(dir: &Path, key: &str, tag: &str, arch: &str) -> Result<Checked, String> {
    Ok(Checked {
        tarball: checked_tarball(dir, key, tag, arch)?,
        requires: checked_requires(dir, key, tag)?,
    })
}

/// The refusal of a release of `tag` whose files lack the declaration file
/// `file`: a setting, since the tag is the settings' choice (spec section
/// 11.4). Recognition is the release's own list of files, read as a value
/// ([`provision::github::release_files_if_any`]): the refusal does not wait
/// on a failed download whose sentence would have to be matched: a rewording
/// there must not turn this refusal from a setting into a failure (#2499).
fn undeclared(tag: &str, file: &str) -> Stop {
    Stop::Settings(format!(
        "industry.toml: {} tag {tag}: this release does not say which industry it \
         fits (the release {tag} has no {file}); set a tag of an Obeya release that \
         declares it (deploy/README.md, \"Obeya\")",
        settings::view::annex::section(settings::view::annex::NAME, Some("release")),
    ))
}

/// Who Obeya's releases are read as: a stranger when its repository is
/// public, so no App is needed, else industry's App, by the reader's rule
/// (a token that reads code over that one repository alone), as for
/// industry's own.
fn release_reach<R: Runner>(
    r: &R,
    o: &Obeya,
    tokens: &str,
) -> Result<provision::github::Reach, String> {
    if provision::github::is_public(r, provision::layout::OBEYA_REPO) {
        return Ok(provision::github::Reach::Anonymous);
    }
    let app = github_client::app::App::from(o.app_id()?, &settings::app_key(tokens)?)?;
    Ok(provision::github::Reach::App(app))
}

/// Every problem of the declaration `requires` against `served`, this
/// industry's table of the APIs it serves: each a setting, since the tag is
/// the settings' choice (spec section 11.4); nothing when the release fits.
fn fits_or_refuse(tag: &str, requires: &[u8], served: &[(&str, &str)]) -> Result<(), Stop> {
    fits::fits(requires, served).map_err(|problems| {
        Stop::Settings(
            problems
                .iter()
                .map(|p| {
                    format!(
                        "industry.toml: {} tag {tag} does not fit this industry: {p}",
                        settings::view::annex::section(
                            settings::view::annex::NAME,
                            Some("release")
                        ),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    })
}

/// The program of the release the settings name, `(rel, key)` with the key
/// read from its file, unpacked into a directory of its own from a tarball
/// that is signed with Obeya's key and has the hash its `.sha256` names,
/// once the release's signed declaration fits `served`, this industry's
/// table of the APIs it serves; a misfit is a setting, refused before
/// anything is unpacked. The release's own list of files is asked first, and
/// a release that carries no declaration is refused from it (#2499); the
/// declaration and its signature are then downloaded and checked first, and
/// the tarball only for a release that fits (#2500). The files are
/// downloaded only when they are not there, or not as checked; they are
/// checked on every run.
fn program<R: Runner>(
    r: &R,
    l: &Layout,
    o: &Obeya,
    tokens: &str,
    (rel, key): (&Release, &str),
    served: &[(&str, &str)],
    say: &mut impl FnMut(&str),
) -> Result<PathBuf, Stop> {
    let failed = |e: String| Stop::Failed(format!("Obeya {}: {e}", rel.tag));
    // The digest of the key is taken over its decoded bytes, asked before
    // anything of the release is kept: a file whose key line does not
    // decode to the 42 bytes of a minisign public key refuses the run here,
    // as the settings' read of it already does through `is_key`.
    let key_sha256 = vouch::key_sha256(key).map_err(failed)?;
    let machine = asked(r, "uname", &strings(&["-m"])).unwrap_or_default();
    let arch = provision::layout::arch(&machine).map_err(failed)?;
    let dir = releases(l).join(&rel.tag);
    // The kept vouched set goes before any check that can refuse, so a
    // re check this host refuses leaves no old set: the release is vouched
    // for by nothing on this host until it passes again.
    clear(&dir.join(vouch::VOUCHED)).map_err(failed)?;
    let tarball = provision::layout::obeya_tarball(&rel.tag, arch);
    let [requires, _] = provision::layout::obeya_requires(&rel.tag);
    let data = if let Ok(release) = checked(&dir, key, &rel.tag, arch) {
        say(&format!(
            "{tarball}: signed with Obeya's key, and the hash its .sha256 names"
        ));
        say(&format!("{requires}: signed with Obeya's key"));
        fits_or_refuse(&rel.tag, &release.requires, served)?;
        say(&format!("Obeya {} fits this industry", rel.tag));
        release.tarball
    } else {
        let reach = release_reach(r, o, tokens).map_err(failed)?;
        // What the release carries, asked as a value before anything of it
        // is downloaded or written: a release that carries no declaration is
        // refused there, not by the sentence a failed download would answer
        // with (#2499). With no published release at the tag there is no
        // list, and the download's own refusal of that is kept.
        let carried = provision::github::release_files_if_any(
            r,
            provision::layout::OBEYA_REPO,
            &rel.tag,
            &reach,
        )
        .map_err(failed)?;
        if let Some(carried) = &carried {
            for file in provision::layout::obeya_requires(&rel.tag) {
                if !carried.contains(&file) {
                    return Err(undeclared(&rel.tag, &file));
                }
            }
        }
        // A file left from a broken download, or one changed since, goes.
        clear(&dir).map_err(failed)?;
        make_private(&releases(l)).map_err(failed)?;
        make_private(&dir).map_err(failed)?;
        say(&format!("download Obeya {} for {arch}", rel.tag));
        // The declaration first: a release whose declaration does not fit is
        // a setting, refused with 78, and its tarball costs this host
        // nothing (#2500).
        provision::github::download_release(
            r,
            provision::layout::OBEYA_REPO,
            &rel.tag,
            &provision::layout::obeya_requires(&rel.tag),
            &dir,
            &reach,
        )
        .map_err(failed)?;
        let declared = checked_requires(&dir, key, &rel.tag).map_err(failed)?;
        say(&format!("{requires}: signed with Obeya's key"));
        fits_or_refuse(&rel.tag, &declared, served)?;
        say(&format!("Obeya {} fits this industry", rel.tag));
        // Only now the tarball, which a refused release never cost.
        provision::github::download_release(
            r,
            provision::layout::OBEYA_REPO,
            &rel.tag,
            &provision::layout::obeya_files(&rel.tag, arch),
            &dir,
            &reach,
        )
        .map_err(failed)?;
        let data = checked_tarball(&dir, key, &rel.tag, arch).map_err(failed)?;
        say(&format!(
            "{tarball}: signed with Obeya's key, and the hash its .sha256 names"
        ));
        data
    };
    // Unpacked again on every run, from the bytes just checked.
    let bin = dir.join("bin");
    clear(&bin).map_err(failed)?;
    say("unpack Obeya's program");
    let version = rel.tag.strip_prefix('v').unwrap_or(&rel.tag);
    let plugins =
        unpack(&data, &tarball, settings::view::annex::NAME, version, &bin).map_err(failed)?;
    as_checked(l, &bin, &data, &tarball).map_err(failed)?;
    // Every check has passed: what the signed package states is vouched
    // for, written beside the kept files of the release (#2527).
    let vouched = vouch::Vouched {
        annex: settings::view::annex::NAME.to_owned(),
        tag: rel.tag.to_owned(),
        key_sha256,
        plugins,
    };
    say(&format!("write {}", vouch::VOUCHED));
    vouch::write(&dir, &vouched).map_err(failed)?;
    Ok(bin)
}

/// The program [`unpack`] wrote in `bin`, right before root digests it and
/// installs it: only root can change it or a folder above it
/// ([`provision::layout::roots_alone`]), and its bytes are the program the
/// checked tarball `data`, named `name`, holds. So what is installed is
/// what the signature covers, and nobody else can put another program at
/// that path before the install reads it.
pub(crate) fn as_checked(l: &Layout, bin: &Path, data: &[u8], name: &str) -> Result<(), String> {
    let at = bin.join(PROGRAM);
    provision::layout::roots_alone(l, &at).map_err(|(path, why)| {
        format!(
            "{} {why}: root installs no program another user could change or move",
            path.display()
        )
    })?;
    let want = contents_in(data, name, &CAPS)?.program;
    let got = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    if got != want {
        return Err(format!(
            "{}: not the program {name} holds, as it was checked",
            at.display()
        ));
    }
    Ok(())
}

/// Obeya's program from its release tarball `data`, named `name`, written
/// to `bin`, a directory made here, private, that must not be there yet,
/// and the vouched entries of its plugin folders, checked and returned
/// before anything is written ([`contents_in`], [`vouch::checked`]).
/// The tarball must hold the program and, under `plugin/`, regular files
/// and directories only: no link of any kind, no device or fifo, no
/// absolute path, no `.` or `..` part, no backslash, no path held by two
/// entries, no entry but the program outside
/// `plugin/`, no more than [`PLUGIN_ENTRIES_MAX`] entries or
/// [`PLUGIN_BYTES_MAX`] bytes under it, and every folder there a plugin
/// folder with its manifest, its index and that index agreeing with its
/// files. The manifest of each plugin claims this `annex` at this release
/// `version` and carries one repository id and one commit for the whole
/// package. Nothing may follow the tar's end but zeros, in any gzip
/// member, and the program is at most [`PROGRAM_MAX`]. A refusal leaves
/// no `bin` and writes no `vouched.json`.
pub(crate) fn unpack(
    data: &[u8],
    name: &str,
    annex: &str,
    version: &str,
    bin: &Path,
) -> Result<Vec<vouch::VouchedPlugin>, String> {
    use std::os::unix::fs::DirBuilderExt;
    let contents = contents_in(data, name, &CAPS)?;
    let plugins = vouch::checked(name, &contents.files, &contents.dirs, annex, version)?;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(bin)
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let written = write_program(bin, &contents.program);
    if written.is_err() {
        let _ = std::fs::remove_dir_all(bin);
    }
    written.map(|()| plugins)
}

/// The largest program [`unpack`] takes. tehas-obeya is one static binary
/// of tens of MiB, so this leaves it room to grow; it is read whole before
/// anything is written, so a tarball that inflates without end must stop
/// short of filling memory.
const PROGRAM_MAX: u64 = 256 * 1024 * 1024;

/// The most entries [`unpack`] takes under `plugin/`: an annex's plugins
/// are a few dozen files, so this is ample room; a tarball that never
/// ends must stop here.
const PLUGIN_ENTRIES_MAX: u64 = 1024;

/// The most bytes, whole, [`unpack`] takes under `plugin/`: the `dist/`
/// and skill files of an annex's plugins, which its release workflow
/// builds: they are read into memory whole before anything is written.
const PLUGIN_BYTES_MAX: u64 = 64 * 1024 * 1024;

/// The three bounds [`contents_in`] reads a package under.
struct Caps {
    program: u64,
    entries: u64,
    bytes: u64,
}

/// The bounds of a real run, the ones [`unpack`] and [`as_checked`] read a
/// release under.
const CAPS: Caps = Caps {
    program: PROGRAM_MAX,
    entries: PLUGIN_ENTRIES_MAX,
    bytes: PLUGIN_BYTES_MAX,
};

/// What the tarball of a checked release holds: the program's bytes, and
/// the regular files and directories under `plugin/`, each path read from
/// the header as the tar itself would write it.
#[derive(Debug)]
struct Contents {
    program: Vec<u8>,
    files: Vec<vouch::EntryFile>,
    dirs: Vec<String>,
}

/// The contents of the tarball `data`, named `name`, [`unpack`]'s rules
/// checked for every entry under `caps`, nothing written. The path checked
/// is `path_bytes`, the one the tar crate itself would write to: a GNU long
/// name or a PAX `path` over the header's name. Besides the one regular
/// file named [`PROGRAM`] the tarball may hold only regular files and
/// directories under `plugin/`, and the caps on their count and bytes are
/// the ones `caps` gives.
fn contents_in(data: &[u8], name: &str, caps: &Caps) -> Result<Contents, String> {
    use std::io::Read;
    let unreadable = |e: std::io::Error| format!("{name} does not read as a tarball: {e}");
    // Every gzip member, so nothing can hide in a second one.
    let mut archive = tar::Archive::new(flate2::read::MultiGzDecoder::new(data));
    let mut program = None;
    let mut files: Vec<vouch::EntryFile> = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    // Paths held already, files and directories alike, each without its
    // trailing slash: no two entries may share one (the standard's "no two
    // the same"), so every later lookup of a plugin file is unambiguous.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut plugin_entries: u64 = 0;
    let mut plugin_bytes: u64 = 0;
    for entry in archive.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        let path = entry.path_bytes();
        let shown = String::from_utf8_lossy(&path).into_owned();
        let kind = entry.header().entry_type();
        if *path == *PROGRAM.as_bytes() {
            if program.is_some() {
                return Err(format!("{name} holds more than {PROGRAM}: {shown:?} too"));
            }
            if kind != tar::EntryType::Regular {
                return Err(format!(
                    "{name}: {shown:?} is {}, not a regular file",
                    kind_of(kind)
                ));
            }
            let too_big = || {
                format!(
                    "{name}: {PROGRAM} is more than the {} bytes a program may be",
                    caps.program
                )
            };
            if entry.size() > caps.program {
                return Err(too_big());
            }
            // Read past the size too, so a size that lies is caught.
            let mut bytes = Vec::new();
            (&mut entry)
                .take(caps.program + 1)
                .read_to_end(&mut bytes)
                .map_err(unreadable)?;
            if bytes.len() as u64 > caps.program {
                return Err(too_big());
            }
            program = Some(bytes);
            continue;
        }
        if path.starts_with(vouch::FOLDER.as_bytes()) {
            let text = String::from_utf8(path.to_vec())
                .map_err(|_| format!("{name}: {shown:?} is not a path plugin/ may hold"))?;
            plugin_entries += 1;
            if plugin_entries > caps.entries {
                return Err(format!(
                    "{name} holds more than {} entries under plugin/",
                    caps.entries
                ));
            }
            if kind != tar::EntryType::Regular && kind != tar::EntryType::Directory {
                return Err(format!(
                    "{name}: {shown:?} is {}, not a regular file or directory",
                    kind_of(kind)
                ));
            }
            let plain = text.strip_suffix('/').unwrap_or(&text);
            let mut components = plain.split('/');
            let ok = components.next() == Some("plugin")
                && components.all(|c| !c.is_empty() && c != "." && c != "..")
                && !text.contains('\\')
                && (kind == tar::EntryType::Directory || !text.ends_with('/'));
            if !ok {
                return Err(format!(
                    "{name}: {shown:?} is not a plain path under plugin/: an empty part, \
                     a . part, a .. part or a backslash is refused, and only a directory \
                     may end in /"
                ));
            }
            if !seen.insert(plain.to_owned()) {
                return Err(format!(
                    "{name} holds {shown:?} twice: under plugin/ no two entries may \
                     share a path, whether file or directory"
                ));
            }
            if kind == tar::EntryType::Directory {
                if entry.size() != 0 {
                    return Err(format!(
                        "{name}: {shown:?} is a directory that holds bytes: only a \
                         regular file holds data under plugin/, and the reader of a \
                         directory skips its bytes"
                    ));
                }
                dirs.push(format!("{plain}/"));
                continue;
            }
            let left = caps.bytes - plugin_bytes;
            let too_many = || format!("{name} holds more than {} bytes under plugin/", caps.bytes);
            if entry.size() > left {
                return Err(too_many());
            }
            let mut bytes = Vec::new();
            (&mut entry)
                .take(left + 1)
                .read_to_end(&mut bytes)
                .map_err(unreadable)?;
            if bytes.len() as u64 > left {
                return Err(too_many());
            }
            plugin_bytes += bytes.len() as u64;
            files.push(vouch::EntryFile { path: text, bytes });
            continue;
        }
        // Neither the program nor under plugin/.
        if kind != tar::EntryType::Regular {
            return Err(format!(
                "{name}: {shown:?} is {}, not a regular file",
                kind_of(kind)
            ));
        }
        return Err(format!(
            "{name} holds {shown:?}: besides {PROGRAM} it may hold only files under plugin/"
        ));
    }
    let program = program.ok_or_else(|| format!("{name} holds no {PROGRAM}"))?;
    // After the tar's end: zeros only, and not without end.
    let mut rest = archive.into_inner().take(PADDING_MAX + 1);
    let mut block = [0u8; 8192];
    let mut padding = 0u64;
    loop {
        let n = rest.read(&mut block).map_err(unreadable)?;
        if n == 0 {
            break;
        }
        if block[..n].iter().any(|b| *b != 0) {
            return Err(format!("{name} holds data after the end of its tar"));
        }
        padding += n as u64;
    }
    if padding > PADDING_MAX {
        return Err(format!(
            "{name} holds more than {PADDING_MAX} bytes of padding after the end of its tar"
        ));
    }
    Ok(Contents {
        program,
        files,
        dirs,
    })
}

/// The most bytes taken after the tar's end, all zeros: GNU tar pads an
/// archive with zeros to its record, 10 KiB by default, which a release
/// packed by tehas-obeya's `scripts/pack-release.sh` has.
const PADDING_MAX: u64 = 1024 * 1024;

/// What an entry that is not a regular file is, for a refusal.
fn kind_of(kind: tar::EntryType) -> String {
    match kind {
        tar::EntryType::Directory => "a directory".to_owned(),
        tar::EntryType::Symlink => "a symbolic link".to_owned(),
        tar::EntryType::Link => "a hard link".to_owned(),
        tar::EntryType::Char => "a character device".to_owned(),
        tar::EntryType::Block => "a block device".to_owned(),
        tar::EntryType::Fifo => "a fifo".to_owned(),
        other => format!("an entry of type {:?}", char::from(other.as_byte())),
    }
}

/// `bin/tehas-obeya`, 0755, by a rename from a file made new, which goes
/// again when the write fails.
fn write_program(bin: &Path, program: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let at = bin.join(PROGRAM);
    let new = bin.join(format!(".{PROGRAM}.new"));
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o755)
        .open(&new)
        .and_then(|mut f| f.write_all(program).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, &at));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", at.display())
    })
}

/// Nothing at `path`, whatever was there: a directory goes whole, and a
/// file or a symbolic link goes itself, never what it points at. A dangling
/// link is something too, which `exists` would not see.
fn clear(path: &Path) -> Result<(), String> {
    let gone = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    };
    gone.map_err(|e| format!("{}: {e}", path.display()))
}

/// `dir` and its parents, `dir` itself readable by its owner alone.
fn make_private(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// The files the container gets, in the order they are written.
fn puts(config: String, secrets: Vec<(String, String)>, key: &str) -> Vec<Put> {
    service::puts(&recipe(), config, secrets, key, obeya_units())
}

/// The digest of everything [`steps`] writes: the files and the program.
pub fn digest(c: &ObeyaMachine<'_>) -> Result<String, String> {
    service::digest(&recipe(), &c.puts, c.bin)
}

/// Obeya's container up to date: its files, its program, its unit started
/// under its sandbox, and Caddy's names.
#[allow(clippy::too_many_arguments)]
fn bring_up<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    o: &Obeya,
    address: Ipv4Addr,
    files: Vec<Put>,
    bin: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    service::bring_up(
        &recipe(),
        r,
        l,
        s,
        &o.image,
        address,
        o.section.listen.port(),
        files,
        bin,
        say,
    )
}

/// The factories the running workshop serves Obeya for, asked in its
/// container on its own port as the landing site, with Obeya's key on curl's
/// standard input. The workshop reads them when it starts, so a factory
/// turned on since is not among them until it restarts.
fn ask_served<R: Runner>(
    r: &R,
    o: &Obeya,
    key: &str,
) -> Result<std::collections::BTreeSet<String>, String> {
    let w = o.workshop.as_ref().ok_or("no [workshop]")?;
    let landing = w.url.as_deref().ok_or("no [workshop] url")?;
    service::ask_served(&recipe(), r, landing, w.port, key)
}

/// What [`create`] is given of this industry: both go into Obeya's
/// `config.json` ([`config_json`]), and the release the settings name must
/// fit `served_apis` by its signed declaration, or the command stops as a
/// setting (tehas-industry#2105). Industry names no Obeya release.
#[derive(Clone, Copy, Debug)]
pub struct Pair<'a> {
    /// The release industry runs, the binary's version.
    pub industry_version: &'a str,
    /// The APIs this industry serves, `(api, "major.minor")`
    /// (`industry::SERVED_APIS`): the release's declaration must fit them.
    pub served_apis: &'a [(&'a str, &'a str)],
}

/// What `industry settings check` and `annex apply obeya` say of
/// `[annex.obeya.plant] memory = "vipune"`: no Obeya release builds the
/// vipune memory yet, and each stops at start with it, so it is refused up
/// front until an Obeya that builds it (tehas-app/tehas-annex-obeya#571,
/// tehas-industry#2479). None for any other memory, or with no
/// `[annex.obeya]`.
pub fn memory_refused(s: &Settings) -> Option<String> {
    let o = Obeya::of(s)?;
    (o.section.memory == settings::view::Memory::Vipune).then(|| {
        format!(
            "industry.toml: {} memory \"vipune\" is refused: no Obeya release starts with \
             it yet, and vipune waits on an Obeya that builds it \
             (tehas-app/tehas-annex-obeya#571); set memory = \"local\" or leave it out",
            settings::view::annex::section(settings::view::annex::NAME, Some("plant")),
        )
    })
}

/// Make Obeya's container or bring it up to date. `loaded` holds the
/// settings, loaded as root loads them ([`provision::layout::load_settings`]), and
/// the release key is read from the tree they were read from, root's copy;
/// `secrets` is industry's secrets (the shared layer with
/// millwright's over it). No factory is touched: the Obeya item reaches each
/// dashboard through the host bridge, which the workshop answers.
/// `pair` carries industry's version and the table of the APIs it serves
/// ([`Pair`]).
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    loaded: &Loaded,
    secrets: &Path,
    pair: Pair<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let (s, repo) = (&loaded.settings, loaded.checkout());
    if let Some(refused) = memory_refused(s) {
        return Err(Stop::Settings(refused));
    }
    // `s` itself only for Caddy's names, which every container writes.
    let obeya = Obeya::of(s);
    // Everything the settings, the secrets and the release key can refuse,
    // before any machine and any download.
    let container = match &obeya {
        Some(o) if !o.factories.is_empty() => {
            let config = config_json(o, pair)?;
            let answers = provision::layout::load(l).map_err(Stop::Settings)?;
            if let Some(suffix) = answers.and_then(|a| a.names) {
                let problems = names_problems(o, &suffix);
                if !problems.is_empty() {
                    return Err(Stop::Settings(problems.join("\n")));
                }
            }
            let (rel, release_key) = release_key(o, loaded.dir())?;
            let tokens =
                create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
            let (secret_files, key) = service_secrets(&tokens)?;
            let bridge = o.bridge().map_err(Stop::Settings)?;
            let bin = program(r, l, o, &tokens, (rel, &release_key), pair.served_apis, say)?;
            Some((
                o,
                obeya_address(bridge),
                puts(config, secret_files, &key),
                bin,
                key,
            ))
        }
        _ => None,
    };

    let mut problems = Vec::new();
    match container {
        Some((o, address, files, bin, key)) => {
            bring_up(r, l, s, o, address, files, &bin, say)?;
            // The workshop puts Obeya in the menu only of a factory it serves
            // Obeya for, which it reads when it starts.
            match ask_served(r, o, &key) {
                Ok(served) => problems.extend(
                    o.factories
                        .iter()
                        .filter(|name| !served.contains(*name))
                        .map(|name| {
                            format!(
                                "the workshop does not serve Obeya for {name} yet: restart \
                                 the workshop, then run this again"
                            )
                        }),
                ),
                Err(e) => problems.push(format!(
                    "the workshop could not be asked which factories it serves Obeya \
                     for ({e}), so whether Obeya is in their menus is not known"
                )),
            }
        }
        // A container that is not there, or not running, is off already: its
        // unit cannot run, and the next run that turns Obeya on starts it and
        // applies again, as the digest is then asked with the unit's state.
        None => {
            let runs = machine::root(&["true"]).map_err(Stop::Failed)?;
            if machine::holds(r, Service::Obeya, &runs) {
                say("Obeya is on for no factory");
                let off = service::off_steps(&recipe()).map_err(Stop::Failed)?;
                if let Err(e) = create::run_steps(r, &off, say) {
                    problems.push(e);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Failed(problems.join("; ")))
    }
}

const OBEYA: [(&str, &str); 2] = [
    (
        "tehas-obeya.service",
        include_str!("../../../deploy/obeya/tehas-obeya.service"),
    ),
    (
        "tehas-obeya.service.d/zzzz-sandbox.conf",
        include_str!("../../../deploy/obeya/zzzz-sandbox.conf"),
    ),
];

/// The units inside Obeya's container, from `deploy/obeya/`, as (file name
/// under `/etc/systemd/system`, contents).
pub fn obeya_units() -> Vec<(String, String)> {
    let r = recipe();
    OBEYA
        .iter()
        .map(|(name, text)| ((*name).to_owned(), service::fill(&r, text)))
        .collect()
}

#[cfg(test)]
mod unpack_tests;
