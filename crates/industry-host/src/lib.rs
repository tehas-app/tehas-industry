//! The host industry runs on: the secrets, and `init`, `bootstrap` and
//! `upgrade`, which set it up and keep it, on the host's layout
//! ([`provision::layout`]; docs/specs/2026-10-23-install.md). Each part returns
//! the commands to run, as `create` does, so the tests run them against a
//! fake. The binary's `host::cli` parses the commands and runs them here,
//! and gives the parts what only it has, such as this program's version.
//!
//! Readers name the items of the crate-private modules at the root, not by
//! module path. The kept five stay modules because their items share words
//! (`run`, `Stop`, `Report`, `check`, `read`): the adapter hosts, the
//! secrets, init, the preflight and the upgrade. Where two private modules
//! share a word, the root spelling carries the module's word:
//! `check_run`, `settings_phase_run`, `bootstrap_install_steps` and the
//! App setup's `adapter_app_setup`, `github_check` and the rest.

pub mod adapter;
pub mod creds;
pub mod init;
pub mod preflight;
pub mod upgrade;

mod adapter_app_setup;
mod archives;
mod bootstrap;
mod check;
mod front;
mod given;
mod handed;
mod machine;
mod one_upgrade;
/// The factory commands, as `industry factory <op>` names them: the
/// binary's main.rs parses them and its `host::cli` takes its host command
/// set from the same list (`host::cli::factory_ops`).
mod ops;
mod prompt;
mod release;
mod settings_phase;
mod settings_pull;
mod skill_repos;
mod sockets;
mod units_mark;

pub use adapter_app_setup::{
    Clock, Done as GithubDone, On, Options as GithubOptions, RealClock, Report as GithubReport,
    Stop as GithubStop, check as github_check, check_factory as github_check_factory, code_of,
    data_link, factory_repos, form_url, manifest, page, repos as github_repos,
    setup as adapter_app_setup, waiting_for_app_id,
};
pub use bootstrap::{
    download, init_command, install_steps as bootstrap_install_steps,
    programs_of as bootstrap_programs, remote_preseed,
};
pub use check::{doctor, extra_milestones, fits, run as check_run, sizes, workshop_held};
pub use front::{Pin, dir, install, install_from, parse, pinned, refused};
pub use handed::Before as KeysBefore;
pub use machine::{PART_PROGRAM, steps, write_fix_files, write_part_link, write_units};
pub use ops::Op;
pub use prompt::{Never, NoAnswer, Prompt, Terminal};
pub use release::{Goes, PUBLIC_KEY, host_programs, programs, verify};
pub use settings_phase::{Needs, load, run as settings_phase_run, settings_dir};
pub use settings_pull::{
    Comes as PullComes, bring as pull_bring, clear as pull_clear, fetch as pull_fetch,
    finish as finish_pull, open as pull_open, refuse as pull_refuse, refused as pull_refused,
    stage as pull_stage, unmoved,
};
pub use skill_repos::{installed, pending};
pub use sockets::{LAST_2_3, workshop_refused};

use std::io;
use std::path::Path;

use provision::Output;
use provision::create::{OnProject, Runner, System};
use provision::layout::Layout;
use provision::{
    BridgeProbe, GuestPath, IncusMachines, Local, MachineHost, Machines, Service, Target,
};
use settings::Settings;

/// provision's runner, with the host's side of the machine port: its tools,
/// storage, bridge and profile, and the probe on the bridge. [`System`]
/// passes the Incus adapter in; a test gives a fake world, or the adapter
/// over its own runner.
pub trait HostRunner: Runner {
    fn host(&self) -> impl MachineHost + BridgeProbe + '_
    where
        Self: Sized;

    /// Run `cmd` on the host as `user`, quietly, and return what it
    /// printed: the same outcome as [`Runner::ask`]. `cmd`'s first word is
    /// the program. The line it runs is the adapter's to write
    /// ([`provision::host_as_user`]): a caller asks who and what, never how
    /// (IND-G3 host rows S2).
    fn ask_as(&self, user: &str, cmd: &[String]) -> io::Result<Output> {
        let line = provision::host_as_user(user, cmd);
        self.ask(line.program, &line.args)
    }

    /// The release of the adapter files this host stands, the one this
    /// program carries. A test gives a pin of bytes it holds: the carried
    /// one names the real release's.
    fn adapter_pin(&self) -> Result<adapter::Pin, String> {
        adapter::parse_pin(adapter::ADAPTER_PIN)
    }

    /// The runner for the machines of the settings `s`, where it is not this
    /// one: `init`'s own names no Incus project, since it starts before there
    /// are settings.
    fn on_project_of(&self, _: &Settings) -> Option<impl Runner + '_>
    where
        Self: Sized,
    {
        None::<OnProject>
    }

    /// The runner for the machines of the Incus project `name`.
    fn on_named_project(&self, name: &str) -> impl Runner + '_
    where
        Self: Sized,
    {
        OnProject::new(Some(name.to_owned()))
    }

