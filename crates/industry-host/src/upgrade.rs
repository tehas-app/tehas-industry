//! `industry upgrade` (spec, "upgrade"): when a person runs it. The release
//! is checked before anything changes, the programs and the workshop's skills
//! before it are kept as `.prev`, and a failed check puts them back. Then,
//! when the workshop's container is there, `workshop create` gives it the new
//! programs and skills and restarts the workshop. It never touches a factory.
//! On the way back to a release before the adapter hosts, it stops and
//! disables them, once that release has taken the host and the container.
//! On the way back to one before the workshop's sockets, it takes them out of
//! the container before that release's first program is in place.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::HostRunner;
use super::check;
use super::creds::{self, elevate_workshop};
use super::one_upgrade::Only;
use super::release;
use super::settings_phase;
use super::skill_repos;
use super::units_mark::Mark;
use provision::create::{Runner, Step, run_steps};
use provision::layout::{ENABLE, Layout};
use provision::{MachineState, Target};
use service_containers::workshop::{
    Alone, Stop, container_is_down, out_to_the_disk, program_down_command, program_out, say_holds,
    workshop_is_down,
};

/// The programs every release has had, there on any host `init` set up.
const PROGRAMS: [&str; 2] = ["industry", "industry-gateway"];
/// The programs a host from an earlier release may not have: every program
/// of the release a host runs but [`PROGRAMS`], from the list the release is
/// packed by (`release-programs`).
fn added_known() -> Result<Vec<&'static str>, String> {
    Ok(release::host_programs()?
        .into_iter()
        .filter(|p| !PROGRAMS.contains(p))
        .collect())
}

/// Every program of this release an upgrade puts in place on a host after
/// the rename: what the tests hold to the release's list.
pub fn programs() -> Result<Vec<&'static str>, String> {
    Ok(PROGRAMS.into_iter().chain(added_known()?).collect())
}

/// The oldest release a host moves to, back or forward: industry 2.0
/// upgrades from 1.0.x only. A release before 1.0.0 was never checked
/// against this release's settings and state, so going back to one is
/// refused too.
const OLDEST: &str = "v1.0.0";

/// The 1.x concierge's one name on a host: its container, and the secrets
/// layer that held its tokens ([`crate::creds::UPGRADE_ONLY_LAYER`]). 2.0
/// has no concierge and looks after neither, so no upgrade goes ahead
/// beside the container.
pub(crate) const CONCIERGE: &str = "concierge";

/// Why an upgrade is refused on this host before anything is read or
/// changed, or None: a container named `concierge`, the 1.x concierge's,
/// is here. `industry upgrade` exits 78 on it, and so does the settings
/// check a 1.0.x upgrade asks this release, so the jump from 1.0.x stops
/// too. An error is the check itself unable to answer: a host cannot be
/// told it is clear on a question that was not answered, so an error is
/// refused with 78 as well (fail closed).
pub fn container_left<R: Runner>(r: &R) -> Result<Option<String>, String> {
    let unanswered = |e: &dyn std::fmt::Display| {
        format!(
            "cannot tell whether the container {CONCIERGE} is on this host: {e}; \
             nothing was changed"
        )
    };
    let t = Target::of(CONCIERGE).map_err(|e| unanswered(&e))?;
    match r.machines().exists(&t) {
        Ok(true) => Ok(Some(format!(
            "the container {CONCIERGE}, the 1.x concierge's, is still on this host: \
             stop and delete it first (incus stop {CONCIERGE}; incus delete \
             {CONCIERGE}), as docs/upgrade-2.0.md says; nothing was changed"
        ))),
        Ok(false) => Ok(None),
        Err(e) => Err(unanswered(&e)),
    }
}

/// What was in place before the swap, so a rollback puts back only that and
/// takes away what the host did not have.
struct Kept {
    added: Vec<String>,
    skills: bool,
}

/// The programs a release puts in place beside [`PROGRAMS`]: those this
/// release names, then every other program the unpacked release carries
/// in `progs`, the programs folder the judge answered for it. This
/// program's lists are only as new as this release: a program
/// a later release adds is put in place from the release itself, so an
/// upgrade to it needs no second, forced run (#753). `back` is a move to an
/// older release, which may carry the program this one has a stub of.
fn added_programs(progs: &Path, back: bool) -> Result<Vec<String>, String> {
    let mut added: Vec<String> = added_known()?.into_iter().map(str::to_owned).collect();
    let aside = not_a_hosts(back)?;
    let mut more: Vec<String> = std::fs::read_dir(progs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| a_later_program(n, &aside))
        .filter(|n| !PROGRAMS.contains(&n.as_str()) && !added.contains(n))
        .collect();
    more.sort();
    added.extend(more);
    Ok(added)
}

/// Those of `added` that an older release does not have in `progs`, which
/// came after it. The way back leaves them out of the swap, and
/// [`take_away_left_out`] takes them off the host once the check has passed.
fn left_out(added: &mut Vec<String>, progs: &Path) -> Vec<String> {
    let (has, out) = std::mem::take(added)
        .into_iter()
        .partition(|p| progs.join(p).is_file());
    *added = has;
    out
}

/// Takes the programs `out`, which `tag` does not have, off the host, with
/// the copies kept of them. The release is in place by now, so one that
/// stays is said and stops nothing.
fn take_away_left_out<R: Runner>(
    r: &R,
    l: &Layout,
    tag: &str,
    out: &[String],
    say: &mut impl FnMut(&str),
) {
    for p in out {
        let at = l.bin().join(p);
        if !at.is_file() && !prev(&at).is_file() {
            continue;
        }
        let (at, kept) = (path(&at), path(&prev(&at)));
        let failed = match r.ask("rm", &["-f".to_owned(), at.clone(), kept.clone()]) {
            Ok(o) if o.ok() => None,
            Ok(o) => Some(o.failure()),
            Err(e) => Some(e.to_string()),
        };
        say(&match failed {
            None => format!("{at}: taken away, since {tag} does not have {p}"),
            Some(e) => {
                format!(
                    "{at}: {tag} does not have {p}, take it away with sudo rm -f {at} {kept}: {e}"
                )
            }
        });
    }
}

/// The laptop's program of the releases before 2.4, which carry it: a way
/// back to one of them does not put it on the host, and one a person put
/// there is left as it is.
const LAPTOPS: &str = "industry-fleet";

/// The programs of a release a host does not run: [`LAPTOPS`], and the
/// stubs of those that are gone. On the way `back` such a name is put in
/// place: in 2.0 it is the program itself, and where it is a stub the
/// release's own `init --units-only` takes it away.
fn not_a_hosts(back: bool) -> Result<Vec<&'static str>, String> {
    Ok(release::programs()?
        .into_iter()
        .filter(|(_, g)| *g == release::Goes::Gone && !back)
        .map(|(p, _)| p)
        .chain([LAPTOPS])
        .collect())
}

/// Whether a file of an unpacked release is a program a host runs that this
/// program does not name: `industry-` and a lowercase word or words, and
/// none of `aside`.
fn a_later_program(name: &str, aside: &[&str]) -> bool {
    name.strip_prefix("industry-").is_some_and(|w| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !w.starts_with('-')
            && !w.ends_with('-')
    }) && !aside.contains(&name)
}

/// The version as it sorts, by `queue::milestone::Tag`'s order: a
/// prerelease (`-alpha.N`, `-beta.N`, `-rc.N`) comes before its version,
/// beta before rc, and rc.10 after rc.9. The `v` is optional.
pub(crate) fn version(v: &str) -> Result<queue::milestone::Tag, String> {
    queue::milestone::Tag::parse(v).ok_or_else(|| {
        format!("{v:?} is not a version (vX.Y.Z, vX.Y.Z-alpha.N, vX.Y.Z-beta.N or vX.Y.Z-rc.N)")
    })
}

fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn output<R: Runner>(
    r: &R,
    what: &str,
    program: &str,
    args: &[String],
    env: &[(String, String)],
) -> Result<String, String> {
    let out = r
        .ask_env(program, args, env)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// A folder removed when the upgrade returns, whichever way.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A layer's names to unset, each with what is said of it.
type Unset = Vec<(String, String)>;

/// The rewrite of a 1.0.x configuration to the 2.0 form: worked out before
/// any gate, and applied only once every gate has passed, so a refused
/// upgrade leaves the settings and the secrets as they were.
struct Pending {
    rewrite: settings::Rewrite,
    /// Each layer's names to unset: `None` is the shared layer, else
    /// millwright's or the 1.x concierge's, a factory's, under the name the
    /// settings checked, or the own layer of an app of 1.0's `[[app]]`.
    unset: Vec<(Option<String>, Unset)>,
    /// The settings rewritten, on a copy: what this release loads and the
    /// new release's check judges.
    copy: Scratch,
}

/// Work out the rewrite of the settings in `dir` and of the secrets'
/// layers, writing neither. A file or a layer that cannot be read stops it.
fn plan_rewrite<R: Runner>(r: &R, l: &Layout, dir: &Path) -> Result<Pending, String> {
    let stop = |e: String| {
        format!(
            "the settings in {}: {e}; nothing was changed",
            dir.display()
        )
    };
    // Root reads the settings checkout, which the industry user can
    // change, only by copying it, with no link followed, into a folder of
    // its own; the rewrite is read from that copy and made there.
    root_only(&l.upgrade()).map_err(stop)?;
    let copy = Scratch(l.upgrade().join("settings"));
    let _ = std::fs::remove_dir_all(&copy.0);
    // 2.0's names for Obeya's settings stay in the copy as they are: the
    // new release's check refuses them before anything changes, and the
    // person takes them out by hand (deploy/README.md, "Obeya from 2.0").
    let mut rewrite = settings::copy(dir, &copy.0, true)
        .and_then(|r| r.ok_or_else(|| "the copy was not rewritten".to_owned()))
        .map_err(stop)?;
    // Every layer 1.0's `industry secrets set` wrote that a name could be
    // found from: the shared one, industry's own, each factory's, and each
    // app's, where 1.0 kept its deploy token. 1.0 read the app's ID from
    // all of them but the apps'.
    let own = creds::OWN_LAYERS
        .iter()
        .chain(std::iter::once(&creds::UPGRADE_ONLY_LAYER));
    let read_id = 1 + own.clone().count() + rewrite.factories().len();
    let named = own
        .map(|n| (*n).to_owned())
        .chain(rewrite.factories().iter().cloned())
        .chain(rewrite.app_layers().iter().cloned());
    let mut layers = Vec::new();
    for layer_of in std::iter::once(None).chain(named.map(Some)) {
        let layer = creds::layer(layer_of.as_deref());
        let text = creds::read(r, l, &layer).map_err(|e| format!("{e}; nothing was changed"))?;
        layers.push((layer_of, layer, text));
    }
    let by_name: Vec<(String, String)> = layers[..read_id]
        .iter()
        .map(|(_, layer, text)| (layer.clone(), text.clone()))
        .collect();
    let (_, said) = rewrite.move_app_id(&by_name).map_err(stop)?;
    let mut unset = Vec::new();
    for (i, (layer_of, _, text)) in layers.into_iter().enumerate() {
        let mut names = settings::unused_secrets(&text);
        // A layer whose app ID 1.0 did not act as says so as it is unset.
        if let Some(Some((name, why))) = said.get(i) {
            for (_, w) in names.iter_mut().filter(|(n, _)| n == name) {
                w.clone_from(why);
            }
        }
        if !names.is_empty() {
            unset.push((layer_of, names));
        }
    }
    rewrite.write().map_err(stop)?;
    Ok(Pending {
        rewrite,
        unset,
        copy,
    })
}

/// Apply the rewrite: the files, then each layer's names. Every change is
/// said. A failure on the way says what was done and what was not.
fn apply_rewrite<R: Runner>(
    r: &R,
    l: &Layout,
    dir: &Path,
    p: &Pending,
    alone: Option<&Alone>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    p.rewrite
        .write_in(dir)
        .map_err(|e| format!("rewriting the settings in {}: {e}", dir.display()))?;
    for change in &p.rewrite.changes {
        say(&format!("settings rewritten: {change}"));
    }
    if !p.rewrite.changes.is_empty() {
        // industry-pull fast-forwards only, and a changed file stops it.
        say(&format!(
            "the settings checkout {} now differs from its repository: make the same change \
             there in a pull request, and put these files back with git checkout once it is \
             merged, or industry-pull cannot move the checkout",
            dir.display()
        ));
    }
    let mut done: Vec<String> = p.rewrite.files().iter().map(|f| (*f).to_owned()).collect();
    for (i, (factory, names)) in p.unset.iter().enumerate() {
        for (_, why) in names {
            say(why);
        }
        let only: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
        if let Err(e) = creds::unset(r, l, alone, factory.as_deref(), &only, say) {
            let left: Vec<String> = p.unset[i..]
                .iter()
                .map(|(f, _)| creds::layer(f.as_deref()))
                .collect();
            let done = if done.is_empty() {
                "nothing".to_owned()
            } else {
                done.join(", ")
            };
            return Err(format!(
                "{e}; the rewrite stopped part way: done {done}; not done {}",
                left.join(", ")
            ));
        }
        done.push(creds::layer(factory.as_deref()));
    }
    if p.rewrite.changes.is_empty() && p.unset.is_empty() {
        say("the settings and secrets are in the 2.0 form already: nothing to rewrite");
    }
    Ok(())
}

/// The rewrite unsets the names 1.x kept the app's key under. Where none
/// stands under a name this release reads, that would be the only copy, and
/// GitHub gives a key once: stop while every layer is as it was.
fn a_key_is_read(tokens: &str) -> Result<(), String> {
    settings::app_key(tokens).map(drop).map_err(|e| {
        format!(
            "{e}: set it first with sudo industry secrets set {}; nothing was changed",
            settings::ADAPTER_APP_KEY
        )
    })
}

/// The first release that keeps a client pair of its own in the operator's
/// folder of a factory, and the first that does so no more, as v2.2.2's
/// candidates still did: one between them takes a key it finds there for its
/// own (tehas-app/tehas-industry#3271).
const TAKES_PAIRS: (&str, &str) = ("v2.2.0-alpha.5", "v2.2.2");

/// The first release whose gateway refuses a pin that stands both in the
/// settings and in the rows file.
const PINS_ONCE: &str = "v2.2.0-alpha.10";

/// The first release that reads `[workshop] public_text`: the settings of
/// each one before it refuse a name they do not know.
const READS_PUBLIC_TEXT: &str = "v2.2.3-alpha.1";

/// The first release that reads the adapter's app's secrets under their
/// new names, `INDUSTRY_ADAPTER_*` ([`settings::APP_SECRET_PAIRS`]), and the
/// app's table of the settings as `[adapter]`. Every release before it
/// reads the old `INDUSTRY_GITHUB_*` names and `[github]` alone.
const NEW_SECRET_NAMES: &str = "v2.2.0-alpha.9";

/// On the way back to `tag`, a release before [`NEW_SECRET_NAMES`]: each
/// of the app's secrets that release reads (its key, its client's id and
/// secret) and that the shared layer sets under its new name is written
/// under its old name too, with the value this release acts with. Called
/// before anything else on the host changes. Without it the host would run
/// `tag` while the workshop's container, whose `workshop create` finds no
/// key under the old name, stays on this release. The values go to
/// `systemd-creds` on standard input alone, never on a command line or in a
/// line said. A layer that cannot be read or written stops the upgrade
/// with the step a person takes, and nothing else changed.
fn old_secret_names<R: Runner>(
    r: &R,
    l: &Layout,
    tag: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use settings::AppSecret;
    if version(tag)? >= version(NEW_SECRET_NAMES)? {
        return Ok(());
    }
    let layer = creds::layer(None);
    let stop = |e: String, names: &[&str]| {
        let steps: Vec<String> = names
            .iter()
            .map(|n| format!("sudo industry secrets set {n}"))
            .collect();
        format!(
            "{tag} reads the adapter's app's secrets under their old names alone, and they \
             could not be written from the new ones: {e}\nset them first, each value on \
             standard input: {}; then run the upgrade again; nothing was changed",
            steps.join("; ")
        )
    };
    let all: Vec<&str> = [AppSecret::Key, AppSecret::ClientId, AppSecret::ClientSecret]
        .iter()
        .map(|w| w.names()[1])
        .collect();
    // The names it came to, for the words of what failed.
    let mut names = all;
    let mut written = Vec::new();
    creds::change(r, l, &layer, None, say, |now| {
        let mut out = now.to_owned();
        for which in [AppSecret::Key, AppSecret::ClientId, AppSecret::ClientSecret] {
            let [new, old] = which.names();
            let filled =
                |n: &str| settings::envfile::value_of(now, n).filter(|v| !v.trim().is_empty());
            let Some(value) = filled(new) else { continue };
            let was = filled(old);
            if was.as_deref() == Some(value.as_str()) {
                continue;
            }
            names = vec![old];
            out = creds::set_value(&out, old, &value)?;
            written.push((old, new, was.is_some()));
        }
        names = written.iter().map(|(old, _, _)| *old).collect();
        Ok((!written.is_empty()).then_some(out))
    })
    .map_err(|e| stop(e, &names))?;
    for (old, new, replaced) in written {
        let how = if replaced { "replaced" } else { "set" };
        say(&format!(
            "{old} {how} in {layer} with the value of {new}: {tag} reads the old name alone"
        ));
    }
    Ok(())
}

/// The two names of the app's table, the old and the new, as the settings'
/// carry keeps them, and each file of the settings at `root` that holds the
/// table under the new name, by its path in the settings repository:
/// industry.toml first, then the file of each of `factories` in their
/// order. A release before [`NEW_SECRET_NAMES`] reads the old name alone,
/// and its check refuses a file that holds the new one
/// (tehas-app/tehas-industry#3180). The table's layout and the files' names
/// stay the settings crate's: industry.toml's name is built from its stem,
/// as [`crate::plugin_list`] builds it. A file that does not read or parse
/// stops it with its name.
fn new_table_held(
    root: &Path,
    factories: &[String],
) -> Result<(&'static str, &'static str, Vec<String>), String> {
    let (old, new) = settings::carry::CARRY
        .iter()
        .find(|(kind, _, _)| *kind == "setting")
        .map(|(_, old, new)| (*old, *new))
        .ok_or("the settings carry no name of the app's table")?;
    let key = new.trim_matches(&['[', ']'][..]);
    let mut files = vec![industry_file()];
    files.extend(
        factories
            .iter()
            .map(String::as_str)
            .map(settings::factory_file),
    );
    let mut held = Vec::new();
    for file in files {
        if table_of(root, &file)?.contains_key(key) {
            held.push(file);
        }
    }
    Ok((old, new, held))
}

/// The name of the settings' own file.
fn industry_file() -> String {
    let industry = Path::new("industry").with_extension("toml");
    industry.display().to_string()
}

/// The table `file` of the settings in `root` holds, or why it does not
/// read, with its name.
fn table_of(root: &Path, file: &str) -> Result<toml::Table, String> {
    std::fs::read_to_string(root.join(file))
        .map_err(|e| e.to_string())
        .and_then(|text| {
            text.parse::<toml::Table>()
                .map_err(|e| redact::mask(&e.to_string()))
        })
        .map_err(|e| format!("{file}: {e}"))
}

/// Refuse an upgrade while a timer of `units` is enabled and stands still. An
/// upgrade restarts only what runs, so its check would fail on that timer once
/// the programs are changed. Why it stands still is a person's to know, so it
/// is named and not started. One that is not enabled is the upgrade's to turn
/// on ([`settle`]).
fn timers_run<R: Runner>(r: &R, units: &[&str]) -> Result<(), String> {
    let is = |what: &str, unit: &str| {
        let ask = argv_owners::systemd_argv(what, &["--quiet"], unit);
        r.ask(ask[0], &strs(&ask[1..])).is_ok_and(|o| o.ok())
    };
    let still: Vec<&str> = units
        .iter()
        .copied()
        .filter(|u| u.ends_with(".timer") && is("is-enabled", u) && !is("is-active", u))
        .collect();
    if still.is_empty() {
        return Ok(());
    }
    let start = argv_owners::systemd_argv_units("start", &[], &still);
    Err(format!(
        "enabled and not running: {}. The check at the end of an upgrade fails on that. Start \
         it with sudo {}, then run the upgrade again; nothing was changed",
        still.join(", "),
        start.join(" ")
    ))
}

/// Upgrade to `wanted`, or the newest release. `current` is this
/// program's version, the binary's (`industry::version`), which a release
/// is compared with. The tarball is checked against its `.sha256` here
/// ([`release::sum_holds`]); `verify` then checks the downloaded files of a
/// tag and an architecture in a directory: the release key in use, a stub
/// in the tests.
pub fn run<R: HostRunner>(
    r: &R,
    l: &Layout,
    current: &str,
    wanted: Option<&str>,
    force: bool,
    verify: impl Fn(&Path, &str, &str) -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let a = provision::layout::load(l)?.ok_or("init has not run on this host")?;
    let mut only = Only::new(l)?;
    let dir = settings_phase::settings_dir(l, &a);
    let pending = plan_rewrite(r, l, &dir)?;
    let tokens = creds::read(r, l, &creds::layer(None))?;
    // Settings this program cannot read (a table a newer release added,
    // merged before the upgrade) do not stop it before the new release's
    // `settings check` has judged them; the line is said and the upgrade
    // goes on.
    // This release reads the settings as the rewrite leaves them, the app's
    // ID moved into `[adapter]`.
    let loaded = settings_phase::load(l, &pending.copy.0);
    if let Err(e) = &loaded {
        say(&format!(
            "this release cannot read the settings; the new release's check judges them: {}",
            e.lines().next().unwrap_or_default()
        ));
    }
    let refused = settings::refused_secrets(&tokens);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    a_key_is_read(&tokens)?;
    // Unreadable settings only mean no skills to compare, as before.
    let skills_changed = loaded.as_ref().is_ok_and(|s| {
        skill_repos::pending(&s.settings.skills, &skill_repos::installed(&l.skills()))
    });

    let tag = match wanted {
        Some(t) => t.to_owned(),
        None => provision::layout::latest(r).map_err(|e| format!("the newest release: {e}"))?,
    };
    let running = version(current)?;
    let to = version(&tag)?;
    let older = to < running;
    // A change of `[[skills]]` takes effect on the next upgrade, which may
    // be to the release in place.
    let again = !older && skills_changed;
    if again && to <= running {
        say(&format!(
            "{tag} is in place, and the skills repositories of the settings are not: \
             putting it in place again with them"
        ));
    }
    let goes_on = cut(r, l, current)?.is_some_and(|c| version(&c.tag).is_ok_and(|v| v == to));
    if to <= running && !force && !again && !goes_on {
        return Err(format!(
            "{tag} is not newer than this program's v{current}; --force to move to it anyway"
        ));
    }
    if goes_on {
        say(&format!(
            "the upgrade to {tag} did not finish; going on with it"
        ));
    }
    if to < version(OLDEST)? {
        return Err(format!(
            "{tag} is older than {OLDEST}, the oldest release this one moves to; nothing was changed"
        ));
    }
    // The way back from a release that reads the app's table under its new
    // name to one that reads the old name alone: that release's check would
    // refuse the settings after the download, in its own words. Each file
    // is named here first, before anything is fetched or changed
    // (tehas-app/tehas-industry#3180).
    let names_since = version(NEW_SECRET_NAMES)?;
    if older && running >= names_since && to < names_since {
        let found = new_table_held(&pending.copy.0, pending.rewrite.factories());
        let (old, new, held) = found.map_err(|e| {
            format!(
                "the settings in {}: {e}; nothing was changed",
                dir.display()
            )
        })?;
        if !held.is_empty() {
            return Err(format!(
                "{tag} does not read the settings in {}: the app's table is {new} in {}, and \
                 {tag} reads {old} alone: rename {new} to {old} in each, which this release \
                 reads as well, and take out an old {old} beside it first, merge that, wait for \
                 the settings pull (systemctl status industry-pull.service), then run the upgrade again; nothing was changed",
                dir.display(),
                held.join(", ")
            ));
        }
    }
    // Before anything is fetched: the older release's check would refuse the
    // line after the download, in its own words.
    if to < version(READS_PUBLIC_TEXT)? {
        let table = table_of(&pending.copy.0, &industry_file()).map_err(|e| {
            format!(
                "the settings in {}: {e}; nothing was changed",
                dir.display()
            )
        })?;
        if table
            .get("workshop")
            .is_some_and(|w| w.get("public_text").is_some())
        {
            return Err(format!(
                "{tag} does not read the settings in {}: in industry.toml, take out the line public_text under [workshop], merge that, wait for the settings pull (systemctl status industry-pull.service), then run the upgrade again; nothing was changed",
                dir.display()
            ));
        }
    }
    // That release's program would finish the upgrade, and it leaves the
    // workshop's sockets, on which its own workshop never starts. Taking them
    // out here first is no cure: where it then fails, this release cannot start
    // the workshop on these settings either.
    if let Err(e) = &loaded
        && older
        && leaves_the_sockets(current, &tag)?
        && chat_may_be_here(r, &pending.copy.0)
    {
        return Err(format!(
            "v{current} cannot read the settings in {}, so it cannot take out of the workshop's \
             container what {tag} does not know: correct them so that both read them, merge \
             that, wait for the settings pull (systemctl status industry-pull.service), then \
             run the upgrade again; nothing was changed\n{e}",
            dir.display()
        ));
    }
    // It would leave the way to the factories' read interface too, with its port
    // open and the readers' keys in the container.
    if let Err(e) = &loaded
        && older
        && leaves_the_reads(current, &tag)?
        && service_containers::reads_are_here(l)
    {
        return Err(format!(
            "v{current} cannot read the settings in {}, so it cannot take out how it reads the \
             factories over HTTPS, which {tag} does not know: correct them so that both read \
             them, merge that, wait for the settings pull (systemctl status \
             industry-pull.service), then run the upgrade again; nothing was changed\n{e}",
            dir.display()
        ));
    }
    // Said and no more: most hosts that ran such a release have a folder of
    // this kind, and a stop for each would hold the way back up on all of
    // them. Two stop it, where adapter_spki of a factory whose files that
    // release pins is still set: it names their key, and the release fails
    // its check after the swap; or the key does not read, and the release
    // writes over what may be the operator's.
    if older && to >= version(TAKES_PAIRS.0)? && to < version(TAKES_PAIRS.1)? {
        let settings = loaded.as_ref().ok().map(|s| &s.settings);
        match crate::adapter::unnamed_pairs(l, settings) {
            Ok(folders) => {
                for (factory, folder) in &folders {
                    let at = folder.display();
                    let mv = format!("sudo mv {at} /root/{factory}-client-files");
                    let named = settings.map(|s| crate::adapter::key_named(r, s, factory, folder));
                    let held = match named {
                        Some(Ok(true)) if to >= version(PINS_ONCE)? => Some(format!(
                            "still names the key in {at}, and {tag} fails its check on that"
                        )),
                        Some(Err(e)) => Some(format!(
                            "is still set, the key in {at} could not be read ({e}), and {tag} \
                             can write over the files there"
                        )),
                        _ => None,
                    };
                    if let Some(held) = held {
                        return Err(format!(
                            "adapter_spki of {factory} {held}: move the folder away: {mv}. Then \
                             run the upgrade again; nothing was changed"
                        ));
                    }
                    let unknown = if settings.is_some() {
                        ""
                    } else {
                        ". The settings do not read, so whether adapter_spki still names their \
                         key is not known"
                    };
                    say(&format!(
                        "{at}: no adapter_client_cert of the settings names a certificate for \
                         {factory}, and {tag} can replace or delete these files. If one of them \
                         is yours, move the folder away: {mv}{unknown}"
                    ));
                }
            }
            Err(e) => say(&format!(
                "{tag} can replace or delete client files that no setting names, and whether \
                 any stand here is not known: {e}"
            )),
        }
    }
    let runs = loaded.as_ref().map(|s| check::running(l, &s.settings));
    timers_run(r, &runs.unwrap_or_else(|_| ENABLE.to_vec()))?;
    let arch = provision::layout::arch(&output(
        r,
        "the architecture",
        "uname",
        &strs(&["-m"]),
        &[],
    )?)?;

    let work = work_folder(l);
    let new = work.join("new");
    let tarball = work.join(provision::layout::tarball(&tag, arch));
    run_steps(
        r,
        &[
            // An upgrade that stopped after its unpack leaves its release
            // here, and the skills are copied as a whole directory: a file
            // left from that release would be installed with this one.
            Step::new(
                "clear what an earlier upgrade left",
                "rm",
                vec!["-rf".into(), path(&work)],
            ),
            Step::new(
                "a directory for the release",
                "install",
                vec![
                    "-d".into(),
                    "-m".into(),
                    "0700".into(),
                    new.display().to_string(),
                ],
            ),
        ],
        say,
    )?;
    let mark = records_mark(l);
    std::fs::write(&mark, "").map_err(|e| format!("{}: {e}", mark.display()))?;
    say(&format!("download {tag} for {arch}"));
    provision::layout::download(r, &tag, &provision::layout::files(&tag, arch), &work)
        .and_then(|()| release::sum_holds(&work, &tag, arch))
        .map_err(|e| format!("download {tag} for {arch}: {e}"))?;
    verify(&work, &tag, arch)?;
    // The walk reads the tarball only after the sum and the signature
    // checks above, streaming each member onto the disk of the folder
    // this run cleared and made: the plain root-run tar is gone.
    say("unpack it");
    let top = provision::layout::release_is_new(&tag).then(|| provision::layout::top_folder(&tag));
    unpack_release(&tarball, top.as_deref(), &new)
        .map_err(|e| format!("{e}; nothing was changed"))?;
    // The new release judges the settings as the rewrite leaves them.
    let check_settings = vec![
        "settings".to_owned(),
        "check".to_owned(),
        "--repo".to_owned(),
        pending.copy.0.display().to_string(),
    ];
    let at = members_of(&new, &tag).map_err(|e| format!("{e}; nothing was changed"))?;
    let program = unpacked_program(l, &at)?;
    let checked = r.ask(&program, &check_settings);
    match checked {
        // Its notes, such as a plugin whose repository gave no answer.
        Ok(o) if o.ok() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .for_each(|l| say(l.strip_prefix("industry: ").unwrap_or(l))),
        // Each line the new release's check refused for is said, such as a
        // factory whose tehas tag is below the lowest it manages.
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let said: Vec<&str> = o
                .stderr
                .lines()
                .chain(stdout.lines())
                .filter(|l| !l.trim().is_empty())
                .collect();
            return Err(format!(
                "{tag} refuses the settings in {}; nothing was changed{}",
                dir.display(),
                said.iter().map(|l| format!("\n  {l}")).collect::<String>()
            ));
        }
        Err(e) => {
            return Err(format!(
                "{tag}'s settings check did not run on {}: {e}; nothing was changed",
                dir.display()
            ));
        }
    }
    // The rest needs the settings read: the workshop, the skills
    // repositories and the check after the swap. Settings only the new
    // release reads are its own program's to finish with, from here on:
    // the release is the one checked by its sum and signature above, and
    // its check has passed.
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(_) => {
            drop(pending);
            old_secret_names(r, l, &tag, say)?;
            only.hands_over();
            return hand_over(r, l, &new, &tag, current, say);
        }
    };
    finish(
        r,
        l,
        &dir,
        &pending,
        &loaded.settings,
        &tag,
        current,
        Rollback::Here,
        say,
    )
}

