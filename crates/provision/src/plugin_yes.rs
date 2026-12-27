//! What a person is asked before a plugin is on for a factory (#3232): what
//! the manifest at a commit asks for against what the settings have, what of
//! it can't be given, and what a yes without a question covers. The words of
//! the manifest are read by the factory's own reader, but for what [`terms`]
//! compares. Nothing here opens a file or a network.

use settings::Plugin;
use std::collections::{BTreeMap, BTreeSet};

use tehas_plugin_manifest::face::{self, Ask, Face, Fit, Kind};

use crate::releases::plain;

/// What a change of an entry comes to.
#[derive(Debug)]
pub struct Weighed {
    /// What a person is shown, a line each.
    pub lines: Vec<String>,
    /// Why it can't be done, whoever says yes.
    pub refused: Vec<String>,
    /// Why it takes a person at a terminal. Empty: a yes that names the
    /// commit covers it.
    pub asks_a_person: Vec<String>,
    /// The `grants` to write.
    pub grants: String,
}

/// Weighs the entry `want`, whose commit and version are found, by
/// `manifest`, the bytes at its commit. `entry` is the one the settings have.
/// `before`, of an update alone, is the manifest at that one's commit, or why
/// it can't be read. Err: there is nothing to show, a line for each reason.
pub fn weigh(
    want: &Plugin,
    entry: Option<&Plugin>,
    before: Option<Result<&[u8], String>>,
    manifest: &[u8],
) -> Result<Weighed, Vec<String>> {
    let read = face::read(manifest, &want.name)
        .map_err(|why| why.iter().map(|w| plain(w)).collect::<Vec<_>>())?;
    let version = want.version.as_deref().unwrap_or_default();
    let fitted = face::version_fits(&format!("v{version}"), read.version.as_deref())
        .map_err(|why| vec![plain(&why)])?;
    let note = fitted.says.as_deref().map(plain);
    // A finding a later reader adds is no yes.
    if !matches!(fitted.fit, Fit::Same | Fit::Numbers | Fit::Unnamed) {
        return Err(vec![
            note.unwrap_or_else(|| "its version is not the tag's".to_owned()),
        ]);
    }

    let ceiling = entry.map(|e| words(&e.ceiling));
    let had = entry.and_then(|e| e.grants.as_deref()).map(words);
    // Grants the entry has stay as they are, but for an update.
    let kept = entry
        .filter(|_| before.is_none())
        .and_then(|e| e.grants.clone());
    let given: Vec<String> = read
        .asks
        .iter()
        .map(|a| match (&kept, had.as_deref()) {
            (Some(_), Some(had)) => the_same(had, &a.word).unwrap_or(&a.word).to_owned(),
            (_, had) => written(&a.word, had, ceiling.as_deref()),
        })
        .collect();

    let mut w = Weighed {
        lines: Vec::new(),
        refused: Vec::new(),
        asks_a_person: Vec::new(),
        grants: kept.clone().unwrap_or_else(|| given.join(" ")),
    };
    w.show(want, entry, &read, &given, note);
    w.against(before.clone(), manifest, &read, had.as_deref(), &given);
    w.lines
        .push(format!("it calls itself \"{}\"", plain(&read.label)));
    w.refuse(&read, kept.as_deref(), ceiling.as_deref());
    w.cover(want, before, &read, entry.is_none(), had.as_deref());
    Ok(w)
}

impl Weighed {
    /// What the plugin is and what it asks for.
    fn show(
        &mut self,
        want: &Plugin,
        entry: Option<&Plugin>,
        read: &Face,
        given: &[String],
        note: Option<String>,
    ) {
        let version = want.version.as_deref().unwrap_or_default();
        self.lines.extend([
            format!("plugin {} from {}", want.name, want.repo),
            format!("commit {}", want.commit),
            format!("version {version}"),
        ]);
        if let Some(had) = entry.and_then(|e| e.version.as_deref())
            && is_older(version, had)
        {
            // It may bring back a fault that was mended.
            let older = format!("version {version} is older than {had}, which the settings have");
            self.lines.push(older.clone());
            self.asks_a_person.push(older);
        }
        if entry.is_some_and(|e| e.version.is_none()) {
            let unknown = format!(
                "the settings have no version of it, so whether {version} is an older one is not known"
            );
            self.lines.push(unknown.clone());
            self.asks_a_person.push(unknown);
        }
        self.lines.extend(note);
        if read.asks.is_empty() {
            self.lines.push("it asks for nothing".to_owned());
        }
        for (ask, given) in read.asks.iter().zip(given) {
            let mut line = format!("it asks for {}", named(ask));
            if *given != ask.word {
                line += &format!("; it gets {}", plain(given));
            }
            self.lines.push(line);
        }
        self.places(read);
        self.lines
            .extend(read.warnings.iter().map(|w| format!("note: {}", plain(w))));
        self.lines.push(match &want.factories[..] {
            [] => "it is on for no factory".to_owned(),
            on => format!("it will be on for {}", on.join(", ")),
        });
    }

