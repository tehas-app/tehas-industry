//! `industry plugin enable` and `industry plugin update` (#3232): the
//! manifest is read at the commit, weighed and shown, a person says yes, and
//! what was shown is written into a clone of the settings repository. No
//! host is touched.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use settings::Plugin;

use crate::create::Runner;
use crate::plugin_at;
use crate::plugin_clone::{self, Clone as Cloned};
use crate::plugin_pins;
use crate::plugin_yes::{Weighed, weigh};

/// What a person asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub name: String,
    pub what: What,
    /// A clone of the plugin's repository that a person made. The tag and the
    /// manifest are read there and nothing is asked of the network.
    pub clone: Option<PathBuf>,
    /// The commit a yes was given to beforehand.
    pub yes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Enable {
        /// The plugin's own repository, of a new one. With a clone it is the
        /// clone's `origin` where it is not given.
        from: Option<String>,
        /// With no `v`.
        version: Option<String>,
        /// Each factory there is with None.
        factories: Option<Vec<String>>,
    },
    Update {
        version: String,
    },
}

/// How a yes is asked for: a question put, true for a yes. None where nobody
/// can answer or see what is shown.
pub type Ask<'a> = Option<&'a mut dyn FnMut() -> bool>;

/// Why nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The settings can't be read as they are.
    Settings(String),
    Refused(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Refused(why)
    }
}

/// Carries out `order` on the settings in `repo`. Returns the factories the
/// plugin is on for when the file was changed, and None when there was
/// nothing to change. On an Err nothing is written. `words` are the kit's.
pub fn change<R: Runner + ?Sized>(
    r: &R,
    repo: &Path,
    order: &Order,
    words: &[&str],
    ask: Ask<'_>,
    say: &mut dyn FnMut(&str),
) -> Result<Option<Vec<String>>, Stop> {
    let name = &order.name;
    let (settings, shown, envs) = settings::look(repo).map_err(Stop::Settings)?;
    let entry = settings.plugins.iter().find(|p| p.name == *name);
    // While no factory is given a plugin, a line put there would do nothing
    // but start the gate.
    let needs = |p: &Plugin| {
        if words.contains(&factory_api::PLUGIN_FLEET) {
            still_needed(&settings, &envs, p)
        } else {
            Vec::new()
        }
    };
    let source = match &order.clone {
        Some(dir) => Source::Clone(Cloned::at(r, dir)?),
        None => Source::Net(r),
    };
    let origin = source.origin();
    let Some(mut want) = wanted(&settings, order, entry, origin.as_ref(), say)? else {
        entry.map(needs).iter().flatten().for_each(|l| say(l));
        return Ok(None);
    };
    let updates = matches!(order.what, What::Update { .. });
    none_off(&envs, &want, entry)?;

    let version = want.version.clone().unwrap_or_default();
    want.commit = source.tagged(&want, &version, entry.is_none())?;
    let moved = entry
        .filter(|e| e.version == want.version && e.commit != want.commit)
        .map(|e| {
            format!(
                "the tag v{version} was moved: it was at {} and is at {}",
                e.commit, want.commit
            )
        });
    if let Some(moved) = &moved {
        if !updates {
            return Err(Stop::Refused(format!(
                "{moved}; `industry plugin update` takes the new commit"
            )));
        }
        say(moved);
    }
    if let Some(yes) = order.yes.as_ref().filter(|yes| **yes != want.commit) {
        return Err(Stop::Refused(format!(
            "--yes names the commit {yes}, and v{version} is at {}",
            want.commit
        )));
    }
    let manifest = source.manifest(&want.repo, &want.commit)?;
    let before = entry.filter(|_| updates).map(|e| {
        if e.commit == want.commit {
            Ok(manifest.clone())
        } else {
            source.manifest(&e.repo, &e.commit)
        }
    });
    let before = before.as_ref().map(|b| b.as_deref().map_err(Clone::clone));
    let mut weighed = weigh(&want, entry, before, &manifest).map_err(|why| {
        format!(
            "plugin {name}: the manifest at {} is refused:\n{}",
            want.commit,
            why.join("\n")
        )
    })?;
    weighed.asks_a_person.extend(moved);
    if entry.is_none() {
        want.ceiling.clone_from(&weighed.grants);
    }
    want.grants = Some(weighed.grants.clone());
    weighed
        .refused
        .extend(too_old(&settings, &want, entry, updates));
    weighed.lines.iter().for_each(|l| say(l));
    source
        .word(&want, origin.as_ref())
        .iter()
        .for_each(|l| say(l));
    // Of a change that is refused no line is asked for, and settings that have
    // it so already are no less wrong.
    if weighed.refused.is_empty() {
        needs(&want).iter().for_each(|l| say(l));
    }
    if entry == Some(&want) && weighed.refused.is_empty() {
        say(&format!(
            "plugin {name}: the settings have it so; nothing changed"
        ));
        return Ok(None);
    }
    settings::plugin_put(repo, &shown, &want, || {
        agreed(&weighed, order.yes.is_some(), ask)
    })?;
    Ok(Some(want.factories))
}

