//! Whether a plugin's version is still at the commit a person said yes to
//! (#3232). A `[[plugin]]` entry with a `version` is held to its
//! repository's tag `v<version>`, as git is told it with no account: by
//! `industry settings check` for every entry, and by a push for the entries
//! that are on for its factory, before anything is touched. The upgrade of
//! a host runs the check. All of them judge alike:
//!
//! - A tag at another commit, or no such tag, refuses the entry.
//! - A repository that wants an account, as a private one does, or is not
//!   there, leaves the entry to its commit, and that is said.
//! - With no other answer an entry stands, and that is said, when this host's
//!   record has this version of this repository at this commit, and not
//!   otherwise. A repository that is down keeps nobody from an upgrade.
//!
//! The record ([`crate::layout::Layout::plugin_records`]) is written by root
//! alone, so neither the settings nor the industry user can say what a
//! repository confirmed. A push runs as the industry user and reads it: what
//! enters it, or leaves it, is what a check run as root was told.

use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tehas_plugin_manifest::face;

use crate::create::Runner;
use crate::plugin_pack::Lent;
use crate::releases;

/// How long the repositories may take, which are asked at once. `industry
/// upgrade` gives the new release's whole check
/// [`crate::create::ASK_BOUND`], 25 seconds, so one that never answers has to
/// be given up well before.
const BOUND: Duration = Duration::from_secs(10);

/// A version at its commit, as a repository told it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    repo: String,
    version: String,
    commit: String,
}

/// What `industry settings check` refuses of the plugins' versions, a line
/// for each entry, on for a factory or not. `at` is the folder of the
/// settings `s`, which the command that confirms a version names.
pub fn refused<R: Runner + ?Sized>(
    r: &R,
    s: &settings::Settings,
    at: &Path,
    say: &mut dyn FnMut(&str),
) -> Vec<String> {
    refused_as(r, s, &check_confirms(at), say)
}

/// [`refused`], where `confirms` is what a person runs for the record to
/// follow what the repositories say now, in a refusal's words: for a tree
/// that is no folder on the host, such as a commit the settings pull
/// refused, the folder of the settings says nothing of it.
pub fn refused_as<R: Runner + ?Sized>(
    r: &R,
    s: &settings::Settings,
    confirms: &str,
    say: &mut dyn FnMut(&str),
) -> Vec<String> {
    for p in s.plugins.iter().filter(|p| p.version.is_none()) {
        say(&format!(
            "plugin {}: it names no version, so it is held by its commit alone",
            p.name
        ));
    }
    judged(r, s.plugins.iter(), BOUND, confirms, say)
}

/// The command that confirms the plugins' versions of the settings in `at`.
fn check_confirms(at: &Path) -> String {
    let at = std::path::absolute(at).unwrap_or_else(|_| at.to_owned());
    format!("`sudo industry settings check --repo {}`", at.display())
}

