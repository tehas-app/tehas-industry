//! `industry annex apply <name>` (epic #2155 item 3, docs/specs/
//! 2026-12-01-ui-layer.md section 7.1): one recipe for every annex of the
//! registry, read from the entry it holds (#2527 A2). The service container
//! recipe ([`crate::service`]) with the entry's names, its paths and its
//! words: an annex is released from its own repository, so its program comes from the release
//! `[annex.<name>.release]` pins, checked against the public key that names,
//! not from industry's tarball. The registry holds every annex's release
//! words, and the recipe reads every word of them from the entry: only the
//! plant's arms name the service. A second annex of the same dress needs its
//! entry in `settings::view::annex` and its plant's settings arm, not a
//! second recipe: the host's port names its container by the entry.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings, the secrets and the release key. Then:
//!
//! 1. With the annex on for any factory: the release the settings name,
//!    downloaded once into a folder of root's alone and checked on every
//!    run against its `.sha256` and the annex's key, its signed declaration of
//!    the APIs it needs fitting the ones industry serves (a misfit is a
//!    setting, refused before anything is unpacked, and its declaration is
//!    downloaded and checked before its tarball is asked for at all; a
//!    release that carries no declaration is refused from the list of files
//!    the release carries, by that value and not by a failed download), and
//!    its program unpacked from it, the package holding only the program
//!    and files under `plugin/`, and in the standard's form what [`form`]
//!    names at its top ([`unpack`]), the plugin folders checked
//!    and vouched for ([`vouch`]) as `vouched.json` beside the kept release
//!    (#2527), its view copy beside it (the set, the tag it was vouched at
//!    among it, and the `plugin/` files, #2528), and the program seen to be root's alone and those
//!    bytes right before it is installed ([`as_checked`]); [`container_steps`], the container at
//!    its fixed address on the bridge, which Caddy lets reach the workshop's
//!    `/annex/<name>/*` and nothing else; then [`steps`] and [`start_steps`] unless
//!    the container says it has applied exactly them (a digest); Caddy's
//!    names (also for an annex that does not answer in the time the run waits,
//!    while the process the run started still runs under its sandbox: it gets
//!    its names and its view, is not recorded as applied, and the run ends 1);
//!    then the view copy pushed into the workshop's container, read
//!    only, beside the one there and swapped in, and the workshop's
//!    settings clone pulled, then the tag it pins read in the container:
//!    the workshop reads the pin from the clone at serve time, so a clone
//!    that pins this run's tag has the new copy served at once with no
//!    restart, and a clone that pins another is named ("the workshop's
//!    settings clone pins <x>, not <tag>: its view site serves nothing
//!    until it pins <tag>") and the run ends 1, as a pull that fails is
//!    named. With the annex on for no
//!    factory, the view copy is taken out of the workshop's container and
//!    a container that is there is turned off.
//! 2. The workshop is asked which factories it serves the annex for. One it
//!    does not serve yet is named, so the workshop is restarted.
//!
//! The vouched set belongs to the release the settings pin alone: what a
//! run clears of the kept sets is said at [`clear_kept`], so a tag the
//! settings no longer name keeps none (#2527 A2). The view copy in the
//! workshop's container goes in the same clear, before the settings load
//! ([`clear_view`]), whether the workshop runs or is stopped, so a refused
//! run leaves no copy of a release it did not vouch for served; when that
//! clear itself fails the run stops and says so, and the workshop serves
//! the old copy only while its set names the tag the settings pin (#2528).
//!
//! Every secret reaches the container on a command's standard input, never
//! on its command line (AGENTS.md rule 5).

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use settings::Settings;
use settings::view::annex::{self, Release, Spec};

use self::form::{Form, Tarball};
use crate::annex_key;
use crate::gone;
use crate::machine;
use crate::obeya;
use crate::service::{self, Recipe};
use crate::whose;
use crate::workshop::{
    Put, Stop, annex_view_clear_steps, annex_view_paths, annex_view_pull_steps, annex_view_steps,
    asked, clone_pin, settings_in_clone, strings,
};
use provision::create::{Runner, Step, run_steps};
use provision::layout::{Layout, Loaded};

pub use crate::service::ANSWER_RETRIES;

mod fits;
mod form;
mod vouch;
pub use vouch::{KeptPlugin, kept_plugins, listed_refused};

#[cfg(test)]
mod clear_tests;
#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod recorded_tests;
#[cfg(test)]
mod unpack_tests;

/// The packages every plant industry runs gets, and the probe that says
/// they are there: an annex's program reads the trusted roots to reach its
/// own releases.
const PACKAGES: [&str; 1] = ["ca-certificates"];
const HAS_ROOTS: &str = "test -s /etc/ssl/certs/ca-certificates.crt";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct Machine<'a> {
    pub image: &'a str,
    /// The directory that holds the program.
    pub bin: &'a Path,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
}

/// What [`create`] is given of this industry: both go into the plant's own
/// config, and the release the settings name must fit `served_apis` by its
/// signed declaration, or the command stops as a setting
/// (tehas-industry#2105). Industry names no annex release. The names of
/// the settings' `[[plugin]]` list come with them: the trust guard reads
/// them against the plugins the release embeds (#2527 A3).
#[derive(Clone, Copy, Debug)]
pub struct Pair<'a> {
    /// The release industry runs, the binary's version.
    pub industry_version: &'a str,
    /// The APIs this industry serves, `(api, "major.minor")`
    /// (`industry::SERVED_APIS`): the release's declaration must fit them.
    pub served_apis: &'a [(&'a str, &'a str)],
    /// The names of industry.toml's `[[plugin]]` entries, in the file's
    /// order: an embedded plugin has no entry of its own, so a release
    /// whose package embeds one of these is refused with 78, the one
    /// sentence of [`vouch::listed_refused`] for each, once its set is
    /// vouched for and before that set is written or any machine is
    /// touched (#2527 A3, the trust guard).
    pub plugin_list: &'a [String],
    /// How often the wait for the annex's answer asks again
    /// ([`ANSWER_RETRIES`]); a test of a slow start gives fewer.
    pub answer_retries: u16,
}