/// The name of the hand-over entry, `industry upgrade --continue vX.Y.Z`:
/// what a release runs its successor's program with when it cannot read
/// the settings that program has checked. The version is the release the
/// host ran before, the one a rollback puts back.
pub const CONTINUE: &str = "--continue";

/// How long the new release's program may take to finish an upgrade: the
/// skills repositories, the swap and the units, each at most a run's
/// bound, then the workshop's bring-up at its own.
const HAND_OVER_BOUND: Duration = Duration::from_secs(2 * 60 * 60 + BRING_UP_BOUND.as_secs());

/// The rest of the upgrade run by `tag`'s own program, unpacked in `new`.
/// Nothing was changed on the host before this: a refusal of the new
/// program's is the host as it was, a failure after its swap is its own
/// rollback's to say. The project of this run goes with it: this program
/// could not read `[backend] project`, so a `--project` given here is the
/// only project it knows. A program ended at [`HAND_OVER_BOUND`] may have
/// been anywhere, its swap and its rollback too, so the words say what the
/// host may be left with and how to finish.
fn hand_over<R: Runner>(
    r: &R,
    l: &Layout,
    new: &Path,
    tag: &str,
    current: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    say(&format!(
        "{tag} reads the settings and this release does not: {tag}'s own program finishes \
         the upgrade"
    ));
    let at = members_of(new, tag)?;
    let program = unpacked_program(l, &at)?;
    let mut args = strs(&["upgrade", CONTINUE, &format!("v{current}")]);
    if let Some(p) = r.project() {
        args.extend(strs(&["--project", p]));
    }
    match r.run_env_within(&program, &args, &[], HAND_OVER_BOUND) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(format!(
            "{tag}'s own program did not finish the upgrade: {}; what it said is above",
            o.failure()
        )),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => Err(format!(
            "{tag}'s own program did not finish the upgrade within {} hours and was ended: {e}\n\
             the host may be half swapped: some programs in {bin} may be {tag}'s and others \
             v{current}'s, with what was there before kept beside them as .prev, and its \
             units may be stopped\n\
             to finish: if {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` \
             it; then run sudo industry upgrade --version {tag} --force, which finishes the \
             upgrade from whichever industry program is in place, and sudo industry doctor \
             to see what runs",
            HAND_OVER_BOUND.as_secs() / 3600,
            bin = l.bin().display(),
        )),
        Err(e) => Err(format!(
            "{tag}'s own program did not finish the upgrade: {e}; what it said is above"
        )),
    }
}

/// The work folder of an upgrade: the release's download, unpacked in
/// `new` beside it, and the skills repositories' copies.
fn work_folder(l: &Layout) -> std::path::PathBuf {
    l.upgrade().join("release")
}

/// Unpack the verified tarball `tarball` into `new` through the shared
/// walk, writing each member to disk as it is read: never the whole
/// package in memory, never a member held whole past its own buffer.
/// Only the root-owned work folder this run cleared and made (`new`,
/// 0700, root's alone) is written, only regular files and directories
/// are ever written, a name that stands already is refused rather than
/// written through (the walk opens with exclusive create), directories
/// go in with the host's own mode 0755, and a file goes in at
/// [`unpacked_mode`] of its header's mode: 0755 when the tarball gives it
/// an execute bit, else 0644. The release's own program runs from here,
/// for its settings check and for a hand-over, before the swap's
/// `install -m 0755` puts the programs in place.
/// `top` is [`provision::layout::top_folder`] of the tag when the
/// package has its one top folder, None for the flat shape.
fn unpack_release(tarball: &Path, top: Option<&str>, new: &Path) -> Result<(), String> {
    use std::io::BufReader;
    let file = std::fs::File::open(tarball).map_err(|e| format!("{tarball:?}: {e}"))?;
    // A folder the walk makes is written by its owner alone, the folders
    // above it too: a release must not lean on the umask.
    let made = files::make_open_folders;
    let shown = tarball.display().to_string();
    provision::layout::walk_release(
        BufReader::new(file),
        &shown,
        top,
        |e| -> Result<(), provision::layout::EntryRefusal> {
            let at = new.join(e.path);
            let say = |e: std::io::Error| format!("{}: {e}", at.display());
            if e.dir {
                made(&at).map_err(|e| provision::layout::EntryRefusal::Say(say(e)))?;
                return Ok(());
            }
            if let Some(p) = at.parent() {
                made(p).map_err(|e| provision::layout::EntryRefusal::Say(say(e)))?;
            }
            let mut out = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&at)
            {
                Ok(f) => f,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(provision::layout::EntryRefusal::Say(format!(
                        "{shown}: {} stands already: the release writes no member \
                         through a name that exists",
                        at.display()
                    )));
                }
                Err(err) => return Err(provision::layout::EntryRefusal::Say(say(err))),
            };
            std::io::copy(e.bytes, &mut out)
                .map_err(provision::layout::EntryRefusal::Unreadable)?;
            out.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(unpacked_mode(
                e.mode,
            )))
            .map_err(|e| provision::layout::EntryRefusal::Say(say(e)))?;
            Ok(())
        },
    )
}

/// The mode an unpacked file is written at, from the permission bits its
/// tar header gives: 0755 when any execute bit is set, else 0644. Never
/// setuid, setgid or sticky, and never written by the group or others,
/// whatever the tarball says: only the execute bits are carried.
fn unpacked_mode(given: u32) -> u32 {
    if given & 0o111 != 0 { 0o755 } else { 0o644 }
}

/// What standing the pinned adapter program before the fetch added: a
/// refusal before the swap takes it back the way the other refusals
/// before the swap take their work back. The placing reads the release's
/// own tar and never writes the programs folder, so taking away removes
/// only a folder this run stood where none stood before.
#[derive(Default)]
struct TakesBack {
    /// The pinned program folder, when this run made it where none stood.
    made_dir: Option<std::path::PathBuf>,
}