/// Where the tag and the manifest are read.
enum Source<'a, R: ?Sized> {
    /// The plugin's repository, asked as a stranger.
    Net(&'a R),
    Clone(Cloned<'a, R>),
}

impl<R: Runner + ?Sized> Source<'_, R> {
    /// The address the clone came from, None without a clone.
    fn origin(&self) -> Option<Result<String, String>> {
        match self {
            Source::Net(_) => None,
            Source::Clone(c) => Some(c.origin()),
        }
    }

    /// The commit of the tag of `version`, for the entry `want`, a `new` one
    /// or not.
    fn tagged(&self, want: &Plugin, version: &str, new: bool) -> Result<String, String> {
        match self {
            Source::Net(r) => plugin_at::tagged(*r, &want.repo, version)
                .map_err(|why| unanswered(&why, want, new))?
                .ok_or_else(|| format!("{} has no tag v{version}", want.repo)),
            Source::Clone(c) => c.tagged(version)?.ok_or_else(|| {
                format!(
                    "the clone {} has no tag v{version}; fetch it there with your own account: git fetch --tags",
                    c.named
                )
            }),
        }
    }

    fn manifest(&self, repo: &str, commit: &str) -> Result<Vec<u8>, String> {
        match self {
            Source::Net(r) => plugin_at::manifest(*r, repo, commit),
            Source::Clone(c) => c.manifest(commit),
        }
    }

    /// Whose word the tag is, and the clone's `origin` where another address
    /// than that is written.
    fn word(&self, want: &Plugin, origin: Option<&Result<String, String>>) -> Vec<String> {
        let Source::Clone(c) = self else {
            return Vec::new();
        };
        let version = want.version.as_deref().unwrap_or_default();
        let mut lines = vec![format!(
            "read from the clone {}: that v{version} is this commit is the clone's own word, and {} was not asked",
            c.named, want.repo
        )];
        match origin {
            Some(Ok(origin)) if *origin != want.repo => lines.push(format!(
                "the clone came from another address than the entry has: {}",
                plugin_clone::shown(origin)
            )),
            Some(Err(why)) => lines.push(why.clone()),
            _ => {}
        }
        lines
    }
}