/// The recipe the annex `spec` is applied by: the shared container recipe
/// with the entry's names, its paths, its step names and its words, and the
/// annex's own name at the workshop's door (#2261, #2527 A2). The host's port
/// says which container is the entry's. Refused when it names none, as the
/// off steps and the bring up of a recipe act on that container: an entry
/// never resolves to the workshop's, nor to a machine that is guessed.
pub(crate) fn recipe(spec: &Spec) -> Result<Recipe<'static>, String> {
    let service = provision::Service::annex(spec).ok_or_else(|| {
        format!(
            "annex {:?} is registered, but the host's port names no service container for it",
            spec.name
        )
    })?;
    Ok(Recipe {
        service,
        guide: spec.guide,
        user: spec.user,
        state: spec.state,
        state_mode: spec.state_mode,
        settings_dir: spec.settings_dir,
        config: spec.config,
        secrets: spec.secrets,
        key_file: spec.key_file,
        key_env: spec.key_env,
        millwrights_gateway: spec.plant == annex::Plant::Obeya,
        key_words: spec.key_words,
        program: spec.program,
        // The name its unit starts, `tehas-<name>`, whatever the release
        // calls the program: one it calls `systemctl` must not take the place
        // of what the steps run in the container.
        installed: spec.unit.strip_suffix(".service").unwrap_or(spec.unit),
        unit: spec.unit,
        drop_ins: spec.drop_ins,
        status_sh: spec.status_sh,
        packages: &PACKAGES,
        has_packages: HAS_ROOTS,
        install_words: spec.install_words,
        user_words: spec.user_words,
        enable_words: spec.enable_words,
        restart_words: spec.restart_words,
        answer_words: spec.answer_words,
        turn_off_words: spec.turn_off_words,
        container_words: spec.container_words,
        no_sandbox_words: spec.no_sandbox_words,
        applied_words: spec.applied_words,
        served_route: spec.served_route,
        header: annex::ANNEX_KEY_HEADER,
        names_itself: Some(spec.name),
        workshop_calls_words: spec.workshop_calls_words,
        workshop_needed_words: spec.workshop_needed_words,
    })
}

/// The container, its trusted roots, its user and its directories: no shell
/// for its user, and no setuid file left.
pub fn container_steps(spec: &Spec, image: &str, address: Ipv4Addr) -> Result<Vec<Step>, String> {
    service::container_steps(&recipe(spec)?, image, address)
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub fn steps(spec: &Spec, c: &Machine<'_>) -> Result<Vec<Step>, String> {
    service::steps(&recipe(spec)?, c.bin, &c.puts)
}

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub fn start_steps(
    spec: &Spec,
    c: &Machine<'_>,
    address: Ipv4Addr,
    port: u16,
) -> Result<Vec<Step>, String> {
    service::start_steps(&recipe(spec)?, &c.puts, address, port, ANSWER_RETRIES).map(Vec::from)
}

/// An annex's container's units: the table its own module holds, each file
/// filled with the paths the entry gives. The unit files are the annex's
/// (`deploy/`), and only the paths come from the registry (#2527 A2).
pub(crate) fn units(spec: &Spec, table: &[(&str, &str)]) -> Result<Vec<(String, String)>, String> {
    let r = recipe(spec)?;
    Ok(table
        .iter()
        .map(|(name, text)| ((*name).to_owned(), service::fill(&r, text)))
        .collect())
}

/// What an annex's plant reads of the settings, and what its container gets:
/// the plant's half of the apply, read whole before anything is run
/// (#2527 A2). Its config and its units are the annex's own sentences,
/// written by the annex's module; the recipe reads the rest and names none.
struct Plant {
    /// The factories the annex is on for, by name.
    factories: Vec<String>,
    /// `[backend] image`, the Incus image its container starts from.
    image: String,
    /// Where the plant listens in the container.
    listen: SocketAddr,
    /// Its fixed address on the factories' bridge.
    address: Ipv4Addr,
    /// `[workshop] url`, the landing site the plant signs people in
    /// through, and the port the workshop listens on in its container.
    landing: Option<String>,
    port: u16,
    /// `[annex.<name>] url`: the origin people reach the plant at, which
    /// Caddy's names are checked against.
    url: String,
    /// What the plant reads as its own config.
    config: String,
    /// The units inside the container, as (name under
    /// `/etc/systemd/system`, contents).
    units: Vec<(String, String)>,
}

/// The plant's settings and files, read by the annex's own checker, or None
/// when the annex is registered but on for no factory: the registry entry
/// alone says whether an annex is known, and `[workshop] annexes` who has it
/// on. The word the entry carries says whose plant this is; this arm and
/// the one of `plant_refused` are where the recipe names the service
/// (#2527 A2).
fn plant(s: &Settings, spec: &Spec, pair: Pair<'_>) -> Result<Option<Plant>, Stop> {
    let url = match annex::registered(s, spec.name) {
        Some(a) => a.url.clone(),
        None => return Ok(None),
    };
    // Each plant says where it stands on the bridge: the fixed address is
    // the plant's own fact, read in its arm, not one the recipe holds for
    // every entry of the registry (#2527 A2, issue 2155 item 3).
    let (factories, image, listen, landing, port, config, units, address) = match spec.plant {
        annex::Plant::Obeya => {
            let Some(o) = settings::view::Obeya::of(s) else {
                return Ok(None);
            };
            if o.factories.is_empty() {
                return Ok(None);
            }
            let w = o.workshop.as_ref().ok_or_else(|| {
                Stop::Settings(format!(
                    "industry.toml: {} needs a [workshop]: the workshop holds the sign-ins it uses",
                    annex::section(spec.name, None)
                ))
            })?;
            let config = obeya::config_json(&o, pair)?;
            let units = obeya::obeya_units().map_err(Stop::Failed)?;
            let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?.0;
            (
                o.factories,
                o.image,
                o.section.listen,
                w.url.clone(),
                w.port,
                config,
                units,
                settings::bridge::obeya_address(bridge),
            )
        }
        annex::Plant::Own => {
            return Err(Stop::Settings(not_run(spec).unwrap_or_default()));
        }
    };
    Ok(Some(Plant {
        factories,
        image,
        listen,
        address,
        landing,
        port,
        url,
        config,
        units,
    }))
}

/// What `industry settings check` and `annex apply` refuse of a plant's own
/// settings, by the word the entry carries: Obeya's refuses the memory no
/// release of it builds yet (tehas-app/tehas-annex-obeya#571, #2479). None
/// for an annex with nothing to refuse.
fn plant_refused(s: &Settings, spec: &Spec) -> Option<String> {
    match spec.plant {
        annex::Plant::Obeya => obeya::memory_refused(s),
        annex::Plant::Own => annex::registered(s, spec.name).and_then(|_| not_run(spec)),
    }
}

/// The sentence for an annex the settings register and industry cannot run
/// yet: its container's address, its routes at the workshop's door and its
/// key are still Obeya's alone (tehas-app/tehas-industry#3182). None for one
/// it runs. `annex apply` asks this of every annex of a run before it
/// touches the first (#3223).
pub fn not_run(spec: &Spec) -> Option<String> {
    (spec.plant == annex::Plant::Own).then(|| {
        format!(
            "industry.toml: {} is registered, but this industry runs no annex but {} yet \
         (tehas-app/tehas-industry#3182); take the entry out",
            annex::section(spec.name, None),
            annex::NAME
        )
    })
}

/// What the settings hold of any annex that `annex apply` would refuse, for
/// `industry settings check`.
pub fn refused(s: &Settings) -> Vec<String> {
    s.registry
        .iter()
        .filter_map(|spec| plant_refused(s, spec))
        .collect()
}

/// The release `[annex.<name>.release]` pins, and the public key its file
/// holds, read from the tree of the settings `repo`, root's copy of them,
/// and checked to be a key.
fn release_key<'a>(
    s: &'a Settings,
    spec: &Spec,
    repo: &Path,
) -> Result<(&'a Release, String), Stop> {
    let r = annex::registered(s, spec.name)
        .and_then(|a| a.release.as_ref())
        .ok_or_else(|| {
            Stop::Settings(format!(
                "industry.toml: {} is needed for annex apply {}: the tag of {} \
                 to run and the file of its public key (deploy/README.md, {:?})",
                annex::section(spec.name, Some("release")),
                spec.name,
                spec.program,
                spec.guide
            ))
        })?;
    let path = repo.join(&r.key);
    let key = std::fs::read_to_string(&path)
        .map_err(|e| Stop::Settings(format!("{}: {e}", path.display())))?;
    if !provision::layout::is_key(&key) {
        return Err(Stop::Settings(format!(
            "{}: not a minisign public key; it is the public half of the key {}'s \
             releases are signed with",
            path.display(),
            spec.guide
        )));
    }
    Ok((r, key))
}

