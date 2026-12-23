//! `industry plugin enable` and `industry plugin update` (#3232): the
//! manifest is read at the commit, weighed and shown, a person says yes, and
//! what was shown is written into a clone of the settings repository. No
//! host is touched.

use std::path::Path;

use settings::Plugin;

use crate::create::Runner;
use crate::plugin_at;
use crate::plugin_yes::{Weighed, weigh};

/// What a person asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub name: String,
    pub what: What,
    /// The commit a yes was given to beforehand.
    pub yes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Enable {
        /// The plugin's own repository, of a new one.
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
/// nothing to change. On an Err nothing is written.
pub fn change<R: Runner + ?Sized>(
    r: &R,
    repo: &Path,
    order: &Order,
    ask: Ask<'_>,
    say: &mut dyn FnMut(&str),
) -> Result<Option<Vec<String>>, Stop> {
    let name = &order.name;
    let (settings, shown) = settings::look(repo).map_err(Stop::Settings)?;
    let entry = settings.plugins.iter().find(|p| p.name == *name);
    let Some(mut want) = wanted(&settings, order, entry, say)? else {
        return Ok(None);
    };
    let updates = matches!(order.what, What::Update { .. });

    let version = want.version.clone().unwrap_or_default();
    want.commit = plugin_at::tagged(r, &want.repo, &version)
        .map_err(unanswered)?
        .ok_or_else(|| format!("{} has no tag v{version}", want.repo))?;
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
    let manifest = plugin_at::manifest(r, &want.repo, &want.commit)?;
    let before = entry.filter(|_| updates).map(|e| {
        if e.commit == want.commit {
            Ok(manifest.clone())
        } else {
            plugin_at::manifest(r, &e.repo, &e.commit)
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
    weighed.lines.iter().for_each(|l| say(l));
    if entry == Some(&want) {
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

/// The entry `order` asks for, its commit and grants still to be found, by
/// what the settings alone say. None: there is nothing to change.
fn wanted(
    s: &settings::Settings,
    order: &Order,
    entry: Option<&Plugin>,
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
        let (Some(from), Some(version)) = (from, version) else {
            return Err(format!(
                "industry.toml has no [[plugin]] {name:?}; a new one needs --from, the address of its repository, and --version"
            ));
        };
        settings::plugin_words(Some((name, from)), version)?;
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

/// Why the repository gave no answer, and what is left to a person whose
/// plugin is private: it answers like one that is not there.
fn unanswered(why: String) -> String {
    format!(
        "{why}\nA private repository is not read by this command. Its entry can be written by hand, without a version: clone it, read what it asks for with `tehas plugin check <folder>`, and have the change reviewed. The factory's machine has to be able to fetch it too, which this shows there, as the factory's user: env -u GIT_CONFIG_COUNT GIT_TERMINAL_PROMPT=0 git ls-remote <address>"
    )
}

#[cfg(test)]
mod tests;
