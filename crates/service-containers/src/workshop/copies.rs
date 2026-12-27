//! The copies of industry's secrets that the workshop's container holds:
//! which secrets it is given, where each one's files stand, and which
//! program read it when it started. This is the one list of those that stand
//! in a layer of the host's secrets, where a person sets and unsets them.
//! `workshop create` writes such a secret only where [`Given::written`] says,
//! and stops at one that is not on the list, and `industry secrets unset`
//! takes away what [`Given::copies`] says ([`forget_copies`]). So a secret
//! given to the workshop later cannot be written without its way out.
//!
//! What industry makes itself is not on it: the gate's key, and the word that
//! Caddy and the workshop share ([`crate::names`]). No layer holds either, so
//! there is nothing to unset, and the workshop's half of the word taken away
//! alone would leave Caddy with the other.

use provision::create::{Runner, run_steps};
use provision::{Fault, GuestPath, MachineState as _, Machines as _, Presence, Target};

use argv_owners::systemd_argv;

use super::{AGENT_KEYS, APPLIED, Alone, KEYS, ON, RELAY_KEY, RELAY_USER, SECRETS, USER};
use super::{Put, UNSET, exec, is_sign_in, put, standing};
use crate::machine::{self, root};

/// The workshop's own service, which reads its secrets when it starts. An
/// agent's session ends with it: its unit stops when the workshop closes the
/// connection.
pub(super) const WORKSHOP_UNIT: &str = "industry-workshop.service";
/// The relay, which reads the gateway key when it starts, and alone holds it.
pub(super) const RELAY_UNIT: &str = "industry-workshop-relay.service";

/// The secrets that only an earlier release gave the workshop, each by its
/// whole name: the App's client secret, which 2.1 wrote in [`KEYS`], also on
/// a host that went back to it for a while, and 2.0's keys for Obeya and the
/// ticket wizard. This release reads none of them in the container, so
/// `workshop create` takes their files out ([`take_earlier`]).
const EARLIER: [&str; 4] = [
    settings::GITHUB_CLIENT_SECRET,
    settings::ADAPTER_CLIENT_SECRET,
    settings::view::annex::OBEYA
        .key_env_2_0
        .expect("2.0 had Obeya"),
    "INDUSTRY_WIZARD_KEY",
];

/// A secret the workshop's container is given, by what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Given {
    /// The App's key or its client id, which serve reads as root.
    SignIn,
    /// The gateway key, the relay's.
    Gateway,
    /// A factory's MCP key: the workshop's, and a copy for pi's own user.
    Mcp,
    /// Obeya's key.
    Annex,
    /// The key of a program of `[workshop.senders]`.
    Sender,
    /// What only an earlier release gave it: [`EARLIER`].
    Earlier,
}

/// Whether `name` is a variable that `env` makes of some name. By its shape
/// and not by the settings: a factory or a sender that was taken out of them
/// leaves its copy in the container.
fn made_by(env: fn(&str) -> String, name: &str) -> bool {
    name.strip_prefix(&env("")).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// The name a put of `path` writes first ([`provision::PUT_SH`]), which a
/// put that was cut leaves there.
pub(super) fn cut(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/.{file}.new"),
        None => format!(".{path}.new"),
    }
}

impl Given {
    /// What the secret `name` is to the workshop; None for one it is not
    /// given.
    pub(super) fn of(name: &str) -> Option<Given> {
        if is_sign_in(name) {
            Some(Given::SignIn)
        } else if name == settings::gateway_key_env(settings::MILLWRIGHT) {
            Some(Given::Gateway)
        } else if name == settings::view::annex::ANNEX_OBEYA_KEY {
            Some(Given::Annex)
        } else if made_by(settings::mcp_key_env, name) {
            Some(Given::Mcp)
        } else if made_by(settings::sender_key_env, name) {
            Some(Given::Sender)
        } else if EARLIER.contains(&name) {
            Some(Given::Earlier)
        } else {
            None
        }
    }

    /// The files `workshop create` writes of the secret `name`, each with
    /// its owner.
    pub(super) fn written(self, name: &str) -> Vec<(String, &'static str)> {
        match self {
            // Root's, in their one folder: serve reads these two as root and
            // becomes the user before anything else runs.
            Given::SignIn => vec![(format!("{KEYS}/{name}"), "root")],
            Given::Gateway => vec![(RELAY_KEY.to_owned(), RELAY_USER)],
            // A factory's own user gets a copy of its MCP key beside this one
            // ([`super::mills::puts`]).
            Given::Mcp | Given::Annex | Given::Sender => {
                vec![(format!("{SECRETS}/{name}"), USER)]
            }
            Given::Earlier => Vec::new(),
        }
    }