    /// The origins it declares, each address once. They are what the manifest
    /// says and not all it may reach: the hosts of an adapter's container
    /// stand elsewhere in it, and no line here says "every host".
    fn places(&mut self, read: &Face) {
        if read.origins.is_empty() {
            return;
        }
        if read.origins.len() > ORIGINS_MAX {
            // What can't be read in one look is no question to say yes to.
            return self.refused.push(format!(
                "it declares {} origins, and a person is shown {ORIGINS_MAX} at most: no setting raises that, so ask who makes the plugin for a version that declares fewer",
                read.origins.len()
            ));
        }
        for (url, credential) in places(read) {
            let of_it = read.origins.iter().filter(|o| o.url == url);
            let ids: Vec<String> = of_it.map(|o| plain(&o.id)).collect();
            self.lines.push(format!(
                "it declares the origin {} ({})",
                place(url, credential),
                ids.join(", ")
            ));
        }
        self.lines.push(
            "this command grants none of them: which it may reach is the factory's own rule. What it may send there is not shown".to_owned(),
        );
    }

    /// What differs between the origins of two manifests, each with its bytes.
    /// What is more than before takes a person, and so does an address of which
    /// the manifest says something that it did not say before.
    fn moved(&mut self, (old, was): (&Face, &[u8]), (read, now): (&Face, &[u8])) {
        if read.origins.len() > ORIGINS_MAX {
            return;
        }
        let (had, has) = (places(old), places(read));
        let (mut more, mut less) = (Vec::new(), Vec::new());
        let mut told = BTreeSet::new();
        for (url, credential) in &has {
            match (had.get(url), credential) {
                (None, _) => more.push(format!(
                    "new origin in this version: {}",
                    place(url, *credential)
                )),
                (Some(false), true) => {
                    told.insert(*url);
                    more.push(format!(
                        "a credential may go there from this version on: {}",
                        plain(url)
                    ));
                }
                (Some(true), false) => {
                    less.push(format!("a credential no longer goes there: {}", plain(url)));
                }
                _ => {}
            }
        }
        // By number: the older manifest may name more than a person can read.
        let gone = had.keys().filter(|url| !has.contains_key(*url)).count();
        if gone > 0 {
            less.push(format!("origins no longer declared: {gone}"));
        }
        let (was, now) = (terms(was), terms(now));
        for url in has.keys().filter(|url| had.contains_key(*url)) {
            // A credential that goes there under the same terms as before is
            // not new, and one that comes to other terms is. An address that is
            // not found here is never taken for one that stands as it was.
            let stood = |alike: &dyn Fn(bool, bool) -> bool| {
                was.get(*url).zip(now.get(*url)).is_some_and(|(was, now)| {
                    now.iter().all(|(terms, new)| {
                        was.iter().any(|(t, old)| t == terms && alike(*old, *new))
                    })
                })
            };
            let terms_stood = stood(&|_, _| true);
            let signed_stood = stood(&|old, new| old || !new) || told.contains(url);
            if !terms_stood || !signed_stood {
                more.push(format!(
                    "the manifest now says something else of the origin {}, such as what may be sent there: compare the manifest at the commit your settings have with the one at the commit above",
                    plain(url)
                ));
            }
        }
        self.lines.extend(more.iter().chain(&less).cloned());
        self.asks_a_person.extend(more);
    }