/// Holds the entries that are on for factory `f` to their versions, before
/// a push of `words` touches anything. The settings are given with their
/// folder, as to [`refused`]. `releases` are those of tehas that load what is
/// pushed: the one the factory runs, where its own update reads it, and the
/// one it is to run. Err names each entry or
/// line that may not go.
pub(crate) fn hold<R: Runner + ?Sized>(
    r: &R,
    (s, at): (&settings::Settings, &Path),
    f: &settings::Factory,
    words: &[&str],
    releases: &[&str],
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    // The release first: one that is too old wants no switch either.
    let fleet = words.contains(&factory_api::PLUGIN_FLEET);
    let on = if fleet { on_for(s, f) } else { Vec::new() };
    for release in releases {
        refuse_before_plugins(f, &on, release)?;
    }
    if !fleet {
        return Ok(());
    }
    for release in releases {
        refuse_unread_grants(s, f, release)?;
    }
    takes_plugins(s, f)?;
    let on = s.plugins.iter().filter(|p| p.factories.contains(&f.name));
    let problems = judged(r, on, BOUND, &check_confirms(at), say);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The factory's own switch for plugins, in its `instance.env`.
pub const SWITCH: &str = "TEHAS_PLUGIN";

/// Whether the `instance.env` `env` has the factory run plugins, None where it
/// says nothing of it. The factory takes `on`, `1`, `off` and `0` alone.
pub fn switch(env: &str) -> Option<bool> {
    let said = settings::env_value(env, SWITCH).filter(|v| !v.is_empty())?;
    Some(matches!(said.as_str(), "on" | "1"))
}

/// What the `instance.env` `env`, with the `domain` the settings read from it,
/// has to set and doesn't, for a plugin with `grants` to be on. A view and an
/// action are served at a name of the factory's domain to those it lets in:
/// without these none is, and with `view` or an action granted the factory
/// refuses every command, its switch on or off.
pub fn unset(domain: Option<&str>, env: &str, grants: &str) -> Vec<&'static str> {
    let served = |g: &str| g == "view" || g.starts_with("view:") || g.starts_with("action:");
    let mut lacks = Vec::new();
    if !grants.split(' ').any(served) {
        return lacks;
    }
    if domain.is_none() {
        lacks.push("TEHAS_DOMAIN=<its name>");
    }
    if settings::env_value(env, "TEHAS_PLUGIN_ACCESS").is_none_or(|v| v.is_empty()) {
        lacks.push("TEHAS_PLUGIN_ACCESS=<the least permission that sees a view>");
    }
    lacks
}

/// The first tehas release whose settings load with [`SWITCH`] on.
const SWITCH_SINCE: &str = "v2.1.0-beta.5";

/// The names of the plugins that `s` has on for factory `f`.
fn on_for<'a>(s: &'a settings::Settings, f: &settings::Factory) -> Vec<&'a str> {
    s.plugins
        .iter()
        .filter(|p| p.factories.contains(&f.name))
        .map(|p| p.name.as_str())
        .collect()
}

/// Refuses factory `f` where tehas `release` reads what is pushed to it and
/// comes before [`SWITCH_SINCE`], with a line for plugins in its own
/// `instance.env`, or with plugins `on` for it that a push would write there:
/// such a line can stop every command of that release. Which names do so
/// differs between those releases, so every name that starts as the switch
/// does is taken. A tag that is no release, such as a branch of a checkout, is
/// its owner's to place.
fn refuse_before_plugins(f: &settings::Factory, on: &[&str], release: &str) -> Result<(), String> {
    if !crate::create::before(release, SWITCH_SINCE) {
        return Ok(());
    }
    let file = f.dir.join("instance.env");
    let env = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut lines: Vec<String> = settings::env_assignments(&env)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with(SWITCH))
        .filter(|name| {
            let value = settings::env_value(&env, name).unwrap_or_default();
            !value.is_empty() && !(name == SWITCH && matches!(value.as_str(), "off" | "0"))
        })
        .collect();
    lines.sort();
    lines.dedup();
    if lines.is_empty() && on.is_empty() {
        return Ok(());
    }
    let mut first = Vec::new();
    if !on.is_empty() {
        first.push(format!(
            "take the plugins off for it in industry.toml: {}",
            on.join(", ")
        ));
    }
    if !lines.is_empty() {
        first.push(format!(
            "take these lines out of {}: {}",
            file.display(),
            lines.join(", ")
        ));
    }
    Err(format!(
        "{}: tehas {release} runs no plugins, and a line for them can stop every command of it. \
         First {}. Put them back once the factory runs tehas 2.1 or later",
        f.name,
        first.join(", and ")
    ))
}