    /// Every file that may hold the secret `name`: what is written now,
    /// where an earlier release wrote it, and what a cut put leaves beside
    /// each. 2.0 wrote every secret in [`SECRETS`], and 2.1 the client
    /// secret in [`KEYS`].
    fn copies(self, name: &str) -> Vec<String> {
        let places = self.places(name);
        places
            .iter()
            .flat_map(|path| [path.clone(), cut(path)])
            .collect()
    }

    /// [`Given::copies`] without what a cut put leaves.
    fn places(self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = self.written(name).into_iter().map(|(p, _)| p).collect();
        let mut earlier = vec![format!("{SECRETS}/{name}")];
        match self {
            Given::Earlier => earlier.push(format!("{KEYS}/{name}")),
            Given::Mcp => {
                let own = super::Mill::of_key(name).map(|m| format!("{}/{name}", m.keys()));
                earlier.extend(own);
                earlier.push(format!("{AGENT_KEYS}/{name}"));
            }
            _ => {}
        }
        for path in earlier {
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }

    /// The unit whose program holds the secret in memory from its start.
    fn holder(self) -> &'static str {
        match self {
            Given::Gateway => RELAY_UNIT,
            // A workshop that an earlier release started, and that `workshop
            // create` has not restarted since, may hold what that one read.
            Given::SignIn | Given::Mcp | Given::Annex | Given::Sender | Given::Earlier => {
                WORKSHOP_UNIT
            }
        }
    }
}

/// Those of `names` that the workshop's container may hold a copy of, each
/// once.
pub fn given<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for name in names {
        if Given::of(name).is_some() && !out.contains(name) {
            out.push(*name);
        }
    }
    out
}

/// The names of the secret that `name` is, itself first: one of the App's
/// secrets has two, and a container may hold a copy under each
/// (tehas-app/tehas-industry#3202). An unset of one takes both.
pub fn spellings(name: &str) -> Vec<&str> {
    let pair = settings::APP_SECRET_PAIRS
        .into_iter()
        .find(|(old, new)| *old == name || *new == name);
    let mut out = vec![name];
    if let Some((old, new)) = pair {
        out.push(if old == name { new } else { old });
    }
    out
}

/// The files in the container that may hold the secret `name`.
pub fn files_of(name: &str) -> Vec<String> {
    Given::of(name).map_or_else(Vec::new, |g| g.places(name))
}

/// Whether `workshop create` gives the container the secret `name` when a
/// layer sets it.
pub fn given_by_create(name: &str) -> bool {
    Given::of(name).is_some_and(|g| g != Given::Earlier)
}

/// The files that an earlier release left of [`EARLIER`] taken out of the
/// container, for `workshop create`, on every run: also on one that has
/// nothing to write, or a host that is already up keeps them
/// (tehas-app/tehas-industry#3285). Each secret taken is named. No program
/// is restarted: what runs now is this release's, which reads none of them.
///
/// A path that is refused is said, with what to do, and the run goes on: the
/// workshop's user writes in the folder of some, and a folder it put under
/// such a name must not end every create and upgrade. Only a container that
/// does not answer is an error.
pub(super) fn take_earlier<R: Runner>(r: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let files: Vec<(&str, Vec<String>)> = EARLIER
        .iter()
        .map(|n| (*n, Given::Earlier.copies(n)))
        .collect();
    let paths: Vec<&str> = files.iter().flat_map(|(_, p)| p).map(|p| &**p).collect();
    let there = standing(r, &paths)?.ok_or(
        "workshop's container did not answer whether it holds secrets of an earlier release",
    )?;
    for (name, paths) in &files {
        let mut taken = false;
        let mut refused = false;
        for path in paths.iter().filter(|p| there.contains(p)) {
            let at = GuestPath::new(path).map_err(|e| format!("{path}: {e}"))?;
            match r.machines().remove_file(&Target::Service(ON), &at) {
                Ok(_) => taken = true,
                Err(e) if silent(&e) => {
                    return Err(format!(
                        "the workshop's container may still hold {name}, which an earlier \
                         release wrote and the workshop no longer uses: {path}: {e}"
                    ));
                }
                Err(e) => {
                    refused = true;
                    say(&format!(
                        "{path} in the workshop's container could not be taken out, and may hold \
                         {name}, which the workshop no longer uses: {e}. {}",
                        by_hand(path)
                    ));
                }
            }
        }
        if taken && !refused {
            say(&format!(
                "{name}, which an earlier release wrote and the workshop no longer uses, taken \
                 out of the workshop's container"
            ));
        }
    }
    Ok(())
}