/// The entry `order` asks for, its commit and grants still to be found, by
/// what the settings and the clone's `origin` say. None: there is nothing to change.
fn wanted(
    s: &settings::Settings,
    order: &Order,
    entry: Option<&Plugin>,
    origin: Option<&Result<String, String>>,
    say: &mut dyn FnMut(&str),
) -> Result<Option<Plugin>, String> {
    let name = &order.name;
    let (from, version, factories) = match &order.what {
        What::Update { version } => {
            let mut want = entry
                .cloned()
                .ok_or_else(|| format!("industry.toml has no [[plugin]] {name:?}"))?;
            settings::plugin_words(None, version)?;
            want.version = Some(version.clone());
            return Ok(Some(want));
        }
        What::Enable {
            from,
            version,
            factories,
        } => (from, version, factories),
    };
    let mut named: Vec<String> = match factories {
        None => s.factories.keys().cloned().collect(),
        Some(named) => named.clone(),
    };
    named.sort_unstable();
    named.dedup();
    if let Some(f) = named.iter().find(|f| !s.factories.contains_key(*f)) {
        return Err(format!("no factory {f:?} in the settings"));
    }
    if named.is_empty() {
        return Err("the settings have no factory".to_owned());
    }
    let Some(e) = entry else {
        let new = || {
            format!(
                "industry.toml has no [[plugin]] {name:?}; a new one needs --from, the address of its repository, or --clone, and --version"
            )
        };
        let version = version.as_ref().ok_or_else(new)?;
        let from = match (from, origin) {
            (Some(from), _) => {
                settings::plugin_words(Some((name, from)), version)?;
                from
            }
            // As it stands: one of another form is never turned into an address.
            (None, Some(origin)) => {
                let other = "--from https://... gives the address to write";
                let origin = origin.as_ref().map_err(|why| format!("{why}; {other}"))?;
                settings::plugin_words(Some((name, origin)), version).map_err(|why| {
                    let origin = plugin_clone::shown(origin);
                    format!("{why}\nThe clone's origin is {origin}; {other}")
                })?;
                origin
            }
            (None, None) => return Err(new()),
        };
        return Ok(Some(Plugin {
            name: name.clone(),
            repo: from.clone(),
            commit: String::new(),
            ceiling: String::new(),
            version: Some(version.clone()),
            grants: None,
            factories: named,
        }));
    };
    if let Some(from) = from.as_ref().filter(|from| **from != e.repo) {
        return Err(format!(
            "plugin {name} is from {} in the settings, not from {from:?}; `industry plugin update` changes its version, and another address is a person's edit",
            e.repo
        ));
    }
    if let Some(version) = version.as_ref().filter(|v| Some(*v) != e.version.as_ref()) {
        return Err(format!(
            "plugin {name} is at {} in the settings, not at {version:?}; `industry plugin update` changes it",
            e.version.as_deref().unwrap_or("no version")
        ));
    }
    let (on, new): (Vec<String>, Vec<String>) =
        named.into_iter().partition(|f| e.factories.contains(f));
    if !on.is_empty() {
        say(&format!("plugin {name}: on already for {}", on.join(", ")));
    }
    if new.is_empty() {
        say("nothing changed");
        return Ok(None);
    }
    if e.version.is_none() {
        return Err(format!(
            "plugin {name} has no version in the settings, so what its commit is cannot be asked; `industry plugin update` gives it one"
        ));
    }
    let mut want = e.clone();
    want.factories.extend(new);
    Ok(Some(want))
}

/// Why factories of `want` can't be given it, a line each, by the release that
/// the settings have each at, and the ways out. An update gives it to all of
/// them anew, and an enable to those that join.
fn too_old(
    s: &settings::Settings,
    want: &Plugin,
    was: Option<&Plugin>,
    updates: bool,
) -> Vec<String> {
    let has = |f: &String| was.is_some_and(|e| e.factories.contains(f));
    let grants = want.grants.as_deref().unwrap_or_default();
    let mut lines: Vec<String> = want
        .factories
        .iter()
        .filter(|f| updates || !has(f))
        .filter_map(|f| plugin_pins::too_old(s.factories.get(f)?, grants))
        .collect();
    if !lines.is_empty() {
        let other = if updates {
            "turn the plugin off for those with `industry plugin disable`"
        } else {
            "leave those out: --factory names the others"
        };
        lines.push(format!("upgrade each factory named here first, or {other}"));
    }
    lines
}