impl TakesBack {
    fn done(&mut self) {
        self.made_dir = None;
    }
}

impl Drop for TakesBack {
    fn drop(&mut self) {
        if let Some(dir) = &self.made_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Whether an upgrade is under way, or ended without its release in place:
/// what it unpacked is there until its check has passed. A 2.0 program, which
/// drives the upgrade to this release, unpacks in the home folder.
pub(crate) fn under_way(l: &Layout) -> bool {
    work_folder(l).exists() || l.home().join("upgrade").exists()
}

/// An upgrade whose swap began and did not end: the release it puts in
/// place, the version before it, and the SHA-256 of its `industry`. Its
/// record stands from the copies kept as `.prev` to a check that
/// passed or a rollback that is whole. While it stands those copies are the
/// only ones of the release before, and no run writes over them.
struct Cut {
    tag: String,
    from: String,
    sum: String,
}

fn cut_file(l: &Layout) -> std::path::PathBuf {
    l.upgrade().join("cut")
}

/// What this release leaves in the work folder it makes. An unpacked
/// release beside it was swapped only where the record says so.
fn records_mark(l: &Layout) -> std::path::PathBuf {
    work_folder(l).join("records-its-swap")
}

fn sum_of(p: &Path) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    Some(crate::adapter::sha256_hex(&bytes))
}

/// The kept `industry` as it stands on the disk: its inode, its size and
/// when it was last changed, which no copy brings along.
fn kept_as(l: &Layout) -> String {
    use std::os::unix::fs::MetadataExt;
    let kept = std::fs::metadata(prev(&l.bin().join("industry")));
    kept.map_or_else(
        |_| "none".to_owned(),
        |m| format!("{}.{}.{}.{}", m.ino(), m.size(), m.ctime(), m.ctime_nsec()),
    )
}

/// The record as it was written, and the kept `industry` it goes with.
fn written(l: &Layout) -> Option<(Cut, String)> {
    let text = std::fs::read_to_string(cut_file(l)).ok()?;
    let mut words = text.split_whitespace().map(str::to_owned);
    let cut = Cut {
        tag: words.next()?,
        from: words.next()?,
        sum: words.next()?,
    };
    Some((cut, words.next()?))
}

/// The record, while it is of this host: the `industry` in place is the new
/// one it names, or the one kept before it. An older release knows no
/// record and leaves it on its way back and up again: another program there,
/// or a kept `industry` written since, makes it an old one.
fn recorded(l: &Layout) -> Option<Cut> {
    let (cut, kept) = written(l)?;
    let industry = l.bin().join("industry");
    if kept != kept_as(l) {
        return None;
    }
    let here = sum_of(&industry)?;
    (here == cut.sum || sum_of(&prev(&industry)).as_ref() == Some(&here)).then_some(cut)
}

/// Whether an upgrade to `tag` by a release that writes no record was cut:
/// its unpacked `industry` is the one in place.
fn cut_unrecorded(l: &Layout, tag: &str) -> bool {
    !records_mark(l).exists()
        && members_of(&work_folder(l).join("new"), tag).is_ok_and(|at| {
            let new = sum_of(&at.programs.join("industry"));
            new.is_some() && new == sum_of(&l.bin().join("industry"))
        })
}

/// The cut upgrade of this host, if there is one. One of a release that
/// writes no record is recorded here, before the run clears the only trace
/// of it; the version before is asked of the `industry` kept.
fn cut<R: Runner>(r: &R, l: &Layout, current: &str) -> Result<Option<Cut>, String> {
    let tag = format!("v{current}");
    if let Some(cut) = recorded(l) {
        return Ok(Some(cut));
    }
    if !cut_unrecorded(l, &tag) {
        return Ok(None);
    }
    let industry = l.bin().join("industry");
    let said = r.ask(&path(&prev(&industry)), &strs(&["version"]));
    let said = said.ok().filter(|o| o.ok()).map(|o| o.stdout);
    let said = String::from_utf8(said.unwrap_or_default()).unwrap_or_default();
    let from = said.trim();
    let (Ok(_), Some(sum)) = (version(from), sum_of(&industry)) else {
        return Ok(None);
    };
    let from = from.strip_prefix('v').unwrap_or(from).to_owned();
    let cut = Cut { tag, from, sum };
    record(l, &cut).map_err(|e| format!("{e}; nothing was changed"))?;
    Ok(Some(cut))
}

/// Writes the record whole: beside its place, to the disk, then renamed.
fn record(l: &Layout, cut: &Cut) -> Result<(), String> {
    use std::io::Write;
    let (at, dir) = (cut_file(l), l.upgrade());
    let fresh = at.with_extension("new");
    root_only(&dir)?;
    std::fs::File::create(&fresh)
        .and_then(|mut f| {
            writeln!(f, "{} {} {} {}", cut.tag, cut.from, cut.sum, kept_as(l))?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&fresh, &at))
        .and_then(|()| std::fs::File::open(&dir)?.sync_all())
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Takes the record away: the host is whole, on the one release or the other.
fn whole(l: &Layout, say: &mut impl FnMut(&str)) {
    if let Err(e) = std::fs::remove_file(cut_file(l))
        && e.kind() != io::ErrorKind::NotFound
    {
        say(&format!("{}: {e}; take it away", cut_file(l).display()));
    }
}

/// What `industry doctor`, of the release `own`, says of an upgrade that
/// did not finish: the programs still as they were before it, and the
/// command.
pub fn unfinished(l: &Layout, own: &str) -> Option<String> {
    let old = |p: &&str| {
        let at = l.bin().join(p);
        sum_of(&at).is_some_and(|s| sum_of(&prev(&at)) == Some(s))
    };
    let left: Vec<&str> = programs().ok()?.into_iter().filter(old).collect();
    let tag = match recorded(l) {
        Some(cut) => cut.tag,
        None if cut_unrecorded(l, own) => own.to_owned(),
        None => return perhaps_unfinished(l, &left),
    };
    let which = if left.is_empty() {
        String::new()
    } else {
        format!(" (still as before it: {})", left.join(", "))
    };
    Some(format!(
        "the upgrade to {tag} did not finish{which}: unless it still runs, \
         sudo industry upgrade --version {tag} finishes it"
    ))
}

/// The record's new `industry` is in place and its kept one was changed
/// since, by a `chmod` or a restore: the programs `left` as they were tell a
/// cut upgrade from an old record. A program that is byte for byte the same
/// in both releases counts as left too, so an old record can say this of a
/// host that is whole: hence "may".
fn perhaps_unfinished(l: &Layout, left: &[&str]) -> Option<String> {
    let (cut, _) = written(l)?;
    let bin = l.bin();
    if left.is_empty() || left.contains(&"industry") || sum_of(&bin.join("industry"))? != cut.sum {
        return None;
    }
    Some(format!(
        "the upgrade to {tag} may not have finished (still as before it: {}), and industry.prev \
         was changed since: copy the .prev files in {} away, then sudo industry upgrade \
         --version {tag} --force finishes it and writes over them",
        left.join(", "),
        bin.display(),
        tag = cut.tag
    ))
}

/// A folder only root can change, made if it is not there: the upgrade's
/// own, and in it the copy a root-run `industry settings check` judges.
/// The host layout's ([`provision::layout::root_only`]), which root's
/// loads of the settings use too.
pub use provision::layout::root_only;

/// Where the members of an unpacked release stand: the judge is asked
/// once, here, and every host read of an unpacked release goes through
/// this answer, so the flat roads of a 2.1 hand and the new roads ride
/// the same code and hear the judge's word one time. The base folder,
/// the folder the programs stand in, the skills folder, and the adapter
/// folder a new-shape release carries beside them.
struct Members {
    base: std::path::PathBuf,
    programs: std::path::PathBuf,
    skills: std::path::PathBuf,
    /// The adapter folder a new-shape package carries beside its `bin`,
    /// `None` where the release carries its adapter files as the one flat
    /// tar instead.
    adapter: Option<std::path::PathBuf>,
}

fn members_of(new: &Path, tag: &str) -> Result<Members, String> {
    let (base, programs, adapter) = match provision::layout::judge_unpacked(new, tag)? {
        provision::layout::Unpacked::Flat => (new.to_owned(), new.to_owned(), None),
        provision::layout::Unpacked::New => {
            let base = new.join(provision::layout::top_folder(tag));
            (base.clone(), base.join("bin"), Some(base.join("adapter")))
        }
    };
    Ok(Members {
        skills: base.join("skills"),
        programs,
        adapter,
        base,
    })
}

/// The installer folder a new-shape release's adapter folder stands at:
/// the folder in the package, its place beside the adapter's other
/// folders, and whether a folder stood there before this run. Made
/// through a folder beside its place renamed in, so a put that fails
/// halfway leaves the folder that stood untouched.
struct Installer {
    package: std::path::PathBuf,
    installed: std::path::PathBuf,
    stood: bool,
}

/// The program of an unpacked release, on the judge's answer already
/// taken: its programs folder with `industry` on it, both shapes alike.
fn unpacked_at(at: &Members) -> std::path::PathBuf {
    at.programs.join("industry")
}

/// The path of the program unpacked in `new`, once it is shown that only
/// root can change it, right before root runs it
/// ([`provision::layout::roots_alone`]). The judge says where the program
/// stands, so the flat roads of a 2.1 hand and the new roads ride the
/// same code. A user who could rename or write
/// the program or a folder above it could put another program at that
/// path between the signature check and the run. The owner's half of the
/// rule needs root to be shown false, so the tests show the rest.
fn unpacked_program(l: &Layout, at: &Members) -> Result<String, String> {
    let program = unpacked_at(at);
    provision::layout::roots_alone(l, &program).map_err(|(at, why)| {
        format!(
            "{} {why}: root runs no program another user could change or move; \
             nothing was changed",
            at.display()
        )
    })?;
    Ok(path(&program))
}

/// Whether `exe`, the program running, is the one an upgrade unpacked at
/// `unpacked`: the same file, both resolved. Either missing is no.
fn unpacked_here(exe: &Path, unpacked: &Path) -> bool {
    match (std::fs::canonicalize(exe), std::fs::canonicalize(unpacked)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// `industry upgrade --continue FROM`, run by the release before as
/// [`hand_over`] says: this program is `tag`, unpacked in the upgrade's
/// work folder, its sum, signature and settings check passed. It reads
/// the settings itself and does the rest as [`run`] would: the skills
/// repositories, the rewrite, the swap, the units and the workshop. `exe`
/// is the program running; anywhere but the work folder the entry is
/// refused before it reads anything, as it is with a `from` that is not
/// a version. A rollback puts `from`'s programs back, which cannot read
/// these settings: the error says what the host is left with.
pub fn carry_on<R: HostRunner>(
    r: &R,
    l: &Layout,
    exe: &Path,
    tag: &str,
    from: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let new = work_folder(l).join("new");
    // The judge admits the running program at either place: the flat
    // `new/industry` a 2.1 host's hand leaves, and the `new/<top>/bin`
    // program of a new-shape run. Both shapes at once, and neither, are
    // refused by name before anything is read.
    let at = members_of(&new, tag)?;
    let program = unpacked_at(&at);
    if !unpacked_here(exe, &program) {
        return Err(format!(
            "upgrade {CONTINUE} is run by an upgrade alone, as the program it unpacked in {}; \
             nothing was changed",
            new.display()
        ));
    }
    version(from).map_err(|e| format!("upgrade {CONTINUE}: {e}; nothing was changed"))?;
    let current = from.strip_prefix('v').unwrap_or(from);
    let a = provision::layout::load(l)?.ok_or("init has not run on this host")?;
    let _only = Only::handed(l)?;
    let dir = settings_phase::settings_dir(l, &a);
    let pending = plan_rewrite(r, l, &dir)?;
    let loaded = settings_phase::load(l, &pending.copy.0).map_err(|e| {
        format!(
            "{tag} cannot read the settings in {} it checked: {e}; nothing was changed",
            dir.display()
        )
    })?;
    let s = &loaded.settings;
    let tokens = creds::read(r, l, &creds::layer(None))?;
    let refused = settings::refused_secrets(&tokens);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    a_key_is_read(&tokens)?;
    timers_run(r, &check::running(l, s))?;
    finish(
        r,
        l,
        &dir,
        &pending,
        s,
        tag,
        current,
        Rollback::CannotRead,
        say,
    )
}

/// What the release a rollback puts back makes of the settings.
#[derive(Clone, Copy, PartialEq)]
enum Rollback {
    /// It is the program running, which read them.
    Here,
    /// It handed the upgrade over because it cannot read them.
    CannotRead,
}

/// The upgrade from the release unpacked in the work folder, once every
/// check before the download has passed: the skills repositories, the
/// rewrite, the swap, the units and the workshop, with the rollback.
/// Each skills repository is read by the asking: as a stranger where it
/// is shown, else with the one files token minted for that repository
/// alone. Where a cut upgrade is recorded ([`Cut`]), its `.prev` copies say
/// what the host had before it, and a rollback goes to them.
#[allow(clippy::too_many_arguments)]
fn finish<R: HostRunner>(
    r: &R,
    l: &Layout,
    dir: &Path,
    pending: &Pending,
    s: &settings::Settings,
    tag: &str,
    current: &str,
    back: Rollback,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let work = work_folder(l);
    let new = work.join("new");
    let bin = l.bin();
    // The judge says where this release's members stand; everything below
    // reads the unpacked release from there.
    let at = members_of(&new, tag).map_err(|e| format!("{e}; nothing was changed"))?;
    // The adapter folder a new-shape package carries stands as the
    // installer folder of its own tag, made beside its place and renamed
    // in before the units step: the new release's own init reads the
    // adapter files from there before any flat tar in the programs
    // folder. A rollback takes away a folder this run made and puts back
    // the one that stood; after a good settle it stays, for the new
    // release's own init is the one that reads it and takes it away once
    // the folder of its pin answers. The old release's pinned folders
    // stay: this run writes none of them directly.
    let mut installer = at.adapter.as_ref().map(|package| {
        let installed = crate::adapter::program_dir(l, tag);
        Installer {
            package: package.clone(),
            installed,
            // Read for real just before the swap below, where the keeping
            // of that folder is decided.
            stood: false,
        }
    });
    // Armed until the swap begins: a refusal before it takes back what the placing added.
    let mut take = TakesBack::default();
    let fetched = if s.skills.is_empty() {
        Vec::new()
    } else {
        // The asking reads a hidden repository on the child of the
        // adapter program the pin names: stand that folder up from the
        // release's own tar through the checks of `place_program` before
        // the reading. Where it already answers the pin, nothing moves.
        // With no tar in the package the child answers the pin or the
        // asking refuses it, and `place_program` says which.
        let pin = crate::adapter::parse_pin(crate::adapter::ADAPTER_PIN)
            .map_err(|e| format!("{e}; nothing was changed"))?;
        let dir = crate::adapter::program_dir(l, &pin.tag);
        if !crate::adapter::folder_holds(&dir, &pin) {
            // Only a folder this run made where none stood goes back.
            let stood = dir.exists();
            // The new shape hands the folder the package carries beside
            // its programs; the flat shape, the one tar at its top.
            let folder = at
                .adapter
                .as_ref()
                .filter(|d| d.is_dir())
                .map(|d| d.as_path());
            let tar = at.base.join(crate::adapter::ADAPTER_FILES);
            let src = folder.or_else(|| tar.is_file().then_some(tar.as_path()));
            let made =
                crate::adapter::place_program(l, &pin, src, Some(&format!("v{current}")), say)
                    .map_err(|e| format!("{e}; nothing was changed"))?;
            take.made_dir = (!stood && made).then_some(dir);
        }
        // Each repository is read by the asking, its own site opened
        // for it alone; the checks refuse the run before anything on
        // this host changes.
        let fetched = skill_repos::fetch(r, &s.skills, &work.join("repos"), say, &mut |repo| {
            r.release_site(repo).map_err(|e| match back {
                Rollback::Here => String::from(e),
                // The release before this one is still in place, and its
                // gateway gives no token for a repository that is not public.
                Rollback::CannotRead => format!(
                    "{e}\nwhere {repo} is not public, v{current} gives {tag} no token for it: \
                     take its [[skills]] entry out of industry.toml, upgrade, put it back, and \
                     once the settings are pulled run sudo industry upgrade --version {tag}, \
                     which puts {tag} in place again with the skills"
                ),
            })
        })
        .map_err(|e| format!("{e}\nnothing was changed"))?;
        let release = skill_repos::release_skills(&at.skills)
            .map_err(|e| format!("{tag}'s skills: {e}\nnothing was changed"))?;
        let clashes = skill_repos::clashes(&release, &fetched);
        if !clashes.is_empty() {
            return Err(format!("{}\nnothing was changed", clashes.join("\n")));
        }
        let installed: Vec<_> = fetched.iter().map(|f| f.installed.clone()).collect();
        let record = work.join(settings::SKILL_REPOS_FILE);
        std::fs::write(&record, settings::skill_repos_text(&installed))
            .map_err(|e| format!("{}: {e}\nnothing was changed", record.display()))?;
        fetched
    };
    let older = version(tag)? < version(current)?;
    let mut added =
        added_programs(&at.programs, older).map_err(|e| format!("{e}; nothing was changed"))?;
    // Forward a release has every program named here, so one that is
    // missing there stops the swap.
    let out = if older {
        left_out(&mut added, &at.programs)
    } else {
        Vec::new()
    };
    let cut = recorded(l);
    let already_kept = cut.is_some();
    // The adapter folder kept is that of the tag the cut run put in place.
    let same_tag = cut.as_ref().is_some_and(|c| c.tag == tag);
    let before = cut.map_or_else(|| current.to_owned(), |c| c.from);
    let had = |p: &Path| {
        if already_kept { prev(p) } else { p.to_owned() }
    };
    let kept = Kept {
        added: added_known()
            .map_err(|e| format!("{e}; nothing was changed"))?
            .into_iter()
            .map(str::to_owned)
            .chain(added.iter().cloned())
            .fold(Vec::new(), |mut v, p| {
                if !v.contains(&p) && had(&bin.join(&p)).is_file() {
                    v.push(p);
                }
                v
            }),
        skills: had(&l.skills()).is_dir(),
    };
    // No run of `workshop create` stands across the swap: one of this release
    // would else go on in the container beside the next one's.
    let mut alone = match s.workshop {
        Some(_) => {
            let held = service_containers::workshop::alone(l, "upgrade");
            Some(held.map_err(|(Stop::Settings(e) | Stop::Failed(e))| e)?)
        }
        None => None,
    };
    // The release to come needs it, and here nothing is replaced yet.
    if !older && s.workshop.is_some() {
        service_containers::nftables_first(r, say)
            .map_err(|e| format!("{e}; this run changed nothing on the host"))?;
    }
    // Once a program of the older release is in place, a cut leaves the rest to
    // it, so what it does not know goes before.
    let out_first = s.workshop.is_some()
        && older
        && leaves_the_sockets(current, tag)?
        && service_containers::workshop::has_container(r).map_err(|e| {
            format!(
                "cannot tell whether the workshop's container is here: {e}; this run changed \
                 nothing on the host"
            )
        })?;
    let reads = older && leaves_the_reads(current, tag)? && service_containers::reads_are_here(l);
    // Asked once it failed: a run may fail before it led anything back, and one
    // that was cut off may have led some before this one began.
    let reads_led = || match reads {
        true => reads_led(&service_containers::reads_led_back(l)),
        false => String::new(),
    };
    // Every gate that refuses has passed: only now are the settings and the
    // secrets rewritten, the old names of the app's secrets first.
    old_secret_names(r, l, tag, say)?;
    apply_rewrite(r, l, dir, pending, alone.as_ref(), say)?;
    // What stands at the installer place decides its keeping in the swap.
    // The placing above may have stood that very folder in this very run
    // (the old pin's tag equal to the tag being installed), so `stood` is
    // read right here, just before the swap is made, and not before the
    // placing had its turn.
    if let Some(i) = installer.as_mut() {
        let aside = prev(&i.installed);
        if !same_tag && !i.installed.exists() && aside.exists() {
            // A run cut between its keeping and its record left it there,
            // and it is the only one.
            std::fs::rename(&aside, &i.installed)
                .map_err(|e| format!("{}: {e}; nothing was changed", aside.display()))?;
        }
        i.stood = if same_tag {
            prev(&i.installed).exists()
        } else {
            i.installed.exists()
        };
    }
    let (mut keep, mut put) = swap(l, &at, tag, &kept, &added, installer.as_ref());
    let folder = installer.as_ref().map(|i| &i.installed);
    if same_tag {
        // The run before may have put its adapter folder in place, and the
        // rename below lands on no folder that holds files.
        let what = "clear the adapter folder of the run that was cut";
        let clear = |at: &std::path::PathBuf| Step::new(what, "rm", vec!["-rf".into(), path(at)]);
        keep = folder.map(clear).into_iter().collect();
    } else if already_kept {
        // The adapter folder's own keeping, two steps at the end, is left.
        let of_folder = installer.as_ref().is_some_and(|i| i.stood);
        keep.drain(..keep.len() - if of_folder { 2 } else { 0 });
    } else {
        // A copy left from before, of what this host no longer has, would
        // read as kept by this run once it is cut.
        let programs = added.iter().map(|p| bin.join(p));
        let old = programs.chain([l.skills()]);
        let old = old.filter(|at| !at.exists() && prev(at).exists());
        let mut args: Vec<String> = old.map(|at| path(&prev(&at))).collect();
        if !args.is_empty() {
            args.insert(0, "-rf".into());
            keep.push(Step::new("clear copies of what is not here", "rm", args));
        }
        let disk = vec!["-f".into(), path(&bin)];
        keep.push(Step::new("write the copies to the disk", "sync", disk));
    }
    // In the same list as the release's skills, after them: the release's
    // copy clears the directory, and a failure here puts the old skills,
    // these among them, back from skills.prev.
    put.extend(skill_repos::install_steps(
        &fetched,
        &l.skills(),
        &work.join(settings::SKILL_REPOS_FILE),
    ));
    // A copy that fails here has changed nothing in use, so nothing goes
    // back: a rollback would put a partial copy over what works.
    if let Err(e) = run_steps(r, &keep, say) {
        // A copy cut short, as by a full disk, takes room that the host needs.
        let programs = PROGRAMS.iter().copied();
        let programs = programs.chain(kept.added.iter().map(String::as_str));
        let mut left = vec!["-f".to_owned()];
        left.extend(programs.map(|p| fresh(&prev(&bin.join(p)))));
        let _ = r.ask("rm", &left);
        return Err(format!("{e}; nothing was changed"));
    }
    // The swap has begun: the placed program stands with the release now.
    take.done();
    let swapped = sum_of(&unpacked_at(&at))
        .ok_or_else(|| format!("{tag}'s industry cannot be read"))
        .and_then(|sum| {
            let (tag, from) = (tag.to_owned(), before.clone());
            record(l, &Cut { tag, from, sum })
        })
        .and_then(|()| match reads {
            true => reads_out(r, l, say),
            false => Ok(()),
        })
        .and_then(|()| match out_first {
            true => sockets_out(r, s, tag, say),
            false => Ok(()),
        })
        .and_then(|()| run_steps(r, &put, say));
    let stopped = match out_first {
        true => "\nthe workshop may be stopped until the upgrade has gone through",
        false => "",
    };
    if let Err(e) = swapped {
        // Halfway is worse than either release: the old ones go back.
        restore(r, l, &kept, &added, installer.as_ref(), say)
            .map_err(|again| format!("{again}{stopped}"))?;
        whole(l, say);
        let mut failed = format!("{e}; v{before} is back in place{}", reads_led());
        if out_first {
            failed.push_str(&started_again(r, l, s, dir, &mut alone, say));
        }
        return Err(failed);
    }
    let mut enabled = Vec::new();
    // The release this program is of.
    let own = match back {
        Rollback::Here => current,
        Rollback::CannotRead => tag,
    };
    let is_own = |v: &str| version(v).ok() == version(own).ok();
    match settle(r, l, s, (is_own(tag), out_first), Some(&mut enabled), say) {
        Ok(()) => {
            // The check passed on the program folder the new release's
            // adapter files made: the release's copy beside the programs
            // has nothing left to do.
            let _ = r.ask(
                "rm",
                &[
                    "-f".to_owned(),
                    path(&l.bin().join(crate::adapter::ADAPTER_FILES)),
                ],
            );
            // The installer folder this run stood keeps its files for the
            // new release's own init, which reads the adapter files from
            // it to stand the folder of its pin. This run is the OLD
            // program: it cannot know the new release's pin, and a sweep
            // here would take the very folder the units run on when the
            // new release pins a factory of its own name. The sweep
            // belongs to the one who knows both folders, the new program
            // at the end of its sync. The upgrade keeps nothing but the
            // removal of its `.prev`, the copy the swap made of a folder
            // that stood before it.
            if let Some(i) = installer.as_ref().filter(|i| i.stood) {
                let _ = r.ask(
                    "rm",
                    &["-rf".to_owned(), format!("{}.prev", i.installed.display())],
                );
            }
            // With the workshop stopped the upgrade is not whole yet: cut from
            // here on, the record has the doctor name it until its create ran.
            if !out_first {
                whole(l, say);
                take_away_left_out(r, l, tag, &out, say);
            }
            let _ = r.ask("rm", &["-rf".to_owned(), path(&work)]);
            say(&format!("upgraded to {tag}"));
            if fetched.is_empty() {
                if !skill_repos::installed(&l.skills()).is_empty() {
                    say(
                        "no skills repositories in the settings: only the release's skills are in place",
                    );
                }
            } else {
                skill_repos::put_lines(&fetched).iter().for_each(|l| say(l));
            }
            // The switch is certain here: the host's adapter hosts, which
            // a release before them does not use, stop now and not before.
            let leaves = leaves_the_adapter_hosts(current, tag)?;
            let why = format!("{tag} does not use the adapter host");
            let mut left = Vec::new();
            if leaves {
                for unit in crate::adapter::host_units(l) {
                    let off = argv_owners::systemd_argv("disable", &["--now"], &unit);
                    say(&format!("stop and disable {unit}: {why}"));
                    let failed = match r.ask(off[0], &strs(&off[1..])) {
                        Ok(o) if o.ok() => continue,
                        Ok(o) => o.failure(),
                        Err(e) => e.to_string(),
                    };
                    left.push((
                        format!("{unit}: {failed}"),
                        format!("sudo {}", off.join(" ")),
                    ));
                }
            }
            // A failure that ran out its bound says the bring-up may still
            // be running or done, and names its unit to wait for or stop,
            // so the words here claim only that it did not report taking
            // the new release; a create run once the unit is gone settles
            // it either way, as it is safe to repeat.
            let take_out = older && !out_first;
            let brought = workshop(r, l, s, dir, take_out, &mut alone, say)
                .and_then(|brought| match brought {
                    // This run stopped the workshop, so nobody answers people.
                    Brought::Untold(e) if out_first => Err(e),
                    brought => Ok(brought),
                })
                .map_err(|e| {
                    format!(
                        "upgraded to {tag}, but the workshop's container did not report taking \
                         it: {}",
                        not_brought(r, &e)
                    )
                });
            if out_first {
                whole(l, say);
                take_away_left_out(r, l, tag, &out, say);
            }
            let mut failed = Vec::new();
            if !left.is_empty() {
                failed.push(hosts_left(tag, current, &left));
            }
            match brought {
                // The container's adapter hosts are its 2.2 workshop's until
                // the release's own create has taken the container.
                Ok(Brought::Taken) if leaves => {
                    let mut left = Vec::new();
                    let held = match alone {
                        Some(held) => Ok(held),
                        None => service_containers::workshop::in_turn(
                            l,
                            "upgrade",
                            service_containers::workshop::TURN,
                            say,
                        ),
                    };
                    match service_containers::workshop::adapter_hosts_down(r, &why) {
                        Ok(down) => {
                            for (unit, step) in down {
                                let done = match &held {
                                    Ok(_) => run_steps(r, &[step], say),
                                    Err(Stop::Settings(e) | Stop::Failed(e)) => Err(e.clone()),
                                };
                                if let Err(e) = done {
                                    left.push((e, in_container(r, &unit)));
                                }
                            }
                        }
                        Err(e) => {
                            let unread = format!("the container's rows do not read: {e}");
                            for (unit, stop) in unread_rows(r, l) {
                                let why = match unit {
                                    Some(u) => format!("{u}: {unread}"),
                                    None => unread.clone(),
                                };
                                left.push((why, stop));
                            }
                        }
                    }
                    if !left.is_empty() {
                        failed.push(hosts_left(tag, current, &left));
                    }
                }
                // A container that may stand is not one that is gone: its
                // adapter hosts may still run, and the release's own create
                // knows nothing of them, so the words name them.
                Ok(Brought::Untold(e)) if leaves => {
                    if let Some(run) = still_run(r, l, current, tag, &why) {
                        failed.push(format!(
                            "upgraded to {tag}, but whether the workshop's container is here \
                             could not be told: {e}{run}"
                        ));
                    }
                }
                Ok(_) => {}
                Err(mut e) => {
                    if leaves && let Some(run) = still_run(r, l, current, tag, &why) {
                        e.push_str(&run);
                    }
                    failed.push(e);
                }
            }
            if failed.is_empty() {
                Ok(())
            } else {
                Err(failed.join("\n"))
            }
        }
        Err(failed) => {
            let failed = format!("{failed}{}", reads_led());
            if let Some(line) = bridge_cause(&failed) {
                say(&line);
            }
            say(&format!("{tag} failed its check; putting v{before} back"));
            restore(r, l, &kept, &added, installer.as_ref(), say)
                .map_err(|e| format!("{failed}\nand putting it back: {e}{stopped}"))?;
            whole(l, say);
            // What the new release turned on goes off again: the old program
            // may not have what those units run.
            let off: Vec<Step> = enabled
                .iter()
                .map(|u| {
                    let off = argv_owners::systemd_argv("disable", &["--now"], u);
                    Step::new(
                        &format!("turn off {u}, which was off before"),
                        off[0],
                        strs(&off[1..]),
                    )
                })
                .collect();
            let _ = run_steps(r, &off, say);
            // Whether the host came back on the old release decides what a
            // person does next, so a second failure is said with the first.
            let settled = settle(r, l, s, (is_own(&before), out_first), None, say);
            let shop = match out_first {
                true => started_again(r, l, s, dir, &mut alone, say),
                false => String::new(),
            };
            match settled {
                Ok(()) => Err(format!("{failed}{shop}")),
                Err(again) if back == Rollback::CannotRead => Err(format!(
                    "{failed}\nv{before} is back in place, but its units did not come back:\n\
                     {again}\nv{before} cannot read the settings in {}, which only {tag} \
                     reads: the host stays without its units until the settings are put back \
                     to what v{before} read and sudo industry init --units-only runs, or the \
                     cause is fixed and the upgrade runs again",
                    dir.display()
                )),
                Err(again) => Err(format!(
                    "{failed}\nv{before} is back in place, but its units did not come back:\n\
                     {again}\nrun industry doctor{shop}"
                )),
            }
        }
    }
}

/// The cause of a failed check when it is the host's network and not the
/// release: a container on the bridge cannot reach a host no factory works
/// without. The release put back needs it as much, so the words say what
/// to open first before the upgrade runs again.
fn bridge_cause(failed: &str) -> Option<String> {
    let hosts = check::unreached_code_hosts(failed);
    if hosts.is_empty() {
        return None;
    }
    Some(format!(
        "the check needs {} reachable from a container on the host's bridge, and {}: \
         open first the host's firewall for the bridge's traffic out (with Docker on the host, \
         systemctl status industry-forward and iptables -S DOCKER-USER), then run the upgrade again",
        hosts.join(" and "),
        if hosts.len() == 1 {
            "it is not"
        } else {
            "they are not"
        }
    ))
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

fn prev(p: &Path) -> std::path::PathBuf {
    let mut name = p.file_name().unwrap_or_default().to_owned();
    name.push(".prev");
    p.with_file_name(name)
}

/// Where a program is written before it takes its place `at`.
fn fresh(at: &Path) -> String {
    format!("{}.new", at.display())
}

/// The steps that write programs to their places in `bin`, each named by its words,
/// from a file to its place, by `copy` and its options, which gives mode and owner.
/// Each is written beside its place and to the disk, and then renamed in: where the
/// power goes at any moment, each place holds the old program or the new one, whole.
/// Written straight to its place, `industry` was left empty by such a cut, and no
/// command could go on. One goes after the other, so that the disk needs room for one
/// program more and not for all; what an earlier run left beside a place goes first.
fn put_whole(
    bin: &Path,
    copy: &[&'static str],
    programs: &[(String, PathBuf, PathBuf)],
) -> Vec<Step> {
    let mut left = vec!["-f".to_owned()];
    left.extend(programs.iter().map(|(_, _, at)| fresh(at)));
    let mut steps = vec![Step::new("clear what a run before left", "rm", left)];
    for (what, from, at) in programs {
        let mut args: Vec<String> = copy[1..].iter().map(|a| (*a).to_owned()).collect();
        args.extend([path(from), fresh(at)]);
        steps.extend([
            Step::new(&format!("write {}", fresh(at)), copy[0], args),
            Step::new("write it to the disk", "sync", vec![fresh(at)]),
            Step::new(what, "mv", vec!["-f".into(), fresh(at), path(at)]),
        ]);
    }
    steps.push(Step::new(
        "write their folder to the disk",
        "sync",
        vec![path(bin)],
    ));
    steps
}

/// The step that writes the copy `made` of the folder `from` to the disk: each file
/// of it, and then each folder, so that the names in them are there too.
fn folder_to_disk(from: &Path, made: &str) -> Step {
    let made = Path::new(made);
    let members = adapter_members(from);
    let folders: std::collections::BTreeSet<&Path> =
        members.iter().flat_map(|m| m.ancestors().skip(1)).collect();
    let mut all: Vec<String> = members.iter().map(|m| path(&made.join(m))).collect();
    all.extend(
        folders
            .iter()
            .rev()
            .filter(|f| **f != Path::new(""))
            .map(|f| path(&made.join(f))),
    );
    all.push(path(made));
    Step::new("write it to the disk", "sync", all)
}

/// The step that writes the names in the folder that `at` stands in to the disk, once
/// `at` has taken its place there.
fn place_to_disk(at: &Path) -> Step {
    let folder = at.parent().unwrap_or(at);
    Step::new("write its place to the disk", "sync", vec![path(folder)])
}

/// The steps that keep what is there as `.prev`, and those that put the
/// release's programs, [`PROGRAMS`] and `added`, and its skills in place,
/// read from the folders the judge answered for the unpacked release. The
/// skills are replaced, not merged, so a skill or file the release dropped
/// does not stay.
fn swap(
    l: &Layout,
    at: &Members,
    tag: &str,
    kept: &Kept,
    added: &[String],
    installer: Option<&Installer>,
) -> (Vec<Step>, Vec<Step>) {
    let bin = l.bin();
    let skills = l.skills();
    let stood = PROGRAMS
        .iter()
        .copied()
        .chain(kept.added.iter().map(String::as_str));
    let mut keep = put_whole(
        &bin,
        &["cp", "-p"],
        &stood
            .map(|p| {
                (
                    format!("keep {p} as {p}.prev"),
                    bin.join(p),
                    prev(&bin.join(p)),
                )
            })
            .collect::<Vec<_>>(),
    );
    if kept.skills {
        keep.extend([
            Step::new(
                "clear the skills kept before",
                "rm",
                vec!["-rf".into(), path(&prev(&skills))],
            ),
            Step::new(
                "keep the skills as skills.prev",
                "cp",
                vec!["-a".into(), path(&skills), path(&prev(&skills))],
            ),
        ]);
    }
    let programs = PROGRAMS
        .iter()
        .copied()
        .chain(added.iter().map(String::as_str));
    let mut put = put_whole(
        &bin,
        &["install", "-m", "0755"],
        &programs
            .map(|p| {
                let what = format!("put {tag}'s {p} in place");
                (what, at.programs.join(p), bin.join(p))
            })
            .collect::<Vec<_>>(),
    );
    let parent = skills.parent().unwrap_or(&skills).to_owned();
    put.extend([
        Step::new(
            "a directory for the skills",
            "install",
            vec!["-d".into(), "-m".into(), "0755".into(), path(&parent)],
        ),
        Step::new("clear the skills", "rm", vec!["-rf".into(), path(&skills)]),
        Step::new(
            &format!("put {tag}'s skills in place"),
            "cp",
            vec!["-a".into(), path(&at.skills), path(&skills)],
        ),
        // They hold no program, so their folder alone is written out.
        Step::new(
            "write the skills' folder to the disk",
            "sync",
            vec![path(&skills)],
        ),
    ]);
    // The release's adapter folder, whole, at the installer place of its
    // own tag: made beside that place and renamed in, so a failure in the
    // putting leaves the folder that stood untouched. The keeping of that
    // folder travels with the other keeps, before the swap begins: a put
    // that then fails finds the way back whole, the folder in `.prev` and
    // nothing of ours standing at its place.
    if let Some(i) = installer {
        let fresh = format!("{}.new", i.installed.display());
        if i.stood {
            // A `.prev` left by a run that died would make the plain mv
            // take the folder INSIDE it, where the way back is wrong:
            // the place is cleared first, as the skills keep does its own.
            keep.push(Step::new(
                "clear the adapter kept before",
                "rm",
                vec!["-rf".into(), format!("{}.prev", i.installed.display())],
            ));
            keep.push(Step::new(
                "keep the adapter folder that stood",
                "mv",
                vec![
                    "-T".into(),
                    path(&i.installed),
                    format!("{}.prev", i.installed.display()),
                ],
            ));
        }
        // The adapter folders stand under one parent a host that never
        // saw the new shape never made: the steps make that parent first,
        // as the skills make their own. Without it the copy below cannot
        // create its destination, and an upgrade to a new-shape package
        // dies in the swap on a host that never installed one.
        put.push(Step::new(
            "a directory for the adapter folders",
            "install",
            vec![
                "-d".into(),
                "-m".into(),
                "0755".into(),
                path(i.installed.parent().unwrap_or(&i.installed)),
            ],
        ));
        put.push(Step::new(
            "clear the adapter folder left from before",
            "rm",
            vec!["-rf".into(), fresh.clone()],
        ));
        put.push(Step::new(
            &format!("make {tag}'s adapter folder beside its place"),
            "cp",
            vec!["-a".into(), path(&i.package), fresh.clone()],
        ));
        // The host's own walk keeps a member's execute bits and no other
        // special bit, but the folder the units run on may not end
        // unrunnable whatever the tarball said. Each member
        // that must run takes the executable end the program puts and the
        // pinned folder take, after the copy and before the rename; the
        // data files keep the mode of the road.
        for member in adapter_members(&i.package) {
            let name = member.display().to_string();
            if name.ends_with(".wasm") || name.ends_with(".json") {
                continue;
            }
            put.push(Step::new(
                &format!("end {name} of {tag}'s adapter runnable"),
                "install",
                vec![
                    "-m".into(),
                    "0755".into(),
                    path(&i.package.join(&member)),
                    path(&std::path::Path::new(&fresh).join(&member)),
                ],
            ));
        }
        // Renamed in before that, a cut could leave its program empty at its
        // place, behind an upgrade that had ended.
        put.push(folder_to_disk(&i.package, &fresh));
        put.push(Step::new(
            &format!("put {tag}'s adapter folder in place"),
            "mv",
            vec!["-T".into(), fresh, path(&i.installed)],
        ));
        put.push(place_to_disk(&i.installed));
    }
    (keep, put)
}

/// The members a package's adapter folder holds, by path beside it, in
/// one order: the swap reads them at step time to end its runnable ones
/// runnable. A folder that is not there holds nothing, and the copy
/// below says so when it runs.
fn adapter_members(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&at) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(dir) {
                out.push(rel.to_path_buf());
            }
        }
    }
    out.sort();
    out
}

/// What was kept as `.prev` put back in place, and what the host did not
/// have before taken away.
fn restore<R: Runner>(
    r: &R,
    l: &Layout,
    kept: &Kept,
    added: &[String],
    installer: Option<&Installer>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let bin = l.bin();
    let skills = l.skills();
    let (stood, new): (Vec<&str>, Vec<&str>) = PROGRAMS
        .iter()
        .copied()
        .chain(added.iter().map(String::as_str))
        .partition(|p| PROGRAMS.contains(p) || kept.added.iter().any(|k| k == p));
    // What the host did not have goes first: the way back may have no room else.
    let mut back: Vec<Step> = new
        .iter()
        .map(|p| {
            let at = bin.join(p);
            Step::new(
                &format!("take away {p}, which was not here"),
                "rm",
                vec!["-f".into(), path(&at), fresh(&at)],
            )
        })
        .collect();
    back.extend(put_whole(
        &bin,
        &["install", "-m", "0755"],
        &stood
            .iter()
            .map(|p| {
                let at = bin.join(p);
                (format!("put {p}.prev back"), prev(&at), at)
            })
            .collect::<Vec<_>>(),
    ));
    back.push(Step::new(
        "clear the new skills",
        "rm",
        vec!["-rf".into(), path(&skills)],
    ));
    if kept.skills {
        back.push(Step::new(
            "put the skills back",
            "cp",
            vec!["-a".into(), path(&prev(&skills)), path(&skills)],
        ));
        back.push(Step::new(
            "write the skills' folder to the disk",
            "sync",
            vec![path(&skills)],
        ));
    }
    // Nothing of ours stands where the failed release put its installer
    // folder: the folder this run made goes, and the one that stood comes
    // back.
    if let Some(i) = installer {
        back.push(Step::new(
            "take away the adapter copy made beside its place",
            "rm",
            vec!["-rf".into(), format!("{}.new", i.installed.display())],
        ));
        back.push(Step::new(
            "take away the adapter folder of the failed release",
            "rm",
            vec!["-rf".into(), path(&i.installed)],
        ));
        if i.stood {
            back.push(Step::new(
                "put the old adapter folder back",
                "mv",
                vec![
                    "-T".into(),
                    format!("{}.prev", i.installed.display()),
                    path(&i.installed),
                ],
            ));
            back.push(place_to_disk(&i.installed));
        }
    }
    run_steps(r, &back, say)
}

/// The release line from which a host runs the adapter hosts: every
/// release of 2.2, its pre-releases too, has them, and none of 2.1.
const ADAPTER_HOSTS_SINCE: queue::milestone::Version = queue::milestone::Version {
    major: 2,
    minor: 2,
    patch: 0,
};

/// Whether a move from `current`, this program's version, to `tag` leaves
/// the adapter hosts behind: the program running has them and the release
/// it puts in place has none, so nothing else stops them.
fn leaves_the_adapter_hosts(current: &str, tag: &str) -> Result<bool, String> {
    Ok(version(current)?.version >= ADAPTER_HOSTS_SINCE
        && version(tag)?.version < ADAPTER_HOSTS_SINCE)
}

/// The release line from which the workshop is handed its sockets, and its
/// `create` takes away what it finds of another release's.
const SOCKETS_SINCE: queue::milestone::Version = queue::milestone::Version {
    major: 2,
    minor: 3,
    patch: 0,
};

/// The release line from which a host reads its factories over HTTPS.
const READS_SINCE: queue::milestone::Version = queue::milestone::Version {
    major: 2,
    minor: 4,
    patch: 0,
};

/// Whether a move from `current`, this program's version, to `tag` leaves
/// behind the host's part of the factories' read interface.
fn leaves_the_reads(current: &str, tag: &str) -> Result<bool, String> {
    Ok(version(current)?.version >= READS_SINCE && version(tag)?.version < READS_SINCE)
}

/// The read interface taken out of this host by the program in place, before
/// one that does not know it is. Until all of it is out nothing is replaced.
fn reads_out<R: Runner>(r: &R, l: &Layout, say: &mut impl FnMut(&str)) -> Result<(), String> {
    say("lead the factories' reads back to MCP, and take their way over HTTPS out");
    let industry = path(&l.bin().join("industry"));
    let ran = r.run(&industry, &strs(&["read", "leave"]));
    match ran {
        Ok(out) if out.ok() => Ok(()),
        Ok(out) => Err(format!("the way out of HTTPS: {}", out.failure())),
        Err(e) => Err(format!("the way out of HTTPS: {e}")),
    }
}

/// What a person is to know of `led`, the factories that a way back led from
/// HTTPS to MCP, once it did not go through.
fn reads_led(led: &[String]) -> String {
    match led {
        [] => String::new(),
        led => format!(
            "\nread by MCP now and not over HTTPS as before, which each is again only once a \
             person says yes to it, after sudo industry workshop create: {}",
            led.join(", ")
        ),
    }
}

/// Whether a move from `current`, this program's version, to `tag` leaves
/// behind the workshop's sockets, which the program of `tag` does not know.
fn leaves_the_sockets(current: &str, tag: &str) -> Result<bool, String> {
    Ok(version(current)?.version >= SOCKETS_SINCE && version(tag)?.version < SOCKETS_SINCE)
}

/// The release from which `industry doctor` names an upgrade that was cut.
const NAMES_A_CUT: &str = "v2.2.3-alpha.1";

/// Whether the workshop's container may be on this host, by settings that do
/// not load, in `root`: in the Incus project of this run, or in the one that
/// they name, which the program of another release goes by.
fn chat_may_be_here<R: HostRunner>(r: &R, root: &Path) -> bool {
    use service_containers::workshop::has_container;
    let Ok(table) = table_of(root, &industry_file()) else {
        return true;
    };
    let named = table.get("backend").and_then(|b| b.get("project"));
    let elsewhere = match named.map(toml::Value::as_str) {
        None => false,
        Some(None) => true,
        Some(Some(name)) if r.project() == Some(name) => false,
        Some(Some(name)) => !has_container(&r.on_named_project(name)).is_ok_and(|there| !there),
    };
    elsewhere || !has_container(r).is_ok_and(|there| !there)
}

/// What an older release's own create does not know, taken out of the
/// workshop's container. The holds are said while their users' programs are
/// there. The workshop is left stopped.
fn chat_out<R: Runner>(
    r: &R,
    s: &settings::Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let of_the_chat = s.workshop.iter().flat_map(|w| &w.factories);
    let factories: Vec<String> = of_the_chat.cloned().collect();
    say_holds(r, &factories, say)?;
    run_steps(r, &program_out()?, say)
}

/// [`chat_out`] before the swap, and on the disk before a program of the older
/// release is: a host that loses its power has not the one without the other.
/// `tag` is that release, whose doctor a cut leaves the host with.
fn sockets_out<R: Runner>(
    r: &R,
    s: &settings::Settings,
    tag: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    chat_out(r, s, say)?;
    run_steps(r, &[out_to_the_disk()?], say)?;
    let when_cut = if version(tag)? < version(NAMES_A_CUT)? {
        format!(
            "sudo industry workshop create starts the workshop, and sudo industry upgrade \
             --version {tag} --force finishes the upgrade: the doctor of {tag} says nothing of \
             either"
        )
    } else {
        "run the command that sudo industry doctor names, which starts the workshop too; sudo \
         industry workshop create alone starts it as well"
            .to_owned()
    };
    say(&format!(
        "the workshop is stopped until the end of this upgrade, which starts it: run no \
         industry workshop create meanwhile. If the upgrade is cut: {when_cut}"
    ));
    Ok(())
}

/// The workshop that [`sockets_out`] stopped, or was about to, brought up by
/// the program put back. Empty once it is, else the words for a person.
fn started_again<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    dir: &Path,
    alone: &mut Option<Alone>,
    say: &mut impl FnMut(&str),
) -> String {
    let e = match workshop(r, l, s, dir, false, alone, say) {
        Ok(Brought::Taken) => return String::new(),
        Ok(Brought::NotThere) => "its container is not here any more".to_owned(),
        Ok(Brought::Untold(e)) | Err(e) => e,
    };
    format!(
        "\nthe upgrade may have stopped the workshop, which did not report starting again: {}",
        not_brought(r, &e)
    )
}

/// `e`, for which the workshop's container was not brought up to date, and what
/// a person does then.
fn not_brought<R: Runner>(r: &R, e: &str) -> String {
    // Taking the program away stops the workshop, here or in the release's own
    // create, and only that create starts it again.
    let down = if workshop_is_down(r) || container_is_down(r) {
        "; the workshop is stopped until then"
    } else {
        ""
    };
    format!(
        "{e}\nif {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` it first; \
         then sudo industry workshop create brings it up to date again{down}"
    )
}

/// When a command for a person's own hands may run: it takes no lock.
const BY_HAND: &str = "while no industry workshop create, upgrade, annex apply or secrets unset \
     runs";

/// The words for the adapter hosts that did not stop on the way back: why
/// each did not, and the command that stops it.
fn hosts_left(tag: &str, current: &str, left: &[(String, String)]) -> String {
    let mut words = format!(
        "upgraded to {tag}, but adapter hosts of v{current}, which {tag} does not use, \
         did not stop:"
    );
    for (why, stop) in left {
        words.push_str(&format!("\n  {why}\n  stop it with {stop}"));
    }
    words.push_str(&format!("\nrun each {BY_HAND}"));
    words
}

/// The words that the container's adapter hosts of `current` still run,
/// each with the command that stops it once the container has taken `tag`;
/// none when its rows say it has none. When its rows cannot be read, the
/// host's own rows file names them, as [`unread_rows`] says.
fn still_run<R: Runner>(r: &R, l: &Layout, current: &str, tag: &str, why: &str) -> Option<String> {
    let units: Vec<String> = match service_containers::workshop::adapter_hosts_down(r, why) {
        Ok(d) => d.into_iter().map(|(u, _)| in_container(r, &u)).collect(),
        Err(_) => unread_rows(r, l)
            .into_iter()
            .map(|(_, stop)| stop)
            .collect(),
    };
    (!units.is_empty()).then(|| {
        format!(
            "\nthe adapter hosts of v{current} in the container still run, \
             and {tag} does not use them: once the container has taken {tag}, \
             and {BY_HAND}, stop them with {}",
            units.join("; ")
        )
    })
}

/// The container's adapter hosts when its own rows cannot be read, each
/// with the command that stops it: the workshop's rows of the host's own
/// rows file name them. When that file names none, or does not read, one
/// command stops every adapter host the container has, unit by unit.
fn unread_rows<R: Runner>(r: &R, l: &Layout) -> Vec<(Option<String>, String)> {
    match crate::adapter::workshop_units(l) {
        Some(units) => units
            .into_iter()
            .map(|u| {
                let stop = in_container(r, &u);
                (Some(u), stop)
            })
            .collect(),
        None => vec![(None, in_container_as(r, EVERY_ADAPTER_HOST))],
    }
}

/// The command, run in the container, that stops and disables each
/// adapter host whose unit file stands there.
const EVERY_ADAPTER_HOST: &str = "sh -c 'for u in /etc/systemd/system/industry-adapter@*.service; \
     do [ -f \"$u\" ] && systemctl disable --now \"$(basename \"$u\")\"; done'";

/// The command a person runs to stop and disable `unit` in the
/// workshop's container.
fn in_container<R: Runner>(r: &R, unit: &str) -> String {
    in_container_as(r, &format!("systemctl disable --now {unit}"))
}

/// The command a person runs to run `command` in the workshop's container.
pub(crate) fn in_container_as<R: Runner>(r: &R, command: &str) -> String {
    let project = r
        .project()
        .map(|p| format!(" --project {p}"))
        .unwrap_or_default();
    format!(
        "sudo incus{project} exec {} -- {command}",
        service_containers::workshop::CONTAINER
    )
}

/// The workshop's container brought up to date by the program now in place,
/// when the settings have the workshop and its container is there: the host's
/// copies of its programs and skills are new, but the workshop runs the copies
/// in the container until `workshop create` puts them there. That step is
/// safe to repeat and restarts the workshop only when what it installs changed.
/// A container that is not there is left to a person's `workshop create`: an
/// upgrade makes nothing new. `alone` is this run's hold of the container. It is
/// let go when that step begins, which waits for its turn and takes it for
/// itself, where the release does so ([`takes_turns`]); else this run holds it
/// until that step has ended. `take_out` says that an older release is in
/// place and what its create does not know still stands in the container.
fn workshop<R: Runner>(
    r: &R,
    l: &Layout,
    current: &settings::Settings,
    dir: &Path,
    take_out: bool,
    alone: &mut Option<Alone>,
    say: &mut impl FnMut(&str),
) -> Result<Brought, String> {
    if current.workshop.is_none() {
        return Ok(Brought::NotThere);
    }
    match service_containers::workshop::has_container(r) {
        Ok(true) => {}
        Ok(false) => {
            say("no workshop container here; workshop create makes it");
            return Ok(Brought::NotThere);
        }
        Err(e) => {
            say(&format!(
                "cannot tell whether the workshop container is here: {e}; \
                 workshop create brings it up"
            ));
            return Ok(Brought::Untold(e.to_string()));
        }
    }
    if take_out {
        chat_out(r, current, say).map_err(|e| {
            let run = in_container_as(r, &program_down_command());
            format!("{e}\nfirst see that the container runs, then, {BY_HAND}, run {run}")
        })?;
    }
    let layer = l
        .credstore()
        .join(creds::layer(Some(settings::MILLWRIGHT)))
        .is_file();
    let what = "bring the workshop's container up to date";
    // The unit is named, so it can be stopped and told apart, and it has a
    // bound of its own: what `systemd-run --wait` runs lives in PID 1's
    // cgroup, which the end of the wait does not reach. systemd ends it a
    // little before the host stops waiting, as a machine ends a run
    // (`guest_limit`).
    let limit = provision::guest_limit(BRING_UP_BOUND)
        .ok_or("the bring-up's bound leaves no limit for its unit")?;
    let mut args = vec![
        format!("--unit={BRING_UP_UNIT}"),
        "-p".to_owned(),
        format!("RuntimeMaxSec={}", limit.as_secs()),
    ];
    if takes_turns(r, l) {
        args.push(format!(
            "--setenv={}=1",
            service_containers::workshop::WAITS
        ));
        drop(alone.take());
    }
    args.extend(elevate_workshop(l, dir, layer));
    say(what);
    match r.run_env_within("systemd-run", &args, &[], BRING_UP_BOUND) {
        Ok(out) if out.ok() => Ok(Brought::Taken),
        // systemd counts an end by a termination signal as clean and
        // reports it as success: the supervisor of the elevated line
        // turns it into the stopped code, which says so here; the caller
        // adds the unit to wait for and the create that continues it
        // (#2942).
        Ok(out) if matches!(creds::end(out.status), creds::End::Stopped) => Err(format!(
            "{what}: the run was stopped by a termination signal"
        )),
        Ok(out) => Err(format!("{what}: {}", out.failure())),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            // The wait is over and the unit may still run: it is told to
            // stop, and the words say which unit, since a create run while
            // it still runs would race it.
            let stop = argv_owners::systemd_argv("stop", &["--no-block"], BRING_UP_UNIT);
            let told = r.ask(stop[0], &strs(&stop[1..])).is_ok_and(|o| o.ok());
            let asked = if told {
                format!("{BRING_UP_UNIT} was told to stop")
            } else {
                format!("{BRING_UP_UNIT} could not be told to stop")
            };
            Err(format!(
                "{what}: {e}: it may still be running or done; {asked}"
            ))
        }
        Err(e) => Err(format!("{what}: {e}")),
    }
}

/// Whether the `workshop create` of the release now in place takes the lock of
/// the container that this program takes, asked of that release itself: `industry
/// workshop lock` prints its file. One that does not know the command takes none.
/// So does one that gives no such answer, as far as this knows: held for nothing,
/// the lock has that `create` refused, and let go for nothing, a secret that is
/// unset meanwhile could be written again.
fn takes_turns<R: Runner>(r: &R, l: &Layout) -> bool {
    let industry = path(&l.bin().join("industry"));
    let lock = path(&service_containers::workshop::lock_file(l));
    r.ask(&industry, &strs(&["workshop", "lock"]))
        .is_ok_and(|o| o.ok() && String::from_utf8_lossy(&o.stdout).trim() == lock)
}

/// What became of the workshop's container on an upgrade that did not fail
/// to bring it up.
#[derive(Debug, PartialEq, Eq)]
enum Brought {
    /// The bring-up ran and reported taking the release.
    Taken,
    /// The settings have no workshop, or its container is not there.
    NotThere,
    /// Whether its container is there could not be told, for this reason:
    /// it may stand and run what the release before put in it.
    Untold(String),
}

/// The unit `systemd-run` runs the bring-up as, named so that it can be
/// stopped at the bound and so that a second bring-up refuses to start
/// beside one still running.
const BRING_UP_UNIT: &str = "industry-upgrade-workshop.service";

/// How long `workshop create` under `systemd-run --wait` may take before
/// the host says it may still be running. What it runs is the workshop's
/// container steps on the machine port, each ended at its own bound: the
/// package index and the tool packages (`APT_BOUND`, 30 min each), then
/// node, bun, pi and pi-rukas's clone (`STEP_BOUND`, 30 min each). On the
/// container an upgrade brings up to date those are there and skipped,
/// and the rest is files, units and a restart; 2 h is for a container
/// that has lost its tools and runs both apt steps and an install or two
/// whole.
const CONTAINER_BUILD_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// That, and the time `workshop create` may wait for its turn before.
const BRING_UP_BOUND: Duration = Duration::from_secs(
    CONTAINER_BUILD_BOUND.as_secs() + service_containers::workshop::TURN.as_secs(),
);

/// The units from the program in place, restarted, then the check. `own` says
/// that the release in place is this program's own, and `stopped` that this
/// upgrade stopped the workshop. With
/// `enabled`, a unit the host runs that is not enabled yet, such as one the
/// release adds, is enabled and started as `init` does, and named there so
/// a rollback can turn it off again. Without it, as in a rollback, nothing
/// is turned on. The mark of changed units stands until the restarts, so the
/// next `init` makes good an upgrade that is cut before them.
fn settle<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    (own, stopped): (bool, bool),
    mut enabled: Option<&mut Vec<&'static str>>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let mark = Mark::new(l);
    let stood = mark.now();
    if stood.is_none() {
        mark.make().unwrap_or_else(|e| say(&e));
    }
    let industry = l.bin().join("industry").display().to_string();
    let out = r
        .run(&industry, &["init".to_owned(), "--units-only".to_owned()])
        .map_err(|e| format!("the units: {e}"))?;
    if !out.ok() {
        return Err(format!("the units: {}", out.failure()));
    }
    for u in check::running(l, s) {
        let probe = argv_owners::systemd_argv("is-enabled", &["--quiet"], u);
        let on = enabled.is_some() && !r.ask(probe[0], &strs(&probe[1..])).is_ok_and(|o| o.ok());
        let step = if on {
            // Named before the step, so a step that fails halfway is
            // still turned off by the rollback.
            if let Some(e) = enabled.as_deref_mut() {
                e.push(u);
            }
            let on = argv_owners::systemd_argv("enable", &["--now"], u);
            Step::new(&format!("enable and start {u}"), on[0], strs(&on[1..]))
        } else {
            let again = argv_owners::systemd_argv("try-restart", &[], u);
            Step::new(&format!("restart {u}"), again[0], strs(&again[1..]))
        };
        run_steps(r, &[step], say)?;
    }
    mark.restarted(stood.as_deref()).unwrap_or_else(|e| say(&e));
    check::run_in_upgrade(r, l, s, (own, stopped), say).map_err(|lines| lines.join("\n"))
}