/// Whether the machine gave no answer at all, so the next call would wait
/// for none either.
fn silent(fault: &Fault) -> bool {
    !matches!(fault, Fault::Refused(..))
}

/// The command by hand for a `path` in the container that was refused.
fn by_hand(path: &str) -> String {
    format!(
        "Look at what it is, then run sudo incus exec {} -- rm -rf -- {path}",
        ON.name()
    )
}

/// The command by hand for a `unit` in the container that did not restart.
fn restart_by_hand(unit: &str) -> String {
    format!(
        "sudo incus exec {} -- {}",
        ON.name(),
        systemd_argv("try-restart", &[], unit).join(" ")
    )
}

/// The command by hand that restarts the program which reads the secret
/// `name` when it starts; None for a secret the workshop is not given.
pub fn restart_command(name: &str) -> Option<String> {
    Given::of(name).map(|g| restart_by_hand(g.holder()))
}

/// Why a file was not taken: in words, and whether the machine gave no
/// answer.
struct NotTaken {
    why: String,
    silent: bool,
}

/// Takes files out of the container one by one, until it is silent: then the
/// rest is not asked.
struct Taker<'r, R> {
    r: &'r R,
    /// Why the machine stopped answering, once it has.
    quiet: Option<String>,
}

impl<R: Runner> Taker<'_, R> {
    /// The file at `path` taken away, and whether it was there.
    fn take(&mut self, path: &str) -> Result<bool, NotTaken> {
        if let Some(why) = &self.quiet {
            return Err(NotTaken {
                why: why.clone(),
                silent: true,
            });
        }
        let at = GuestPath::new(path).map_err(|e| NotTaken {
            why: format!("{path}: {e}"),
            silent: false,
        })?;
        let gone = self.r.machines().remove_file(&Target::Service(ON), &at);
        gone.map_err(|e| {
            let why = format!("{path}: {e}");
            let silent = silent(&e);
            if silent {
                self.quiet = Some(why.clone());
                return NotTaken { why, silent };
            }
            NotTaken {
                why: format!("{why}. {}", by_hand(path)),
                silent,
            }
        })
    }

    /// The record of what a run applied taken away, or why it still stands.
    fn record(&mut self) -> Option<String> {
        self.take(APPLIED).err().map(|e| {
            format!(
                "the record of what the workshop applied may still stand, and then sudo \
                 industry workshop create writes no secret again: {}",
                e.why
            )
        })
    }
}

/// What [`forget_copies`] did.
#[derive(Debug, PartialEq, Eq)]
pub struct Forgotten<'a> {
    /// Whether the workshop's container is there at all.
    pub here: bool,
    /// The names a copy was found of, and taken.
    pub found: Vec<&'a str>,
    /// The names no copy was found of in a container that runs, whose
    /// program was not restarted. It may hold the value still when someone
    /// removed the file by hand ([`restart_command`]).
    pub idle: Vec<&'a str>,
}

/// Why [`forget_copies`] could not do all of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Held<'a> {
    /// Every secret that may still be held, where, and what to do by hand.
    pub why: String,
    /// The names a copy was found of, and every one taken.
    pub found: Vec<&'a str>,
    /// The names a copy may still stand of, for any reason.
    pub left: Vec<&'a str>,
    /// The names whose copies may still stand because the container did not
    /// answer: the same unset takes them once it does.
    pub again: Vec<&'a str>,
}