/// The words of `grants` that tehas `release` does not take in a grants line,
/// each with the first release that takes it, and then those that no release is
/// known to take: the reader of the kit says which that is, and such a word is
/// never taken for a good one. A tag that is no release, as a checkout may run,
/// is its owner's to place.
fn unread<'a>(grants: &'a str, release: &str) -> (Vec<String>, Vec<&'a str>) {
    let (mut late, mut unknown) = (Vec::new(), Vec::new());
    if queue::milestone::Tag::parse(release).is_none() {
        return (late, unknown);
    }
    for word in grants.split(' ').filter(|w| !w.is_empty()) {
        match face::taken_since(word) {
            None => unknown.push(word),
            Some(since) if crate::create::before(release, since) => {
                late.push(format!("{word} (from tehas {since} on)"));
            }
            Some(_) => {}
        }
    }
    (late, unknown)
}

/// Why factory `f` can't be given a plugin with `grants`, by the release that
/// the settings have it at. None: that release runs plugins, and no word waits
/// for a later one. A word of no known release is refused for each factory
/// alike, by [`crate::plugin_yes::weigh`].
pub(crate) fn too_old(f: &settings::Factory, grants: &str) -> Option<String> {
    let (name, tag) = (&f.name, &f.tag);
    if crate::create::before(tag, SWITCH_SINCE) {
        return Some(format!(
            "factory {name} is at tehas {tag}, which runs no plugins; tehas 2.1 and later do"
        ));
    }
    let (late, _) = unread(grants, tag);
    (!late.is_empty()).then(|| {
        format!(
            "factory {name} is at tehas {tag}, which does not take {}: one such word stops every command of a factory",
            late.join(", ")
        )
    })
}

/// Refuses factory `f` where tehas `release` reads the grants that a push
/// writes and does not take a word of them: that stops every command of it.
fn refuse_unread_grants(
    s: &settings::Settings,
    f: &settings::Factory,
    release: &str,
) -> Result<(), String> {
    let (mut late, mut unknown) = (Vec::new(), Vec::new());
    for p in s.plugins.iter().filter(|p| p.factories.contains(&f.name)) {
        let (l, u) = unread(p.grants.as_deref().unwrap_or_default(), release);
        if !l.is_empty() {
            late.push(format!("plugin {}: {}", p.name, l.join(", ")));
        }
        if !u.is_empty() {
            unknown.push(format!("plugin {}: {}", p.name, u.join(", ")));
        }
    }
    let mut why = Vec::new();
    if !late.is_empty() {
        why.push(format!(
            "tehas {release} does not take these grants: {}. Take each of these plugins off for the \
             factory in industry.toml first, and put it on again once the factory runs a release \
             that takes them; a version of it that runs there now goes off too",
            late.join("; ")
        ));
    }
    if !unknown.is_empty() {
        why.push(format!(
            "no release of tehas is known to take these grants: {}. Correct them in industry.toml, \
             or upgrade industry if they are of a tehas that is newer than it",
            unknown.join("; ")
        ));
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{}: {}. One word that its release does not take stops every command of a factory",
        f.name,
        why.join(". ")
    ))
}

/// The setting that caps a plugin's component, in a factory's `instance.env`.
/// The unit of the plugins' operator holds the same number.
const COMPONENT_MAX: &str = "TEHAS_PLUGIN_COMPONENT_MAX";
/// What stands where neither names one.
const COMPONENT_MAX_DEFAULT: &str = "33554432";
/// The first tehas release whose install stops where the two differ.
pub(crate) const COMPONENT_MAX_SINCE: &str = "v2.3.0-alpha.3";

/// Refuses factory `f` at tehas `release` where its own `instance.env` sets
/// [`COMPONENT_MAX`] to another number than the default. Industry does not
/// hand the number to the unit, so that release's install could stop, after
/// the drain and the push (#3380).
pub(crate) fn refuse_own_cap(f: &settings::Factory, release: &str) -> Result<(), String> {
    if !crate::create::at_or_past(release, COMPONENT_MAX_SINCE) {
        return Ok(());
    }
    let file = f.dir.join("instance.env");
    let env = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    match settings::env_value(&env, COMPONENT_MAX) {
        Some(v) if !v.is_empty() && v != COMPONENT_MAX_DEFAULT => Err(format!(
            "{} sets {COMPONENT_MAX} to another number than {COMPONENT_MAX_DEFAULT}. Industry does \
             not hand that number to the plugins' unit of {}, and tehas {release} installs nothing \
             where the two differ. Take the line out. If `bootstrap.sh plugins` was run on the \
             machine with `--component-max`, run it there again first, with \
             `--component-max {COMPONENT_MAX_DEFAULT}`",
            file.display(),
            f.name
        )),
        _ => Ok(()),
    }
}