    /// The runner for the machines of the project that the Incus client has
    /// selected: it names none, as `workshop create` names none.
    fn on_clients_project(&self) -> impl Runner + '_
    where
        Self: Sized,
    {
        OnProject::new(None)
    }

    /// Put the `tehas` command in place, read through the adapter files
    /// that stand on `l`. A test gives its own release in place of the
    /// child host and the network.
    fn tehas_command(&self, l: &Layout) -> Result<Option<String>, String> {
        install(l, &pinned()?, std::env::consts::ARCH)
    }
}

impl HostRunner for System {
    fn on_project_of(&self, s: &Settings) -> Option<impl Runner + '_> {
        let settings::Backend::Incus { project, .. } = &s.backend;
        Some(OnProject::new(project.clone()))
    }

    fn host(&self) -> impl MachineHost + BridgeProbe + '_ {
        IncusMachines::new(Local)
    }
}

impl HostRunner for OnProject {
    fn host(&self) -> impl MachineHost + BridgeProbe + '_ {
        IncusMachines::new(Local).with_project(self.project.clone())
    }
}

/// The parts' view lists the workshop's list poll wrote in the workshop's
/// own state, for `industry status`: the host reaches the container-local
/// file on the machine port, as `doctor` reaches the workshop's milestone
/// files. The path has one owner beside the poll's writer:
/// [`service_containers::workshop::STATE`] and [`wire::view_list::FILE`].
/// Settings that name no workshop say the empty list, truthfully: no poll
/// runs then. No settings say it too, without a question: with no
/// settings the host knows of no workshop to knock on. An absent file is
/// the empty list too; a file that does not
/// read, and a host that cannot reach the container, are the one
/// `unreadable` entry rather than a failure: status is about the snapshot,
/// and the view lists field says what it holds of its own.
pub fn load_view_lists<R: Runner>(r: &R, s: Option<&Settings>) -> Vec<wire::view_list::Entry> {
    let Some(s) = s else {
        return Vec::new();
    };
    if s.workshop.is_none() {
        return Vec::new();
    }
    let Ok(guest) = GuestPath::new(&format!(
        "{}/{}",
        service_containers::workshop::STATE,
        wire::view_list::FILE
    )) else {
        return vec![wire::view_list::unreadable()];
    };
    match r
        .machines()
        .read(&Target::Service(Service::Workshop), &guest)
    {
        Ok(Some(bytes)) => wire::view_list::from_bytes(&bytes),
        Ok(None) => Vec::new(),
        Err(_) => vec![wire::view_list::unreadable()],
    }
}

/// `annexes` with what the running workshop wrote of the doors it keeps
/// shut (#3225), read as [`load_view_lists`] reads its file. No file says
/// nothing: a workshop that never started, or one from before the file. One
/// that does not read is said for every annex whose door can be shut, which
/// is each but Obeya: without its key the workshop does not start. Settings
/// that name no workshop ask nothing, as there.
pub fn with_doors<R: Runner>(
    r: &R,
    s: Option<&Settings>,
    mut annexes: Vec<wire::Annex>,
) -> Vec<wire::Annex> {
    let other = |a: &wire::Annex| a.name != settings::view::annex::NAME;
    if s.is_none_or(|s| s.workshop.is_none()) || !annexes.iter().any(other) {
        return annexes;
    }
    let dir = service_containers::workshop::STATE;
    let read = GuestPath::new(&format!("{dir}/{}", wire::SHUT_DOORS_FILE))
        .ok()
        .and_then(|at| {
            r.machines()
                .read(&Target::Service(Service::Workshop), &at)
                .ok()
        });
    let shut = match read {
        Some(None) => return annexes,
        Some(Some(bytes)) => wire::shut_doors(&bytes),
        None => None,
    };
    for a in annexes.iter_mut().filter(|a| other(a)) {
        a.door_fault = match &shut {
            Some(shut) => shut.get(&a.name).cloned(),
            None => Some("not known, the workshop's file on it can't be read".to_owned()),
        };
    }
    annexes
}

/// Each registered annex as `industry status` lists it (#2272, epic
/// #2155 item 9): the factories it is on for and the release industry
/// runs of it, from the settings, its embedded plugins as the command
/// read them from the kept vouched set of that release and passed in as
/// `kept` (#2527 A3), or why that set did not read, and whether it
/// answered and when its view list last read, from `lists`, the entries
/// [`load_view_lists`] read. An annex the lists hold no entry for says
/// not known; one `kept` holds nothing for lists no plugins and no fault.
/// No settings list no annexes. Pure: the reads are the caller's.
pub fn annexes(
    s: Option<&Settings>,
    lists: &[wire::view_list::Entry],
    kept: &[(String, Result<Vec<wire::AnnexPlugin>, String>)],
) -> Vec<wire::Annex> {
    let Some(s) = s else {
        return Vec::new();
    };
    s.registry
        .iter()
        .filter_map(|spec| Some((spec.name, settings::view::annex::registered(s, spec.name)?)))
        .map(|(name, annex)| {
            let entry = lists.iter().find(|e| e.part == name);
            let (plugins, plugins_fault) = match kept.iter().find(|(at, _)| *at == name) {
                Some((_, Ok(plugins))) => (plugins.clone(), None),
                Some((_, Err(e))) => (Vec::new(), Some(e.clone())),
                None => (Vec::new(), None),
            };
            wire::Annex {
                name: name.to_owned(),
                factories: on_for(s, name),
                release: annex.release.as_ref().map(|r| r.tag.clone()),
                reachable: entry.and_then(wire::view_list::reached),
                view_list_at: entry.and_then(|e| e.at),
                fault: entry.and_then(|e| e.fault.clone()),
                plugins,
                plugins_fault,
                door_fault: None,
            }
        })
        .collect()
}