/// Err where a person switched plugins off for a factory that joins. What its
/// `instance.env` says there is never repeated: it can be anything.
fn none_off(
    envs: &BTreeMap<String, String>,
    want: &Plugin,
    was: Option<&Plugin>,
) -> Result<(), String> {
    let joins = |f: &&String| !was.is_some_and(|e| e.factories.contains(*f));
    let off = |f: &&String| envs.get(*f).and_then(|e| plugin_pins::switch(e)) == Some(false);
    let off: Vec<&str> = want
        .factories
        .iter()
        .filter(joins)
        .filter(off)
        .map(String::as_str)
        .collect();
    if off.is_empty() {
        return Ok(());
    }
    Err(format!(
        "plugins are switched off for {}, by {} in its instance.env; set that to `on` there first, or name the other factories with --factory",
        off.join(", "),
        plugin_pins::SWITCH
    ))
}

/// What each factory of `p` still needs in its own `instance.env`, a file no
/// command of industry changes, before it runs the plugin.
fn still_needed(
    s: &settings::Settings,
    envs: &BTreeMap<String, String>,
    p: &Plugin,
) -> Vec<String> {
    let line = format!("{}=on", plugin_pins::SWITCH);
    let mut lines = Vec::new();
    let mut missing = false;
    for f in &p.factories {
        let env = envs.get(f).map_or("", String::as_str);
        let file = format!("factories/{f}/instance.env");
        match plugin_pins::switch(env) {
            Some(true) => {}
            Some(false) => lines.push(format!(
                "factory {f} runs no plugin: {file} has them switched off, and this leaves it so"
            )),
            None => {
                missing = true;
                lines.push(format!(
                    "factory {f} runs no plugin until {file} has the line {line}"
                ));
            }
        }
        let domain = s.factories.get(f).and_then(|f| f.domain.as_deref());
        let unset = plugin_pins::unset(domain, env, p.grants.as_deref().unwrap_or_default());
        if !unset.is_empty() {
            lines.push(format!(
                "factory {f} can't serve the view or action of this plugin until {file} sets {}; it may refuse every command without, its switch on or off",
                unset.join(" and ")
            ));
        }
    }
    if missing {
        lines.push(format!(
            "{line} lets a factory run every plugin that industry.toml has on for it, and starts its gate for plugins' views, whose unit fails until the factory has both a domain and TEHAS_PLUGIN_ACCESS"
        ));
    }
    lines
}

/// Err unless what was shown can be given and somebody said yes to it.
fn agreed(w: &Weighed, yes: bool, ask: Ask<'_>) -> Result<(), String> {
    let list = |what: &str, why: &[String]| Err(format!("{what}:\n{}", why.join("\n")));
    if !w.refused.is_empty() {
        return list("nothing is written, as this cannot be given", &w.refused);
    }
    if yes {
        if w.asks_a_person.is_empty() {
            return Ok(());
        }
        return list(
            "nothing is written, as --yes does not cover this; run it at a terminal without --yes",
            &w.asks_a_person,
        );
    }
    let Some(ask) = ask else {
        return Err(
            "nothing is written, as nobody can answer here: run it at a terminal, or give the commit you say yes to with --yes"
                .to_owned(),
        );
    };
    if ask() {
        Ok(())
    } else {
        Err("nothing is written, as the answer was not yes".to_owned())
    }
}

/// Why the repository gave no answer, and the way for a person whose plugin
/// is private: it answers like one that is not there.
fn unanswered(why: &str, want: &Plugin, new: bool) -> String {
    let Plugin { name, repo, .. } = want;
    let was = if new {
        ""
    } else {
        "\nIf its repository answered before and does not now, find out why first: a change of hands looks the same."
    };
    format!(
        r#"{why}
A private repository is not read by this command, as it has no account for one. If this one is private, let the command read a clone of yours:{was}
1. Clone it with your own account, outside the settings' own folder: git clone {repo} {name}
2. Run this command again with the path of that folder, such as `--clone {name}`: it reads the tag and the manifest there, and asks no network.
Industry fetches the plugin's code for the factory, so the adapter's app that industry acts as needs to be installed on that repository. On another code host than that app's, the factory fetches it itself, with a git credential helper in the ~/.gitconfig of its user. This tries the helper, on the factory's machine and as that user: env -u GIT_CONFIG_COUNT GIT_TERMINAL_PROMPT=0 git ls-remote {repo}"#
    )
}

#[cfg(test)]
mod tests;