/// Whether factory `f` can run what the settings `s` have on for it, by its
/// own `instance.env`. With its switch off every push would end badly for it,
/// and without what a view needs the factory serves none, and may refuse every
/// command.
fn takes_plugins(s: &settings::Settings, f: &settings::Factory) -> Result<(), String> {
    let on = || s.plugins.iter().filter(|p| p.factories.contains(&f.name));
    if on().next().is_none() {
        return Ok(());
    }
    let file = f.dir.join("instance.env");
    let env = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    if switch(&env) != Some(true) {
        return Err(format!(
            "industry.toml has plugins on for factory {}: {}. The factory runs none until its \
             own settings say {SWITCH}=on: put that line into {}",
            f.name,
            on_for(s, f).join(", "),
            file.display()
        ));
    }
    for p in on() {
        let unset = unset(
            f.domain.as_deref(),
            &env,
            p.grants.as_deref().unwrap_or_default(),
        );
        if !unset.is_empty() {
            return Err(format!(
                "plugin {} has a view or an action, which factory {} can't serve until {} sets {}; \
                 it may refuse every command without",
                p.name,
                f.name,
                file.display(),
                unset.join(" and ")
            ));
        }
    }
    Ok(())
}

/// Why each of `plugins` is refused, a line for each that is. All their
/// repositories are asked at once, within `bound`, so that one that hangs
/// takes no other's turn.
fn judged<'a, R: Runner + ?Sized>(
    r: &R,
    plugins: impl Iterator<Item = &'a settings::Plugin>,
    bound: Duration,
    confirms: &str,
    say: &mut dyn FnMut(&str),
) -> Vec<String> {
    let held: Vec<(&str, Pair)> = plugins
        .filter_map(|p| {
            let pair = Pair {
                repo: p.repo.clone(),
                version: p.version.clone()?,
                commit: p.commit.clone(),
            };
            Some((p.name.as_str(), pair))
        })
        .collect();
    let asked: Vec<(&str, String)> = held
        .iter()
        .map(|(_, pair)| (pair.repo.as_str(), format!("v{}", pair.version)))
        .collect();
    let told = crate::releases::told_tags(r, &asked, bound);
    let host = Host {
        file: &r.plugin_records().join("confirmed.json"),
        confirms,
    };
    held.iter()
        .zip(told)
        .filter_map(|((name, pair), told)| {
            let mut say = |l: &str| say(&format!("plugin {name}: {l}"));
            // git asks with no account here, so a repository that wants one
            // tells it nothing, on any machine and at every question.
            let hidden = told.as_ref().is_err_and(|w| releases::needs_account(w));
            let why = host.judge(pair, told, &mut say).err()?;
            if hidden {
                say(
                    "its repository is not public, or not there: the code host answers the same \
                     for both, so look at its name. The entry stands by its commit. Its version \
                     is held to the tag only when industry fetches its code for a factory, from \
                     the code host of the adapter's app; on another host nothing holds it",
                );
                match read(host.file) {
                    Ok(kept) => kept
                        .iter()
                        .filter(|k| (&k.repo, &k.version) == (&pair.repo, &pair.version))
                        .for_each(|k| {
                            say(&format!(
                                "this host was told before that its version {} is at the commit {}",
                                k.version, k.commit
                            ));
                        }),
                    Err(e) => say(&e),
                }
                return None;
            }
            Some(format!("plugin {name}: {why}"))
        })
        .collect()
}