/// Where the releases of `spec`'s annex are kept on the host, a directory
/// per tag: a folder of root's alone, outside the industry user's home, as
/// root installs the program it unpacks there.
pub fn releases(l: &Layout, spec: &Spec) -> PathBuf {
    l.annex_releases(spec.name)
}

/// A release of `tag` in `dir`, checked: the tarball for `arch` and the
/// declaration of what the release needs of industry.
struct Checked {
    /// The tarball's bytes, which are what is unpacked, so what is unpacked
    /// is what was checked.
    tarball: Vec<u8>,
    /// The declaration's bytes, the release's `-<tag>-requires.json`.
    requires: Vec<u8>,
}

/// The tarball of `tag` for `arch` in `dir`, once its checks hold on their
/// own: its SHA-256 is the one its `.sha256` names, and it is signed with
/// the annex's `key` as the tarball of that tag, each signature naming its
/// own file of that tag.
fn checked_tarball(form: Form<'_>, dir: &Path, key: &str, arch: &str) -> Result<Vec<u8>, String> {
    let [tarball, sum, sig] = form.files(arch);
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(&sum)).map_err(|e| format!("{sum}: {e}"))?;
    provision::layout::sum_matches(&line, &tarball, &data)?;
    let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| format!("{sig}: {e}"))?;
    provision::layout::verify_signed(key, &data, &signature, form.named, form.tag, &tarball)?;
    Ok(data)
}

/// The declaration of `tag` in `dir`, once it is signed with the annex's
/// `key` as that tag's declaration.
fn checked_requires(form: Form<'_>, dir: &Path, key: &str) -> Result<Vec<u8>, String> {
    let [requires, requires_sig] = form.requires();
    let declared = std::fs::read(dir.join(&requires)).map_err(|e| format!("{requires}: {e}"))?;
    let signature = std::fs::read_to_string(dir.join(&requires_sig))
        .map_err(|e| format!("{requires_sig}: {e}"))?;
    provision::layout::verify_signed(key, &declared, &signature, form.named, form.tag, &requires)?;
    Ok(declared)
}

/// The release of `tag` for `arch` in `dir`, both of its parts checked: the
/// tarball and the declaration ([`checked_tarball`], [`checked_requires`]).
fn checked(form: Form<'_>, dir: &Path, key: &str, arch: &str) -> Result<Checked, String> {
    Ok(Checked {
        tarball: checked_tarball(form, dir, key, arch)?,
        requires: checked_requires(form, dir, key)?,
    })
}

/// The refusal of a release that carries no declaration: a setting of the
/// pinned tag, said by the value of the list and not by a failed download
/// (#2499).
fn undeclared(spec: &Spec, tag: &str, file: &str) -> Stop {
    Stop::Settings(format!(
        "industry.toml: {} tag {tag}: this release does not say which industry it \
         fits (the release {tag} has no {file}); set a tag of {} that \
         declares it (deploy/README.md, {:?})",
        annex::section(spec.name, Some("release")),
        spec.release_words,
        spec.guide,
    ))
}