/// Why the workshop cannot have what its network fence needs
/// ([`service_containers::nftables_unavailable`]), where `exe`, the program
/// running, is the one an upgrade unpacked. The release before asks this one's
/// settings check before it changes a program, so this is asked there; a
/// person's own check of the settings asks nothing of the workshop. `within` is
/// the time that the question has.
pub fn fence_refused<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    exe: &Path,
    within: Duration,
) -> Option<String> {
    if s.workshop.is_none() || !is_unpacked(l, exe) {
        return None;
    }
    service_containers::nftables_unavailable(r, within)
}

/// Whether `exe`, the program running, is one that an upgrade unpacked, of this
/// release or an earlier one.
pub(crate) fn is_unpacked(l: &Layout, exe: &Path) -> bool {
    let unpacked = [work_folder(l), l.home().join("upgrade")];
    let within = |dir: &std::path::PathBuf| {
        let real = (std::fs::canonicalize(exe), std::fs::canonicalize(dir));
        matches!(real, (Ok(exe), Ok(dir)) if exe.starts_with(&dir))
    };
    unpacked.iter().any(within)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_way_back_past_the_read_interface_leaves_it() {
        for (from, to, leaves) in [
            ("2.4.0", "v2.3.1", true),
            ("2.4.0-alpha.1", "v2.3.1", true),
            ("2.5.0", "v2.2.3", true),
            ("2.4.1", "v2.4.0", false),
            ("2.4.0", "v2.4.0-rc.1", false),
            ("2.3.1", "v2.3.0", false),
            ("2.3.1", "v2.4.0", false),
        ] {
            assert_eq!(leaves_the_reads(from, to), Ok(leaves), "{from} {to}");
        }
    }

    #[test]
    fn a_way_back_that_failed_names_each_factory_it_led_back() {
        assert_eq!(reads_led(&[]), "");
        let said = reads_led(&["acme".to_owned(), "beta".to_owned()]);
        assert!(said.ends_with(": acme, beta"), "{said}");
    }
}