/// The workshop container's copies of the secrets among `names` taken away,
/// for `industry secrets unset`, which took them out of a layer the workshop
/// reads (tehas-app/tehas-industry#3162, tehas-app/tehas-industry#3202):
/// each file of [`Given::copies`], whether the container runs or is stopped.
/// With no container nothing is done, and with no secret of the workshop's
/// among `names` the machines are not even asked.
///
/// A running container is looked at first. Where no copy stands and the
/// record of what a run applied does, nothing is taken and no program
/// restarted: a restart signs everyone out and ends the agent's sessions.
/// Otherwise the record goes before the files, so the next `workshop create`
/// writes what the secrets hold then, though it be the same value, and each
/// program that read one of the secrets when it started is restarted, so it
/// holds no old value. A record that is gone while no copy stands is the
/// mark of an unset that was cut before its restart, which is made now. So
/// where the record stood at first and all went well, a word that is no
/// digest ([`UNSET`]) takes its place at the end: the next unset has nothing
/// to finish, and the next `workshop create` still writes everything. A
/// stopped container cannot be looked at, so there the record goes first
/// whatever is found: an unset that is cut must not leave a record by which
/// the next create writes nothing.
///
/// A file goes with [`provision::Machines::remove_file`]: the workshop's
/// user and pi's write in the folders of some, and a link one of them put
/// there must lead root nowhere.
///
/// One failure does not end it: what can be taken away is.
///
/// A `workshop create` that was killed lets go of the lock, and a file it was
/// putting may be renamed into its place in the container a moment later. Such
/// a run took the record away first. So where the record was gone the files are
/// looked at once more at the end, and one that came is taken.
pub fn forget_copies<'a, R: Runner>(
    r: &R,
    _alone: &Alone,
    names: &[&'a str],
    say: &mut impl FnMut(&str),
) -> Result<Forgotten<'a>, Held<'a>> {
    let mut cut_short = false;
    let mut done = forget(r, names, &mut cut_short, say)?;
    if !cut_short || !came_late(r, names) {
        return Ok(done);
    }
    let late = forget(r, names, &mut cut_short, say)?;
    for name in late.found {
        if !done.found.contains(&name) {
            done.found.push(name);
        }
    }
    Ok(done)
}

/// Whether a copy of one of `names` stands in the running container, or it does
/// not say.
fn came_late<R: Runner>(r: &R, names: &[&str]) -> bool {
    let given = given(names).into_iter();
    let copies = given.filter_map(|n| Given::of(n).map(|g| g.copies(n)));
    let paths: Vec<String> = copies.flatten().collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    !matches!(standing(r, &paths), Ok(Some(seen)) if seen.is_empty())
}