/// Holds `p`, whose repository is not public, to its version with what git is
/// `lent`, before its code is fetched with the same.
pub(crate) fn hold_lent<R: Runner + ?Sized>(
    r: &R,
    p: &settings::Plugin,
    lent: &Lent,
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let Some(version) = p.version.clone() else {
        return Ok(());
    };
    let pair = Pair {
        repo: p.repo.clone(),
        commit: p.commit.clone(),
        version,
    };
    let tag = format!("v{}", pair.version);
    let told = crate::releases::told_tags_to(r, &[(&p.repo, tag)], &lent.env, BOUND)
        .pop()
        .unwrap_or_else(|| Err("it was not asked".to_owned()))
        .map_err(|why| lent.clean(why));
    let host = Host {
        file: &r.plugin_records().join("confirmed.json"),
        confirms: "the same command again",
    };
    host.judge(&pair, told, &mut |l| {
        say(&format!("plugin {}: {l}", p.name));
    })
}

/// What this host has to judge an answer by.
struct Host<'a> {
    /// Its record.
    file: &'a Path,
    /// The command a person runs for the record to follow what the
    /// repositories say now.
    confirms: &'a str,
}

impl Host<'_> {
    /// Holds `pair` to what its repository `told`, which the record keeps,
    /// and goes by the record when it told nothing.
    fn judge(
        &self,
        pair: &Pair,
        told: Result<Option<String>, String>,
        say: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        let Host { file, confirms } = self;
        let Pair {
            repo,
            version,
            commit,
        } = pair;
        let wrong = match told {
            Ok(Some(at)) if at == *commit => None,
            Ok(Some(at)) => Some(format!(
                "its version {version} is at the commit {at}, not at {commit}"
            )),
            Ok(None) => Some(format!("{repo} has no tag v{version}")),
            Err(why) => {
                // The command comes before git's words: `industry upgrade`
                // shows the start of the line alone.
                let never = match read(file) {
                    Ok(kept) if kept.contains(pair) => {
                        say(&format!(
                            "{why}; it was confirmed to this host before, so it stands"
                        ));
                        return Ok(());
                    }
                    Ok(_) => "never confirmed to this host, and no answer now".to_owned(),
                    Err(e) => e,
                };
                return Err(format!(
                    "{never}; run {confirms} once its repository answers: {why}"
                ));
            }
        };
        match keep(file, pair, wrong.is_none()) {
            Ok(true) => {}
            Ok(false) => say(&format!(
                "this host's record still has it as confirmed; to take it out, run {confirms}"
            )),
            Err(e) => say(&format!("what its repository told is not kept: {e}")),
        }
        wrong.map_or(Ok(()), Err)
    }
}

/// Puts `pair` in the record, in place of its version at any other commit,
/// or takes it out. False: it had to go out, and this is not root, who alone
/// writes the record.
fn keep(file: &Path, pair: &Pair, confirmed: bool) -> Result<bool, String> {
    let dir = file.parent().unwrap_or(file);
    // One writer at a time, by a file only root opens. The folder's mode is
    // set on one that was there too.
    let lock = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)))
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(dir.join("lock"))
        })
        .and_then(|f| f.lock().map(|()| f));
    let _lock = match lock {
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            return Ok(confirmed || !read(file)?.contains(pair));
        }
        lock => lock.map_err(|e| format!("{}: {e}", dir.display()))?,
    };
    // One that does not parse is left for a person to look at.
    let mut kept = read(file)?;
    if confirmed {
        kept.retain(|k| (&k.repo, &k.version) != (&pair.repo, &pair.version));
        kept.push(pair.clone());
    } else {
        kept.retain(|k| k != pair);
    }
    let bytes = serde_json::to_vec(&kept).map_err(|e| format!("{}: {e}", file.display()))?;
    crate::downloads::write_whole(file, &bytes, Some(0o644))?;
    Ok(true)
}

/// The pairs in the record `file`, none when it is not there.
fn read(file: &Path) -> Result<Vec<Pair>, String> {
    let at = file.display();
    match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| format!("move away {at}, which does not parse")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{at} cannot be read ({e})")),
    }
}

#[cfg(test)]
mod tests;