    /// What differs from what the settings have.
    fn against(
        &mut self,
        before: Option<Result<&[u8], String>>,
        manifest: &[u8],
        read: &Face,
        had: Option<&[&str]>,
        given: &[String],
    ) {
        let updates = before.is_some();
        if let Some(before) = before {
            // One that doesn't read vouches for no origin, as for no ask.
            match before
                .clone()
                .ok()
                .map(|old| (old, face::read(old, &read.name)))
            {
                Some((bytes, Ok(old))) => self.moved((&old, bytes), (read, manifest)),
                _ if read.origins.is_empty() => {}
                _ => {
                    let why = "whether its origins are new is not known: the manifest at the commit the settings have does not read".to_owned();
                    self.lines.push(why.clone());
                    self.asks_a_person.push(why);
                }
            }
            match before.and_then(|old| face::changes(old, manifest).map_err(|why| plain(&why))) {
                Ok(c) => {
                    let list = |what: &str, words: &[String]| {
                        let words: Vec<String> = words.iter().map(|w| plain(w)).collect();
                        (!words.is_empty()).then(|| format!("{what} {}", words.join(", ")))
                    };
                    self.lines.extend(
                        [
                            list("new in this version:", &c.added),
                            list("no longer asked for:", &c.dropped),
                            list("also changed in the manifest:", &c.other),
                        ]
                        .into_iter()
                        .flatten(),
                    );
                }
                Err(why) => {
                    let why = format!(
                        "the manifest at the commit the settings have can't be read, so every ask counts as new: {why}"
                    );
                    self.lines.push(why.clone());
                    self.asks_a_person.push(why);
                }
            }
        }
        let Some(had) = had else { return };
        let more: Vec<String> = given
            .iter()
            .filter(|g| the_same(had, g).is_none())
            .map(|g| plain(g))
            .collect();
        // Nothing else changes grants the entry has.
        if updates && !more.is_empty() {
            self.lines.push(format!(
                "this gives more than the settings have now: {}",
                more.join(", ")
            ));
        }
        match face::unasked(read, had) {
            Ok(words) if words.is_empty() => {}
            Ok(words) => {
                let words: Vec<String> = words.iter().map(|w| plain(w)).collect();
                self.lines
                    .push(format!("granted and not asked for: {}", words.join(", ")));
            }
            Err(why) => self.lines.push(format!(
                "the settings' grants are {}, and do not all read: {}",
                plain(&had.join(" ")),
                plain(&why)
            )),
        }
    }

    /// What nobody's yes gives. `kept` are grants that stay as they are.
    fn refuse(&mut self, read: &Face, kept: Option<&str>, ceiling: Option<&[&str]>) {
        match read.kind {
            Kind::Plugin => {}
            Kind::Adapter => self.refused.push(
                "it is an adapter, by which a factory reaches a code host or a tracker: an adapter comes with a release of tehas or an entry of its own, not by this list".to_owned(),
            ),
            _ => self
                .refused
                .push("it is of a kind that this command does not know".to_owned()),
        }
        let mut over = Vec::new();
        for ask in &read.asks {
            let lacks = |has: &[&str]| the_same(has, &ask.word).is_none();
            let why = if ask.person_path {
                "it needs a grant of its own, which this command does not give"
            } else if !ask.grantable || face::taken_since(&ask.word).is_none() {
                "this release of tehas can't grant it"
            } else if ceiling.is_some_and(lacks) {
                over.push(ask.word.as_str());
                "it is over the plugin's ceiling"
            } else if kept.is_some_and(|kept| lacks(&words(kept))) {
                "the settings' grants lack it: `industry plugin update` asks for them anew"
            } else {
                continue;
            };
            self.refused.push(format!("{}; {why}", named(ask)));
        }
        // Grants that stay may hold a word that nobody asks for.
        for word in kept.map(words).unwrap_or_default() {
            let asked = read
                .asks
                .iter()
                .any(|a| the_same(&[word], &a.word).is_some());
            if !asked && face::taken_since(word).is_none() {
                self.refused.push(format!(
                    "the settings' grants have {}, which no release of tehas is known to take: correct the grants, or upgrade industry if the word is of a newer tehas",
                    plain(word)
                ));
            }
        }
        if let (Some(ceiling), false) = (ceiling, over.is_empty()) {
            self.refused.push(format!(
                "to allow it, a person changes the entry's line to: ceiling = \"{}\"",
                plain(&[ceiling, &over].concat().join(" "))
            ));
        }
    }

    /// What a yes that only names the commit does not cover.
    fn cover(
        &mut self,
        want: &Plugin,
        before: Option<Result<&[u8], String>>,
        read: &Face,
        new: bool,
        had: Option<&[&str]>,
    ) {
        if new {
            return self.asks_a_person.push("it is a new plugin".to_owned());
        }
        let Some(had) = had else {
            return self
                .asks_a_person
                .push("nobody has said yes to what it asks for yet".to_owned());
        };
        // One that does not read vouches for no ask.
        let old = before.map(|old| {
            old.ok()
                .and_then(|old| face::read(old, &want.name).ok())
                .map_or_else(Vec::new, |old| old.asks)
        });
        for ask in &read.asks {
            let asked = old.as_ref().is_none_or(|old| {
                let old: Vec<&str> = old.iter().map(|a| a.word.as_str()).collect();
                the_same(&old, &ask.word).is_some()
            });
            if the_same(had, &ask.word).is_none() || !asked {
                self.asks_a_person.push(format!("new: {}", named(ask)));
            }
        }
    }
}