/// [`forget_copies`], once. `cut_short` says whether the record of what a run
/// applied was gone in a container that runs.
fn forget<'a, R: Runner>(
    r: &R,
    names: &[&'a str],
    cut_short: &mut bool,
    say: &mut impl FnMut(&str),
) -> Result<Forgotten<'a>, Held<'a>> {
    let gone: Vec<(&'a str, Given)> = given(names)
        .into_iter()
        .filter_map(|n| Given::of(n).map(|g| (n, g)))
        .collect();
    let mut done = Forgotten {
        here: true,
        found: Vec::new(),
        idle: Vec::new(),
    };
    if gone.is_empty() {
        return Ok(done);
    }
    let held = |names: &[&str], why: &str| {
        format!(
            "the workshop's container may still hold its copy of {}: {why}",
            names.join(" and ")
        )
    };
    let every: Vec<&'a str> = gone.iter().map(|(n, _)| *n).collect();
    let on = Target::Service(ON);
    let presence = r.machines().state(&on).map_err(|e| Held {
        why: held(&every, &format!("cannot tell whether it is there: {e}")),
        found: Vec::new(),
        left: every.clone(),
        again: every.clone(),
    })?;
    if presence == Presence::Missing {
        done.here = false;
        return Ok(done);
    }

    // What stands, of a running container that answers. Without an answer
    // each file is tried.
    let mut paths: Vec<String> = gone.iter().flat_map(|(n, g)| g.copies(n)).collect();
    paths.push(APPLIED.to_owned());
    let seen = if presence == Presence::Running {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        standing(r, &paths).map_err(|why| Held {
            why: held(&every, &why),
            found: Vec::new(),
            left: every.clone(),
            again: every.clone(),
        })?
    } else {
        None
    };
    let stands = |path: &str| seen.as_ref().is_none_or(|s| s.iter().any(|p| p == path));
    *cut_short = seen.is_some() && !stands(APPLIED);
    let cut_short = *cut_short;
    let copies: Vec<(&'a str, Given, Vec<String>)> = gone
        .iter()
        .map(|(n, g)| {
            (
                *n,
                *g,
                g.copies(n).into_iter().filter(|p| stands(p)).collect(),
            )
        })
        .collect();
    if seen.is_some() && !cut_short && copies.iter().all(|(.., p)| p.is_empty()) {
        done.idle = every;
        return Ok(done);
    }

    let mut problems = Vec::new();
    let mut again: Vec<&'a str> = Vec::new();
    let mut still: Vec<&'a str> = Vec::new();
    let mut files = Taker { r, quiet: None };
    // The record goes first, so an unset that is cut is seen by the next one
    // and by the next create.
    if !cut_short {
        problems.extend(files.record());
    }
    // The programs that may hold a value they read.
    let mut stale: Vec<(&'a str, Given)> = Vec::new();
    for (name, given, paths) in &copies {
        let mut left: Vec<String> = Vec::new();
        let mut taken: Vec<&str> = Vec::new();
        let mut unanswered = false;
        for path in paths {
            match files.take(path) {
                Ok(true) => taken.push(path),
                Ok(false) => {}
                Err(e) => {
                    unanswered |= e.silent;
                    if !left.contains(&e.why) {
                        left.push(e.why);
                    }
                }
            }
        }
        if !taken.is_empty() {
            done.found.push(name);
            let what = if left.is_empty() {
                format!("{name} taken out")
            } else {
                format!("{name}: some copies, not all, taken out")
            };
            say(&format!(
                "{what} of the workshop's container: {}",
                taken.join(", ")
            ));
        }
        if !left.is_empty() {
            still.push(name);
            problems.push(held(&[*name], &left.join(", ")));
        }
        if unanswered {
            again.push(name);
        }
        // A running container that could not be looked at may hold any.
        let unseen = presence == Presence::Running && seen.is_none();
        if cut_short || unseen || !taken.is_empty() || !left.is_empty() {
            stale.push((*name, *given));
        }
    }

    // Asked again: a container that was started meanwhile read the files as
    // they were.
    let units: Vec<(&str, Vec<&str>)> = [RELAY_UNIT, WORKSHOP_UNIT]
        .into_iter()
        .map(|unit| {
            let of = stale.iter().filter(|(_, g)| g.holder() == unit);
            (unit, of.map(|(n, _)| *n).collect::<Vec<&str>>())
        })
        .filter(|(_, of)| !of.is_empty())
        .collect();
    if presence == Presence::Running {
        let idle = gone
            .iter()
            .filter(|(_, g)| units.iter().all(|(unit, _)| *unit != g.holder()));
        done.idle = idle.map(|(n, _)| *n).collect();
    }
    if !units.is_empty() {
        let now = r.machines().state(&on);
        for (unit, of) in units {
            let failed = match &now {
                Ok(Presence::Running) => restart(r, unit, say).err(),
                Ok(_) => None,
                Err(e) => Some(format!("cannot tell whether it runs: {e}")),
            };
            problems.extend(failed.map(|e| {
                format!(
                    "{unit} in the workshop's container may still hold {} in memory: {e}. Once \
                     that is mended, run {}",
                    of.join(" and "),
                    restart_by_hand(unit)
                )
            }));
        }
    }
    if problems.is_empty() {
        // Without the word the next unset restarts once more, and no more.
        if seen.is_some() && !cut_short {
            let _ = say_unset(r);
        }
        Ok(done)
    } else {
        done.found.retain(|n| !still.contains(n));
        Err(Held {
            why: problems.join("\n"),
            found: done.found,
            left: still,
            again,
        })
    }
}

/// [`UNSET`] written where the record of what a run applied stood.
fn say_unset<R: Runner>(r: &R) -> Result<(), String> {
    let word = put(&Put {
        path: APPLIED.to_owned(),
        owner: "root".to_owned(),
        mode: "0600",
        text: format!("{UNSET}\n"),
    })?;
    run_steps(r, &[word], &mut |_| {})
}

/// `unit` in the container restarted when it runs. One the container has no
/// unit of, as when its first run was cut, runs no program that holds
/// anything.
fn restart<R: Runner>(r: &R, unit: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let again = exec(
        &format!("restart {unit}, so it holds no secret that was taken out"),
        &systemd_argv("try-restart", &[], unit),
    )?;
    let Err(e) = run_steps(r, &[again], say) else {
        return Ok(());
    };
    let show = systemd_argv("show", &["--property=LoadState", "--value"], unit);
    if machine::asked(r, ON, &root(&show)?).as_deref() == Some("not-found") {
        say(&format!("{unit} is not in the workshop's container yet"));
        return Ok(());
    }
    Err(e)
}