/// Every problem of the declaration `requires` against `served`, this
/// industry's table of the APIs it serves: each a setting, since the tag is
/// the settings' choice (spec section 11.4); nothing when the release fits.
fn fits_or_refuse(
    spec: &Spec,
    tag: &str,
    requires: &[u8],
    served: &[(&str, &str)],
) -> Result<(), Stop> {
    fits::fits(requires, served).map_err(|problems| {
        Stop::Settings(
            problems
                .iter()
                .map(|p| {
                    format!(
                        "industry.toml: {} tag {tag} does not fit this industry: {p}",
                        annex::section(spec.name, Some("release")),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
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

/// `dir` stands and is root's alone: the kept releases of an annex hold
/// what was downloaded before any check passed, so nobody else may read
/// them while they are.
fn make_private(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// Every kept vouched set goes, and the view copy kept beside it with
/// what a broken write left of one ([`VIEW`], [`VIEW_NEW`], #2528): the
/// pinned tag's, because this run has not
/// vouched for it yet, and every other tag's because the settings name that
/// tag no more (#2527 A2). Industry vouches for the release the settings pin
/// and for nothing else, so the set of the tag now kept is the only one this
/// host holds, and the steps that read it (#2527 A3 and A4) read that one.
///
/// It runs in two places, each before every check that can refuse what
/// follows. Industry's `annex apply` calls it for every annex of the run,
/// before the settings are loaded: a run the load refuses (78) keeps no
/// set, and an annex the loop refuses earlier leaves the later ones none
/// either. [`create`] calls it at its very top besides, so a run refused
/// inside an apply keeps none either: the plant's own refusal, the recipe,
/// the plant's settings and its bridge address, the names, the release key
/// read and its check of it, the tokens, the service secrets, the key
/// decode and the architecture of this host among them. A refusal at the
/// settings load or after it leaves no kept set the clear could remove
/// standing, pinned tag or old tag; a refusal of the arguments or the
/// credentials comes before the clear and changes nothing. A tag the
/// settings moved away from keeps none an earlier run left.
///
/// The kept folders are root's alone and this runs as root, so a folder
/// that cannot be read is a failure, not a set to ignore: only a missing
/// releases folder is nothing kept. A link is refused at either level, so
/// nothing outside the kept folders is deleted through a link an
/// unprivileged hand left there. An entry of the releases folder that is a
/// plain file is no kept release folder: it holds no set, and it is
/// skipped, not refused (a stray download stops no run, #2527 A2).
///
/// The walk goes over the whole releases folder before it refuses: the
/// first entry that is a link or cannot be read is remembered, the real
/// folders reach the clear whatever side of it `read_dir` listed them on,
/// and the remembered refusal ends the run after the walk. So a run the
/// clear itself refuses keeps no real set the clear could remove (#2527 A2).
pub fn clear_kept(l: &Layout, spec: &Spec) -> Result<(), String> {
    let dir = releases(l, spec);
    // The folder itself, then every per-tag entry: a link is never
    // followed, since deleting `<entry>/{VOUCHED}` would reach through one
    // as root (#2527 A2). Some(true): a folder whose set may stand;
    // Some(false): a plain file, which is no kept release and holds no
    // set; None: nothing there.
    let kept_folder = |at: &Path, what: &str| -> Result<Option<bool>, String> {
        match std::fs::symlink_metadata(at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", at.display())),
            Ok(m) if m.file_type().is_symlink() => Err(format!(
                "{}: a link where {what} should be a folder of root's alone: the kept \
                 sets are never cleared through a link",
                at.display()
            )),
            Ok(m) => Ok(Some(m.is_dir())),
        }
    };
    if kept_folder(&dir, "the releases folder")?.is_none() {
        return Ok(()); // nothing kept yet: nothing to clear
    }
    // The first refusal of the walk is kept to the end: the walk itself
    // goes on, so no real set stands behind a refused entry while the
    // run is refused anyway (#2527 A2).
    let mut refused: Option<String> = None;
    let mut remember = |why: String| {
        if refused.is_none() {
            refused = Some(why);
        }
    };
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let at = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                remember(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        match kept_folder(&at, "a kept release") {
            Ok(Some(true)) => {
                // The view copy is the set's too, and goes with it (#2528).
                for kept in [vouch::VOUCHED, VIEW, VIEW_NEW] {
                    if let Err(e) = clear(&at.join(kept)) {
                        remember(e);
                    }
                }
            }
            // A plain file, or gone between the listing and this look:
            // nothing kept there.
            Ok(_) => {}
            Err(e) => remember(e),
        }
    }
    match refused {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Annex `spec`'s view copy taken out of the workshop's container with
/// its set (#2528), which `industry annex apply` runs beside
/// [`clear_kept`], before the settings load: a run refused anywhere after
/// it leaves no copy of a release it did not vouch for served (when this
/// clear itself fails, the run stops and the old copy stays, served only
/// while its set names the pinned tag), and a run
/// that ends well pushes the new copy back after the vouch. The clear
/// goes by the container's state, never by a probe run in it: a running
/// container's copy is removed in it, a stopped one's through the file
/// interface, as its disk keeps the copy for when it starts again. Only a
/// container that is not there at all has nothing to clear. A state that
/// does not read, or a removal that fails, refuses with its reason.
pub fn clear_view<R: Runner>(r: &R, spec: &Spec, say: &mut impl FnMut(&str)) -> Result<(), String> {
    use provision::{MachineState as _, Machines as _};
    let on = provision::Target::Service(provision::Service::Workshop);
    let refused = |e: provision::Fault| {
        format!(
            "{}'s view copy may still be in the workshop's container, which this run \
             cannot take away: {e}",
            spec.guide
        )
    };
    let presence = r.machines().state(&on).map_err(|e| {
        format!(
            "cannot tell whether the workshop's container is there, so {}'s view copy \
             may still be in it: {e}",
            spec.guide
        )
    })?;
    match presence {
        provision::Presence::Missing => {
            say(&format!(
                "there is no workshop container, so no view copy of {} is there to clear",
                spec.guide
            ));
            Ok(())
        }
        provision::Presence::Running => run_steps(r, &annex_view_clear_steps(spec.name)?, say),
        provision::Presence::Stopped => {
            say(&format!(
                "take {}'s view copy out of the stopped workshop's container",
                spec.guide
            ));
            for path in annex_view_paths(spec.name) {
                let at = provision::GuestPath::new(&path).map_err(|e| e.to_string())?;
                r.machines().remove(&on, &at).map_err(refused)?;
            }
            Ok(())
        }
    }
}

/// The program of the release the settings name, `(rel, key)` with the key
/// read from its file, unpacked into a directory of its own from a tarball
/// that is signed with the annex's key and has the hash its `.sha256` names,
/// once the release's signed declaration fits `served`, this industry's
/// table of the APIs it serves; a misfit is a setting, refused before
/// anything is unpacked. A release already on disk that checks and fits
/// keeps working; one that is not is downloaded through the asking: as a
/// stranger where its repository is shown, else through the child that
/// holds the one files token minted for that repository alone.
fn program<R: Runner>(
    r: &R,
    l: &Layout,
    spec: &Spec,
    (rel, key): (&Release, &str),
    pair: Pair<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(PathBuf, PathBuf), Stop> {
    let served = pair.served_apis;
    let failed = |e: String| Stop::Failed(format!("{} {}: {e}", spec.guide, rel.tag));
    // The claim of an embedded plugin and the release the vouched set
    // passes on are the tag's `<major>.<minor>`, never the tag and never
    // three parts (tehas-pm7 rulings of 2026-12-09). A tag of another
    // shape is the settings' choice gone wrong, refused as one with 78
    // before anything of the release is read; the settings' load refuses
    // it too, and this is the last look (#2527).
    let release = vouch::annex_release(&rel.tag).map_err(|why| {
        Stop::Settings(format!(
            "industry.toml: {} tag {why}: set a tag of {} that is a release \
             tag (deploy/README.md, {:?})",
            annex::section(spec.name, Some("release")),
            spec.release_words,
            spec.guide,
        ))
    })?;
    // The kept vouched sets went at the top of [`create`], before any
    // check that can refuse the run (#2527 A2).
    // The digest of the key is taken over its decoded bytes, asked before
    // anything of the release is kept: a file whose key line does not
    // decode to the 42 bytes of a minisign public key refuses the run here,
    // as the settings' read of it already does through `is_key`.
    let key_sha256 = vouch::key_sha256(key).map_err(failed)?;
    let machine = asked(r, "uname", &strings(&["-m"])).unwrap_or_default();
    let arch = provision::layout::arch(&machine).map_err(failed)?;
    let dir = releases(l, spec).join(&rel.tag);
    let kept = Form::found(spec, &rel.tag, |f| dir.join(f).exists());
    let (form, data) = if let Ok(release) = checked(kept, &dir, key, arch) {
        let ([tarball, ..], [requires, _]) = (kept.files(arch), kept.requires());
        say(&format!(
            "{tarball}: signed with {}, and the hash its .sha256 names",
            spec.key_words
        ));
        say(&format!("{requires}: signed with {}", spec.key_words));
        fits_or_refuse(spec, &rel.tag, &release.requires, served)?;
        say(&format!("{} {} fits this industry", spec.guide, rel.tag));
        (kept, release.tarball)
    } else {
        // The asking of the runner makes the eye, at the same seam the
        // release fetch takes: a stranger's where the repository is shown,
        // else the child that holds the one files token minted for this
        // repository alone; every read below is made as the eye that
        // answered, and a refusal of either ends the run here.
        let (site, shown) = r.release_site(spec.repo).map_err(|e| failed(e.into()))?;
        let by = provision::releases::files_actor(shown);
        // What the release carries, asked as a value before anything of it
        // is downloaded or written: a release that carries no declaration is
        // refused there, not by the sentence a failed download would answer
        // with (#2499). With no published release at the tag there is no
        // list, and the download's own refusal of that is kept.
        let carried =
            provision::releases::release_files_if_any_as(&site, by.clone(), spec.repo, &rel.tag)
                .map_err(|e| failed(e.into()))?;
        let listed = |f: &str| carried.iter().flatten().any(|c| c == f);
        let form = Form::found(spec, &rel.tag, listed);
        let ([tarball, ..], [requires, _]) = (form.files(arch), form.requires());
        if let Some(carried) = &carried {
            for file in form.requires() {
                if !carried.contains(&file) {
                    return Err(undeclared(spec, &rel.tag, &file));
                }
            }
        }
        // A file left from a broken download, or one changed since, goes.
        clear(&dir).map_err(failed)?;
        make_private(&releases(l, spec)).map_err(failed)?;
        make_private(&dir).map_err(failed)?;
        say(&format!("download {} {} for {arch}", spec.guide, rel.tag));
        // The declaration first: a release whose declaration does not fit is
        // a setting, refused with 78, and its tarball costs this host
        // nothing (#2500).
        provision::releases::download_release_as(
            &site,
            by.clone(),
            spec.repo,
            &rel.tag,
            &form.requires(),
            &dir,
        )
        .map_err(|e| failed(e.into()))?;
        let declared = checked_requires(form, &dir, key).map_err(failed)?;
        say(&format!("{requires}: signed with {}", spec.key_words));
        fits_or_refuse(spec, &rel.tag, &declared, served)?;
        say(&format!("{} {} fits this industry", spec.guide, rel.tag));
        // Only now the tarball, which a refused release never cost.
        provision::releases::download_release_as(
            &site,
            by,
            spec.repo,
            &rel.tag,
            &form.files(arch),
            &dir,
        )
        .map_err(|e| failed(e.into()))?;
        let data = checked_tarball(form, &dir, key, arch).map_err(failed)?;
        say(&format!(
            "{tarball}: signed with {}, and the hash its .sha256 names",
            spec.key_words
        ));
        (form, data)
    };
    let [name, ..] = form.files(arch);
    let tarball = form.tarball(&name);
    // Unpacked again on every run, from the bytes just checked.
    let bin = dir.join("bin");
    clear(&bin).map_err(failed)?;
    say(&format!("unpack {}'s program", spec.guide));
    let plugins = unpack(spec, &data, tarball, &release, &bin).map_err(failed)?;
    as_checked(l, spec, &bin, &data, tarball).map_err(failed)?;
    // The trust guard, against the set this run vouches for and nothing
    // older: a `[[plugin]]` entry naming a plugin this release embeds is
    // refused with 78 before the set is written and before any machine,
    // so a refused run keeps no set, whatever a set kept before said, on
    // a fresh host and for a new pin alike (#2527 A3). The program
    // unpacked for it goes too.
    let refused = vouch::listed_refused(
        spec.name,
        plugins.iter().map(|p| p.name.as_str()),
        pair.plugin_list,
    );
    if !refused.is_empty() {
        clear(&bin).map_err(failed)?;
        return Err(Stop::Settings(refused.join("\n")));
    }
    // Every check has passed: what the signed package states is vouched
    // for, written beside the kept files of the release (#2527). The set
    // keeps the tag and passes the tag's release on to the factory.
    let vouched = vouch::Vouched {
        annex: spec.name.to_owned(),
        tag: rel.tag.to_owned(),
        annex_release: release,
        key_sha256,
        plugins,
    };
    say(&format!("write {}", vouch::VOUCHED));
    vouch::write(&dir, &vouched).map_err(failed)?;
    say(&format!("write {}'s view copy", spec.guide));
    let view = write_view(spec, &dir, &vouched, &data, tarball).map_err(failed)?;
    Ok((bin, view))
}

/// The folder beside a kept release's files that holds its view copy
/// (#2528), and the one it is written in first: the copy is written whole
/// beside and renamed in, so no partial copy is ever pushed.
pub(crate) const VIEW: &str = "view";
pub(crate) const VIEW_NEW: &str = ".view.new";

/// The vouched set of a view copy: the annex, the tag it was vouched at,
/// the release it passes on and each plugin with its package digest. The
/// swap in the workshop's container copies it beside the copy, root's and
/// read only, and the workshop reads it there, never in the copy. The
/// workshop serves the copy only while the tag is the one its settings
/// clone pins now, read from the clone's `industry.toml` at serve time
/// (#2528): a copy of a release the pin moved away from is never served,
/// even one a clear missed, and the apply pulls the clone once it has
/// swapped a copy in and reads the tag the clone pins then: that copy is
/// served at once with no restart when the clone pins this run's tag, and
/// the run names a clone that pins another and ends 1. The workshop
/// serves and logs no tag.
#[derive(serde::Serialize)]
struct ViewSet<'a> {
    annex: &'a str,
    tag: &'a str,
    annex_release: &'a str,
    plugins: Vec<ViewPlugin<'a>>,
}

#[derive(serde::Serialize)]
struct ViewPlugin<'a> {
    name: &'a str,
    package_sha256: &'a str,
}

/// The view copy of the vouched release `vouched`, kept in `dir`: its set
/// as [`ViewSet`] writes it and every file under `plugin/` of the checked
/// tarball `data`, named `name`, read again from those bytes, as
/// [`as_checked`] reads the program. Written whole in [`VIEW_NEW`], then
/// renamed to [`VIEW`]; a refusal leaves neither. The copy is the folder
/// named for the annex inside it, which the push takes by its name.
fn write_view(
    spec: &Spec,
    dir: &Path,
    vouched: &vouch::Vouched,
    data: &[u8],
    name: Tarball<'_>,
) -> Result<PathBuf, String> {
    let new = dir.join(VIEW_NEW);
    clear(&new)?;
    let written = write_view_in(spec, &new.join(spec.name), vouched, data, name);
    if let Err(e) = written {
        let _ = clear(&new);
        return Err(e);
    }
    let view = dir.join(VIEW);
    clear(&view)?;
    std::fs::rename(&new, &view).map_err(|e| format!("{}: {e}", view.display()))?;
    Ok(view.join(spec.name))
}

/// [`write_view`]'s files, in `copy`.
fn write_view_in(
    spec: &Spec,
    copy: &Path,
    vouched: &vouch::Vouched,
    data: &[u8],
    name: Tarball<'_>,
) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let contents = contents_in(data, name, spec.program, &CAPS)?;
    let make = |at: &Path| {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(at)
            .map_err(|e| format!("{}: {e}", at.display()))
    };
    let put = |at: &Path, bytes: &[u8]| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(at)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .map_err(|e| format!("{}: {e}", at.display()))
    };
    make(copy)?;
    let set = ViewSet {
        annex: &vouched.annex,
        tag: &vouched.tag,
        annex_release: &vouched.annex_release,
        plugins: vouched
            .plugins
            .iter()
            .map(|p| ViewPlugin {
                name: &p.name,
                package_sha256: &p.package_sha256,
            })
            .collect(),
    };
    let text = serde_json::to_vec_pretty(&set).map_err(|e| e.to_string())?;
    put(&copy.join(vouch::VOUCHED), &text)?;
    // Every path was checked plain under plugin/ by `contents_in`: no
    // empty, `.` or `..` part, no backslash and no link.
    for d in &contents.dirs {
        make(&copy.join(d))?;
    }
    for f in &contents.files {
        let at = copy.join(&f.path);
        if let Some(parent) = at.parent() {
            make(parent)?;
        }
        put(&at, &f.bytes)?;
    }
    Ok(())
}

/// The program [`unpack`] wrote in `bin`, right before root digests it and
/// installs it: only root can change it or a folder above it
/// ([`provision::layout::roots_alone`]), and its bytes are the program the
/// checked `tarball` with the bytes `data` holds. So what is installed is
/// what the signature covers, and nobody else can put another program at
/// that path before the install reads it.
pub(crate) fn as_checked<'n>(
    l: &Layout,
    spec: &Spec,
    bin: &Path,
    data: &[u8],
    tarball: impl Into<Tarball<'n>>,
) -> Result<(), String> {
    let tarball = tarball.into();
    let at = bin.join(spec.program);
    provision::layout::roots_alone(l, &at).map_err(|(path, why)| {
        format!(
            "{} {why}: root installs no program another user could change or move",
            path.display()
        )
    })?;
    let want = contents_in(data, tarball, spec.program, &CAPS)?.program;
    let got = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    if got != want {
        return Err(format!(
            "{}: not the program {} holds, as it was checked",
            at.display(),
            tarball.name
        ));
    }
    Ok(())
}

/// The annex's program from its release's `tarball` with the bytes `data`,
/// written to `bin`, a directory made here, private, that must not be there
/// yet, and the vouched entries of its plugin folders, checked and returned
/// before anything is written ([`contents_in`], [`vouch::checked`]).
/// The tarball must hold the entry's program and, under `plugin/`, regular
/// files and directories only: no link of any kind, no device or fifo, no
/// absolute path, no `.` or `..` part, no backslash, no path held by two
/// entries, no entry outside `plugin/` but the program and what [`form`] names
/// at the top of the standard's form, no more than [`PLUGIN_ENTRIES_MAX`] entries or
/// [`PLUGIN_BYTES_MAX`] bytes under it, and every folder there a plugin
/// folder with its manifest, its index and that index agreeing with its
/// files. The manifest of each plugin claims the annex at this `release`,
/// the `<major>.<minor>` of the pinned tag ([`vouch::annex_release`]), and
/// carries one repository id and one commit for the whole package. Nothing
/// may follow the tar's end but zeros, in any gzip member, and the program
/// is at most [`PROGRAM_MAX`]. A refusal leaves no `bin` and writes no
/// `vouched.json`.
pub(crate) fn unpack<'n>(
    spec: &Spec,
    data: &[u8],
    tarball: impl Into<Tarball<'n>>,
    release: &str,
    bin: &Path,
) -> Result<Vec<vouch::VouchedPlugin>, String> {
    use std::os::unix::fs::DirBuilderExt;
    let tarball = tarball.into();
    let contents = contents_in(data, tarball, spec.program, &CAPS)?;
    let plugins = vouch::checked(
        tarball.name,
        &contents.files,
        &contents.dirs,
        spec.name,
        release,
    )?;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(bin)
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let written = write_program(bin, spec.program, &contents.program);
    if written.is_err() {
        let _ = std::fs::remove_dir_all(bin);
    }
    written.map(|()| plugins)
}

/// The largest program [`unpack`] takes. An annex's program is one static
/// binary of tens of MiB, so this leaves it room to grow; it is read whole
/// before anything is written, so a tarball that inflates without end must
/// stop short of filling memory.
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

/// The contents of `tarball` with the bytes `data`, [`unpack`]'s rules
/// checked for every entry under `caps`, nothing written. The path checked
/// is `path_bytes`, the one the tar crate itself would write to: a GNU long
/// name or a PAX `path` over the header's name. Besides the one regular
/// file named `program` the tarball may hold only regular files and
/// directories under `plugin/`, and the caps on their count and bytes are
/// the ones `caps` gives. One in the standard's form has all of it below one
/// top folder, the program in `bin/` there and three files beside it
/// ([`form`]); the paths returned are the ones below that folder.
fn contents_in<'n>(
    data: &[u8],
    tarball: impl Into<Tarball<'n>>,
    program: &str,
    caps: &Caps,
) -> Result<Contents, String> {
    use std::io::Read;
    let tarball = tarball.into();
    let name = tarball.name;
    let program = &tarball.program(program);
    let mut tops = form::Tops::default();
    let unreadable = |e: std::io::Error| format!("{name} does not read as a tarball: {e}");
    // Every gzip member, so nothing can hide in a second one.
    let mut archive = tar::Archive::new(flate2::read::MultiGzDecoder::new(data));
    let mut found = None;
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
        let whole = entry.path_bytes().into_owned();
        let path = tarball.below(&whole)?;
        let shown = String::from_utf8_lossy(&whole).into_owned();
        let kind = entry.header().entry_type();
        if tarball.top_entry(&mut tops, path, &mut entry)? {
            continue;
        }
        if path == program.as_bytes() {
            if found.is_some() {
                return Err(format!("{name} holds more than {program}: {shown:?} too"));
            }
            if kind != tar::EntryType::Regular {
                return Err(format!(
                    "{name}: {shown:?} is {}, not a regular file",
                    kind_of(kind)
                ));
            }
            let too_big = || {
                format!(
                    "{name}: {program} is more than the {} bytes a program may be",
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
            found = Some(bytes);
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
            "{name} holds {shown:?}: {}",
            tarball.may_hold(program)
        ));
    }
    let program = found.ok_or_else(|| format!("{name} holds no {program}"))?;
    tarball.tops_there(&tops)?;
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
/// packed by an annex's `scripts/pack-release.sh` has.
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

/// `bin/<program>`, 0755, by a rename from a file made new, which goes
/// again when the write fails.
fn write_program(bin: &Path, program: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let at = bin.join(program);
    let new = bin.join(format!(".{program}.new"));
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o755)
        .open(&new)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, &at));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", at.display())
    })
}