/// Each address that `read` declares, and whether a credential may go there:
/// the reader says the same of each of its names.
fn places(read: &Face) -> BTreeMap<&str, bool> {
    let each = read.origins.iter();
    each.map(|o| (o.url.as_str(), o.credential)).collect()
}

/// The address `url`, and that a credential may go there where one may.
fn place(url: &str, credential: bool) -> String {
    let said = if credential {
        ", where a credential may go"
    } else {
        ""
    };
    format!("{}{said}", plain(url))
}

/// What a manifest says of each address it names as an origin: the terms of
/// each entry, the same text for the same terms, and whether a credential may go
/// there under them. Of the terms `face` hands on the methods and the body alone.
/// Of a key given twice the last one counts, here as in `face`: both read the
/// bytes as the same JSON value first.
fn terms(manifest: &[u8]) -> BTreeMap<String, Vec<(String, bool)>> {
    let read: serde_json::Value = serde_json::from_slice(manifest).unwrap_or_default();
    let mut all: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for (_, origin) in read["origins"].as_object().into_iter().flatten() {
        let Some(url) = origin["url"].as_str() else {
            continue;
        };
        let said: BTreeSet<String> = origin
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| *key != "credential")
            .map(|(key, value)| {
                let mut each: Vec<String> = match value.as_array() {
                    Some(list) => list.iter().map(ToString::to_string).collect(),
                    None => vec![value.to_string()],
                };
                each.sort();
                format!("{key}: {}", each.join(" "))
            })
            .collect();
        let said = said.into_iter().collect::<Vec<_>>().join("; ");
        let signed = origin["credential"].as_bool() == Some(true);
        all.entry(url.to_owned()).or_default().push((said, signed));
    }
    all
}

/// The most origins that are shown, by their names in the manifest.
const ORIGINS_MAX: usize = 24;

fn words(line: &str) -> Vec<&str> {
    line.split(' ').filter(|w| !w.is_empty()).collect()
}

/// The count of a `model:<count>` word.
fn count(word: &str) -> Option<u64> {
    word.strip_prefix("model:")?.parse().ok()
}

/// The one of `words` that stands for `word`: itself, and for a count of
/// tokens any count.
fn the_same<'a>(words: &[&'a str], word: &str) -> Option<&'a str> {
    let counted = count(word).is_some();
    let same = |w: &&&str| **w == word || counted && count(w).is_some();
    words.iter().find(same).copied()
}

/// What is written for the ask `word`: itself, and for a count of tokens the
/// lowest of the ask, what the entry had and its ceiling.
fn written(word: &str, had: Option<&[&str]>, ceiling: Option<&[&str]>) -> String {
    let Some(asked) = count(word) else {
        return word.to_owned();
    };
    let lowest = [had, ceiling]
        .into_iter()
        .flatten()
        .flat_map(|words| words.iter().filter_map(|w| count(w)))
        .fold(asked, u64::min);
    format!("model:{lowest}")
}

/// The ask's word, and what it lets the plugin do where the reader says it.
fn named(ask: &Ask) -> String {
    let word = plain(&ask.word);
    match ask.does {
        Some(does) => format!("{word}: {}", plain(does)),
        None => word,
    }
}

/// Whether version `a` comes before `b`: by the three numbers, then a
/// pre-release before its release, then by its parts, a number before a word.
fn is_older(a: &str, b: &str) -> bool {
    /// Of a pre-release's part: whether it is a word, the number, the word.
    type Part<'a> = (bool, u64, &'a str);
    fn key(v: &str) -> (Vec<u64>, bool, Vec<Part<'_>>) {
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
        let part = |p| match str::parse::<u64>(p) {
            Ok(n) => (false, n, ""),
            Err(_) => (true, 0, p),
        };
        (
            core.split('.').map(|n| n.parse().unwrap_or(0)).collect(),
            pre.is_none(),
            pre.map(|p| p.split('.').map(part).collect())
                .unwrap_or_default(),
        )
    }
    key(a) < key(b)
}

#[cfg(test)]
mod tests;