/// Why industry.toml's `[[plugin]]` list is refused against the kept
/// vouched sets (#2527 A3, the trust guard): an embedded plugin comes with
/// its annex's release and has no entry of its own, so no `[[plugin]]`
/// entry may take its name. Each entry whose name the kept vouched set of
/// a registered annex's pinned release carries is said with exactly
/// `<name> comes with annex <a>; it has no entry of its own`
/// ([`service_containers::annex_listed_refused`], the annex named from
/// the registry and never a literal); the command exits with the settings
/// refusals' 78. `settings_dir` is the folder the passed settings were
/// loaded from (the check's copy when the check runs): its industry.toml
/// holds the list ([`plugin_list`]).
///
/// What speaks is only the kept set of the pinned tag, read by the one
/// function of the annex module ([`service_containers::annex_kept_plugins`]):
/// a missing set names no plugin, and an annex that is registered without
/// a pinned release guards nothing. A set that is there and does not read
/// is said with its named fault when the list has an entry: the guard
/// cannot rule that entry out against names it cannot read, so it refuses
/// the run, and it never guesses the list from a set it cannot parse.
/// With no `[[plugin]]` entry there is nothing to rule out: nothing is
/// refused, and the fault stays the status's (`plugins_fault`).
///
/// This reads the kept set, which is what `industry settings check` has:
/// the check holds no release package, so a release not applied yet on
/// this host, or one whose set a refused apply took away, names nothing
/// here. The authoritative guard is `annex apply`'s against the set that
/// run vouches for, before it is written and before any machine
/// ([`service_containers::AnnexPair::plugin_list`]); this one is the
/// check's early word and the apply's first look.
pub fn plugin_list_refused(
    l: &provision::layout::Layout,
    s: &Settings,
    settings_dir: &Path,
) -> Vec<String> {
    let names = match plugin_list(settings_dir) {
        Ok(names) => names,
        Err(e) => return vec![e],
    };
    if names.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for spec in s.registry.iter() {
        let Some(annex) = settings::view::annex::registered(s, spec.name) else {
            continue;
        };
        let Some(release) = annex.release.as_ref() else {
            continue;
        };
        let dir = service_containers::annex_releases(l, spec);
        let kept = match service_containers::annex_kept_plugins(&dir, spec.name, &release.tag) {
            Ok(kept) => kept,
            Err(e) => {
                out.push(format!(
                    "{}: the kept vouched set does not read: {e}",
                    spec.name
                ));
                continue;
            }
        };
        out.extend(service_containers::annex_listed_refused(
            spec.name,
            kept.iter().map(|k| k.name.as_str()),
            &names,
        ));
    }
    out
}

/// The names of industry.toml's `[[plugin]]` entries in the settings
/// folder `settings_dir`, in the file's order (#2527 A3): what the trust
/// guard reads against an annex's embedded plugins, the kept set's for
/// [`plugin_list_refused`] and the set `annex apply` vouches for, which
/// the command passes them to. A file that does not read is said with
/// its path.
pub fn plugin_list(settings_dir: &Path) -> Result<Vec<String>, String> {
    // The names alone are taken from the file, which its load has
    // already checked whole: an entry without a name cannot be there,
    // and the layout of the list stays the settings crate's. The file's
    // name is the settings crate's too, which the architecture gate
    // (settings-files) holds outside this crate only as words, never as
    // a path: the name is built from its stem and its extension here,
    // and the settings crate owning a name to join would be its home.
    let at = settings_dir.join(Path::new("industry").with_extension("toml"));
    let table = std::fs::read_to_string(&at)
        .map_err(|e| e.to_string())
        // The parser's error quotes the line it stopped at.
        .and_then(|text| {
            text.parse::<toml::Table>()
                .map_err(|e| redact::mask(&e.to_string()))
        })
        .map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(table
        .get("plugin")
        .and_then(|v| v.as_array())
        .map(|entries| {
            entries
                .iter()
                .filter_map(|e| {
                    e.as_table()
                        .and_then(|t| t.get("name"))
                        .and_then(|n| n.as_str())
                        .map(str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default())
}

/// The factories annex `name` is on for, by name in the settings' order:
/// each one whose listed annexes, its own `[workshop] annexes` else
/// industry's, hold it.
fn on_for(s: &Settings, name: &str) -> Vec<String> {
    s.factories
        .keys()
        .filter(|f| {
            settings::view::annex::listed(s, f)
                .iter()
                .any(|a| a == name)
        })
        .cloned()
        .collect()
}