/// What is wrong with the names, on a host whose Caddy serves `suffix`:
/// the plant sends the workshop's site the landing site's host, so
/// `[workshop] url` must be `industry.<suffix>`, the name Caddy's door is
/// written for, and `[annex.<name>] url` must be `<name>.<suffix>`, the name
/// its site has (#2527 A2: the check is the recipe's, and its words are the
/// entry's).
pub fn names_problems(spec: &Spec, landing: Option<&str>, url: &str, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    match recipe(spec) {
        Ok(r) => service::workshop_names(&r, &mut out, landing, suffix),
        Err(why) => out.push(format!("industry.toml: {why}")),
    }
    let want = format!("{}.{suffix}", spec.name);
    if service::host_of(url) != want {
        out.push(format!(
            "industry.toml: annex {:?} url {:?} is not on {want}, the name Caddy gives {} here",
            spec.name, url, spec.guide
        ));
    }
    out
}

/// The factories the running workshop serves the annex for, asked in its
/// container on its own port as the landing site, with the annex's key on
/// curl's standard input. The workshop reads them when it starts, so a
/// factory turned on since is not among them until it restarts.
fn ask_served<R: Runner>(
    r: &R,
    spec: &Spec,
    plant: &Plant,
    key: &str,
) -> Result<BTreeSet<String>, String> {
    let landing = plant
        .landing
        .as_deref()
        .ok_or("no [workshop] url for the annex to sign people in through")?;
    service::ask_served(&recipe(spec)?, r, landing, plant.port, key)
}

/// Make an annex's container or bring it up to date. `loaded` holds the
/// settings, loaded as root loads them ([`provision::layout::load_settings`]), and
/// the release key is read from the tree they were read from, root's copy;
/// `keys` is industry's secrets (the shared layer with
/// millwright's over it), and the lock of the workshop's container, which
/// this changes too. No factory is touched: what the annex puts in each
/// dashboard reaches it through the host bridge, which the workshop answers.
/// `pair` carries industry's version and the table of the APIs it serves
/// ([`Pair`]), and `spec` is the annex's entry of the registry: every name,
/// path and word the recipe says comes from it, so a second annex needs
/// its registry entry and its plant's settings arm, not a new recipe
/// (#2527 A2).
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    loaded: &Loaded,
    keys: crate::workshop::Keys<'_>,
    pair: Pair<'_>,
    spec: &Spec,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let (s, repo) = (&loaded.settings, loaded.checkout());
    // Every kept vouched set goes at the very top, before any check that
    // can refuse this run, the plant's own refusal, the recipe, the plant's
    // settings, the names, the release key and its check of it, the tokens
    // and the service secrets among them: a run this apply refuses keeps
    // none (#2527 A2).
    clear_kept(l, spec).map_err(Stop::Failed)?;
    if let Some(refused) = plant_refused(s, spec) {
        return Err(Stop::Settings(refused));
    }
    let rec = recipe(spec).map_err(Stop::Failed)?;
    // Everything the settings, the secrets and the release key can refuse,
    // before any machine and any download.
    let container = match plant(s, spec, pair)? {
        Some(plant) => {
            if let Some(suffix) = answers_suffix(l)? {
                let problems = names_problems(spec, plant.landing.as_deref(), &plant.url, &suffix);
                if !problems.is_empty() {
                    return Err(Stop::Settings(problems.join("\n")));
                }
            }
            let (rel, release_key) = release_key(s, spec, loaded.dir())?;
            let tag = rel.tag.clone();
            let tokens = keys.read()?;
            let (secret_files, key) = service::service_secrets(&rec, &tokens)?;
            // Whose machine it is comes before anything is fetched or written.
            let taken = match whose::not_its_own(r, spec).map_err(Stop::Failed)? {
                Some(why) => Some(why),
                None => whose::held(r, s, spec, plant.address),
            };
            if let Some(why) = taken {
                return Err(Stop::Failed(why));
            }
            let (bin, view) = program(r, l, spec, (rel, &release_key), pair, say)?;
            // Before the first file of a container, and after all that refuses the
            // release.
            crate::workshop::stop_unhandled(r, false, &mut false, say)?;
            let files = service::puts(
                &rec,
                plant.config.clone(),
                secret_files,
                &key,
                plant.units.clone(),
            );
            Some((plant, files, bin, view, key, tag))
        }
        None => None,
    };

    let mut problems = Vec::new();
    match container {
        Some((plant, files, bin, view, key, tag)) => {
            // On record before the launch, and again whatever came of it: a run
            // that found the annex taken out meanwhile, and no container yet,
            // forgets the first.
            let own = spec.plant == annex::Plant::Own;
            if own {
                gone::launched(l, loaded, spec.name, say)?;
            }
            // Which key Obeya started with is on record on the host.
            let tell = |files| match (spec.plant, files) {
                (annex::Plant::Obeya, service::Files::Change) => annex_key::giving(r, l, &key),
                (annex::Plant::Obeya, service::Files::Started) => annex_key::keep(l, &key),
                _ => Ok(()),
            };
            let up = service::bring_up(
                &rec,
                r,
                l,
                keys.alone(),
                loaded,
                &plant.image,
                plant.address,
                plant.listen.port(),
                pair.answer_retries,
                files,
                &bin,
                &tell,
                say,
            );
            let recorded = match own {
                true => gone::is_up(l, spec.name, say),
                false => Ok(()),
            };
            if let (Err(_), Err(Stop::Settings(e) | Stop::Failed(e))) = (&up, &recorded) {
                say(e);
            }
            let slow = up.and_then(|slow| recorded.map(|()| slow))?;
            // The view copy into the workshop's container, after the vouch
            // and the plant: written beside, made read only, swapped in
            // (#2528). The workshop is asked first, as the off path asks
            // it: one not running is named, and nothing is pushed.
            let runs = machine::root(&["true"]).map_err(Stop::Failed)?;
            if machine::holds(r, provision::Service::Workshop, &runs) {
                let steps = annex_view_steps(spec.name, &view).map_err(Stop::Failed)?;
                // Asked again, as Caddy may have been restarted meanwhile: an
                // annex that has ended gets no view.
                if let Some(slow) = &slow {
                    slow.still_runs(&rec, r).map_err(Stop::Failed)?;
                }
                run_steps(r, &steps, say).map_err(|e| {
                    Stop::Failed(match &slow {
                        Some(slow) => slow.words(&rec, &e),
                        None => e,
                    })
                })?;
                // The workshop serves the copy while its set names the tag
                // its settings clone pins now. The pull brings the clone to
                // its merged default branch, which need not be the tree
                // this run read, so the clone's pin is read after it: the
                // copy is served at once only when it is this run's tag,
                // and the run says so when it is not.
                let pull = annex_view_pull_steps().map_err(Stop::Failed)?;
                if let Err(e) = run_steps(r, &pull, say) {
                    problems.push(format!(
                        "the workshop's settings clone could not be brought up to date \
                         ({e}), so the workshop serves {}'s view copy only once the clone \
                         is pulled at this tag: run this again",
                        spec.guide
                    ));
                } else {
                    let pinned = settings_in_clone(r, repo)
                        .map_err(|e| match e {
                            Stop::Settings(e) | Stop::Failed(e) => e,
                        })
                        .and_then(|dir| clone_pin(r, loaded.dir(), &dir, spec.name));
                    match pinned {
                        Ok(Some(now)) if now == tag => {}
                        Ok(now) => problems.push(format!(
                            "the workshop's settings clone pins {}, not {tag}: its view \
                             site serves nothing until it pins {tag}",
                            now.as_deref().unwrap_or("no tag")
                        )),
                        Err(e) => problems.push(format!(
                            "the workshop's settings clone pins nothing that can be read \
                             ({e}), not {tag}: its view site serves nothing until it pins {tag}"
                        )),
                    }
                }
            } else {
                problems.push(format!(
                    "the workshop is not running, so {}'s view copy is not in it: start \
                     the workshop, then run this again",
                    spec.guide
                ));
            }
            // The workshop puts the annex in the menu only of a factory it
            // serves it for, which it reads when it starts.
            match ask_served(r, spec, &plant, &key) {
                Ok(served) => problems.extend(
                    plant
                        .factories
                        .iter()
                        .filter(|name| !served.contains(*name))
                        .map(|name| {
                            format!(
                                "the workshop does not serve {} for {name} yet: restart \
                                 the workshop, then run this again",
                                spec.workshop_needed_words
                            )
                        }),
                ),
                Err(e) => problems.push(format!(
                    "the workshop could not be asked which factories it serves {} for \
                     ({e}), so whether {} is in their menus is not known",
                    spec.workshop_needed_words, spec.workshop_needed_words
                )),
            }
            // It is not up to date before it answers, so the run fails, and
            // its last words say what people see until then.
            if let Some(slow) = slow {
                let last = match slow.still_runs(&rec, r) {
                    Ok(()) => slow.words(&rec, &problems.join("; ")),
                    Err(ended) => {
                        problems.push(ended);
                        problems.join("; ")
                    }
                };
                return Err(Stop::Failed(last));
            }
        }
        // A container that is not there, or not running, is off already: its
        // unit cannot run, and the next run that turns the annex on starts
        // it and applies again, as the digest is then asked with the unit's
        // state.
        None => {
            let runs = machine::root(&["true"]).map_err(Stop::Failed)?;
            // An annex off or removed keeps no view copy in the workshop's
            // container (#2528).
            if let Err(e) = clear_view(r, spec, say) {
                problems.push(e);
            }
            match whose::not_its_own(r, spec) {
                Err(e) => problems.push(e),
                // Another's machine holds nothing of the annex to turn off.
                Ok(Some(_)) => {}
                Ok(None) if machine::holds(r, rec.service, &runs) => {
                    say(&format!("{} is on for no factory", spec.guide));
                    let off = service::off_steps(&rec).map_err(Stop::Failed)?;
                    if let Err(e) = run_steps(r, &off, say) {
                        problems.push(e);
                    }
                }
                Ok(None) => {}
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Failed(problems.join("; ")))
    }
}

/// What the host's answers say the sites are named under, when `init` wrote
/// them; Caddy's names are checked against these. None until `init` ran.
fn answers_suffix(l: &Layout) -> Result<Option<String>, Stop> {
    let answers = provision::layout::load(l).map_err(Stop::Settings)?;
    Ok(answers.and_then(|a| a.names))
}
