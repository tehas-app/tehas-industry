//! What a caller outside this repository asks of a manifest: plain values,
//! each text of the manifest already safe to print. No network, no files.
//!
//! [`Ask::grantable`] speaks for the release this crate comes from. A
//! factory on an older release may take fewer words: ask [`taken_since`].
//!
//! This module is the one a caller outside this repository builds on. Its
//! types may grow: a [`Fit`] or a [`Kind`] the caller does not know is to be
//! refused, and a [`Body`] it does not know is never shown as none.

use std::collections::BTreeSet;

use tehas_ports::{Class, Exact, Source, Var};

use crate::grant::check;
use crate::manifest::{self, Manifest};
use crate::review::{self, does, Said};
use crate::shapes::git_host;
use crate::shown::{printed, shown};
use crate::{ask_v2, grants, held, is_action_id, is_name, Cap, Grants};

/// One ask of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ask {
    /// The word as a grants line holds it, its argument with it.
    pub word: String,
    /// What it lets the plugin do, in the review's words. None: this
    /// release grants no such word, and for `model:` no count of it.
    pub does: Option<&'static str>,
    /// Whether it holds or answers on a person's path, so it needs a grant
    /// of its own.
    pub person_path: bool,
    /// Whether a grants line of this release takes the word beside the
    /// grantable asks before it. Of two token counts the second is not, nor
    /// is a count out of the line's range: `does` still says what it is,
    /// and a grant of another count answers it.
    pub grantable: bool,
}

/// What a manifest is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    Plugin,
    /// What a factory reaches a code host or a tracker through. It comes
    /// with a release or an entry of its own, not with a grants line.
    Adapter,
}

/// The body that an origin declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Body {
    None,
    /// At most so many bytes.
    Bounded(u64),
}

/// A place in the network that a manifest declares. It gives nothing: an
/// origin is granted by its name, never by these bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Origin {
    /// The manifest's own word for it.
    pub id: String,
    /// `https://` and the host, as a grant names it: lowercase ASCII, so a
    /// name of other letters stands in its `xn--` form.
    pub url: String,
    /// Whether a credential may go there: with the origin itself, with a row
    /// of the adapter's reach alone, or with git. Of two origins with one
    /// address both say the same.
    pub credential: bool,
    /// The methods that it declares, each once and in the order of the
    /// alphabet, so two manifests can be held against each other. Its own
    /// word alone, as its body is: a row of an adapter's reach, or git, may
    /// send more there, and so may another origin with the same address.
    pub methods: Vec<String>,
    pub body: Body,
}

/// What a manifest asks and is, to show a person before a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Face {
    pub name: String,
    pub label: String,
    /// The manifest's own version, when it names one.
    pub version: Option<String>,
    pub asks: Vec<Ask>,
    pub warnings: Vec<String>,
    pub kind: Kind,
    /// Each origin that it declares, asked for or not.
    pub origins: Vec<Origin>,
}

/// What changed from one manifest to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changes {
    /// Each ask by its exact word, as [`Ask::word`] has it. A text that is
    /// no ask at all stands quoted and safe to print.
    pub added: Vec<String>,
    pub dropped: Vec<String>,
    /// The review's lines for each other field that changed.
    pub other: Vec<String>,
}

/// The name a manifest gives itself, for a caller that has only an address:
/// it then calls [`read`] with it. The name's own grammar and the size are
/// all this holds.
pub fn name(bytes: &[u8]) -> Result<String, String> {
    let said = Said::read(bytes).map_err(|why| line(&format!("the manifest {why}")))?;
    match said.text("name") {
        Some(n) if is_name(n) => Ok(n.to_string()),
        Some(n) => Err(format!("name: {} is no plugin name", shown(n, false))),
        None => Err("name: required, a string".to_string()),
    }
}

/// The manifest of the plugin `name`, or each rule it breaks, a line each
/// with its place: each line once, and at most 64 of them before
/// one that counts the rest.
pub fn read(bytes: &[u8], name: &str) -> Result<Face, Vec<String>> {
    let (own, mut why) = match self::name(bytes) {
        Ok(n) if n != name => {
            let other = shown(name, is_name(name));
            let line = format!("name: the manifest is of {n}, not of {other}");
            (n, vec![line])
        }
        _ => (name.to_string(), Vec::new()),
    };
    match manifest::read(bytes, &own) {
        Ok(m) => {
            why.extend(m.origins.iter().filter_map(too_long));
            why.extend(m.origins.iter().filter_map(odd_methods));
            if why.is_empty() {
                return Ok(face(&m));
            }
        }
        Err(more) => why.extend(more.iter().map(|w| line(w))),
    }
    let mut why = once(why);
    if why.len() > LINES_MAX {
        let rest = why.len() - LINES_MAX;
        why.truncate(LINES_MAX);
        why.push(format!("and {rest} more"));
    }
    Err(why)
}

/// The longest a host's name can be.
const HOST_MAX: usize = 253;

/// Why an origin is not shown: the manifest's reader holds each label of its
/// host and not the whole, and no name of the network is longer than this.
fn too_long(o: &manifest::Origin) -> Option<String> {
    let host = o.url.strip_prefix("https://").unwrap_or(&o.url);
    (host.len() > HOST_MAX).then(|| {
        line(&format!(
            "origins[{}].url: its host is over {HOST_MAX} characters, longer than a name can be",
            shown(&o.id, true)
        ))
    })
}

/// The longest method that is shown, and the most of one origin: over all that
/// are registered for HTTP.
const METHOD_MAX: usize = 32;
const METHODS_MAX: usize = 64;

/// Why the methods of an origin are not shown: the manifest's reader takes any
/// word in capitals and any number of them.
fn odd_methods(o: &manifest::Origin) -> Option<String> {
    let why = if o.methods.iter().any(|m| m.len() > METHOD_MAX) {
        format!("a method is over {METHOD_MAX} characters")
    } else if methods(o).len() > METHODS_MAX {
        format!("more than {METHODS_MAX} methods")
    } else {
        return None;
    };
    Some(line(&format!(
        "origins[{}].methods: {why}",
        shown(&o.id, true)
    )))
}

/// The methods of an origin, each once and in order.
fn methods(o: &manifest::Origin) -> Vec<String> {
    let each: BTreeSet<&String> = o.methods.iter().collect();
    each.into_iter().map(|m| plain(m)).collect()
}

/// The most lines of one refusal.
const LINES_MAX: usize = 64;

/// Each text once, where it first stands.
fn once(texts: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = texts;
    out.retain(|t| seen.insert(t.clone()));
    out
}

fn face(m: &Manifest) -> Face {
    let mut taken: Vec<&str> = Vec::new();
    let mut asks = Vec::new();
    for word in &m.asks {
        taken.push(word);
        let grantable = grant_line(&taken).is_ok();
        if !grantable {
            taken.pop();
        }
        asks.push(Ask {
            word: word.clone(),
            does: ask_v2(word).ok().map(|c| does(&c)),
            person_path: held(word),
            grantable,
        });
    }
    Face {
        name: m.name.clone(),
        label: plain(&m.label),
        version: m.version.map(|v| v.to_string()),
        asks,
        warnings: review::warnings(&m.asks),
        kind: match m.kind {
            manifest::Kind::Plugin => Kind::Plugin,
            manifest::Kind::Adapter => Kind::Adapter,
        },
        origins: m
            .origins
            .iter()
            .map(|o| Origin {
                id: plain(&o.id),
                url: plain(&o.url),
                credential: signed(m, o),
                methods: methods(o),
                body: match o.body {
                    manifest::Body::None => Body::None,
                    manifest::Body::Bounded(most) => Body::Bounded(most),
                },
            })
            .collect(),
    }
}

/// Whether a credential may go to the address of `o`, whichever origin of the
/// manifest names it: an origin says so; git signs in there; or a row of the
/// reach sends one, by its class, whatever its origin says (#5515), or in its
/// path or body, where the host fills in a secret ([`secret`]) and the row's
/// class is `none`.
fn signed(m: &Manifest, o: &manifest::Origin) -> bool {
    let sends =
        |r: &&Exact| r.credential != Class::None || r.vars.iter().any(|(name, v)| secret(name, v));
    let reach = m.adapter.iter().flat_map(|a| &a.reach);
    let sent: Vec<&str> = reach
        .flat_map(|r| &r.exact)
        .filter(sends)
        .map(|r| r.origin.as_str())
        .collect();
    let git = m.adapter.as_ref().and_then(|a| a.git_root.as_deref());
    m.origins
        .iter()
        .filter(|x| x.url == o.url)
        .any(|x| x.credential || sent.contains(&x.id.as_str()))
        || git.and_then(git_host) == o.url.strip_prefix("https://")
}

/// Whether the host fills the variable `name` of a row with a secret: what it
/// holds, what it took from an answer, or the one-time code of a sign-in or of
/// a new app, which stands for the credential it is traded for. Its other
/// arguments are a callback, an account's id and a group's name.
fn secret(name: &str, v: &Var) -> bool {
    // Each source by its name, so that a new one is decided here.
    match v.source {
        Source::Holder | Source::Taken => true,
        Source::Argument => name == "code",
        Source::Instance | Source::Intent | Source::Adapter => false,
    }
}

/// `words` as the factory's own reader of a grants line takes them. Err:
/// the word it refuses, and why.
fn grant_line(words: &[&str]) -> Result<Grants, String> {
    let line = [&["0".repeat(40).as_str()], words].concat().join(" ");
    grants(&line)
}

/// The first tehas release whose plugins run. Earlier betas read a grants line
/// too, but refuse `TEHAS_PLUGIN=on`.
const FIRST: &str = "2.1.0-beta.5";
/// The first that takes a skill's id by the Agent Skills specification.
const LONG_SKILL_IDS: &str = "2.3.0-alpha.3";

/// The first release of tehas whose plugins run and whose grants line takes
/// `word`. An older one refuses its settings, and with them every command.
/// None: no release is known to take it, so none may be given it.
///
/// It says nothing of a line as a whole, which may be refused for more than
/// one word: one given twice, or one that wants another setting beside it.
///
/// It stands beside the grammar it tells of. A change of what a grants line
/// takes is a change here, with a word of that form in the test.
#[must_use]
pub fn taken_since(word: &str) -> Option<&'static str> {
    // Each kind by its name, so that a new one is not taken for an old one.
    let line = grant_line(&[word]).ok()?;
    let [cap] = line.caps.as_slice() else {
        return None;
    };
    match cap {
        Cap::Skill(id) if !is_action_id(id) => Some(LONG_SKILL_IDS),
        Cap::View
        | Cap::Product
        | Cap::Model
        | Cap::Action(_)
        | Cap::Skill(_)
        | Cap::Needs(_)
        | Cap::ViewOf(_)
        | Cap::Menu
        | Cap::ModelImages
        | Cap::Tool(_) => Some(FIRST),
        // The one event there is. A new one gets its own release.
        Cap::Hook { .. } => (*cap == Cap::HOOK).then_some(FIRST),
    }
}

/// The longest granted word, as it prints: over any a grants line takes, and
/// under [`LINE_MAX`], so a refusal that opens with it keeps its reason.
const WORD_MAX: usize = 200;

/// The words of a grants list that the manifest does not ask for, which
/// give nothing. Err: a word no grants line takes, or one granted twice.
pub fn unasked(face: &Face, granted: &[&str]) -> Result<Vec<String>, String> {
    if let Some(w) = granted.iter().find(|w| w.is_empty() || w.contains(' ')) {
        return Err(format!("{} is not one word", shown(w, false)));
    }
    if let Some(w) = granted.iter().find(|w| plain(w).len() > WORD_MAX) {
        let word = shown(w, false);
        return Err(format!("{word} is too long for a word of a grants line"));
    }
    let asked: Vec<Cap> = face
        .asks
        .iter()
        .filter_map(|a| ask_v2(&a.word).ok())
        .collect();
    let line = grant_line(granted).map_err(|why| line(&why))?;
    Ok(line
        .caps
        .iter()
        .zip(line.words)
        .filter(|(c, _)| !asked.contains(c))
        .map(|(_, w)| w)
        .collect())
}

/// `text` with each character that does not print escaped.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match c == ' ' || c.is_ascii_graphic() {
            true => c.to_string(),
            false => printed(c),
        })
        .collect()
}

/// The longest line of a refusal, in characters.
const LINE_MAX: usize = 400;

/// A refusal as one line that is safe to print and has an end, held here
/// for every refusal at once.
fn line(why: &str) -> String {
    let safe = plain(why);
    match safe.char_indices().nth(LINE_MAX) {
        Some((at, _)) => format!("{}…", &safe[..at]),
        None => safe,
    }
}

/// What `new` asks and says that `old` did not. Err: one of them is no
/// JSON object, or is over the size of a manifest. It holds neither to the
/// rules: a caller [`read`]s the new one too.
pub fn changes(old: &[u8], new: &[u8]) -> Result<Changes, String> {
    let said = |which: &str, bytes: &[u8]| {
        Said::read(bytes).map_err(|why| line(&format!("the {which} manifest {why}")))
    };
    let c = said("old", old)?.changed(&said("new", new)?);
    let word = |w: String| match check(&w) {
        Ok(()) => w,
        Err(_) => shown(&w, false),
    };
    Ok(Changes {
        added: once(c.added.into_iter().map(word).collect()),
        dropped: once(c.dropped.into_iter().map(word).collect()),
        other: c.other,
    })
}

/// How a release's tag and its manifest's `version` stand to each other.
/// They must agree (tehas-app/tehas-factory#4145).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fit {
    /// They agree.
    Same,
    /// A pre-release tag whose three numbers agree: a manifest cannot name
    /// the rest.
    Numbers,
    /// The manifest names no version.
    Unnamed,
    /// They differ.
    Differs,
}

/// What [`version_fits`] found, and what a person is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Fitted {
    pub fit: Fit,
    /// None: they agree, and nothing needs saying.
    pub says: Option<String>,
}

/// Hold the git tag `tag`, with its `v`, to the `version` of the manifest
/// at it. Err: the tag is no version, with why.
pub fn version_fits(tag: &str, version: Option<&str>) -> Result<Fitted, String> {
    if tag.len() > TAG_MAX {
        return Err(format!(
            "{} is no version tag: it is over {TAG_MAX} bytes",
            shown(tag, false)
        ));
    }
    let (numbers, pre) = tag_parts(tag).ok_or_else(|| {
        format!(
            "{} is no version tag: expected v<major>.<minor>.<patch>, with an optional pre-release part as in v1.2.3-rc.1",
            shown(tag, false)
        )
    })?;
    let (fit, says) = match version {
        None => (
            Fit::Unnamed,
            Some(format!(
                "the manifest at {tag} names no version, so it was not compared with the tag"
            )),
        ),
        Some(v) if v != numbers => (
            Fit::Differs,
            Some(format!(
                "the tag is {tag} and its manifest says {}: a release's tag must match its manifest's version, so its author has to tag a new release",
                shown(v, manifest::numbers(v, 3).is_some())
            )),
        ),
        Some(v) if pre => (
            Fit::Numbers,
            Some(format!(
                "the tag {tag} is a pre-release and its manifest says {v}: a manifest cannot name the pre-release part, so only the numbers were compared"
            )),
        ),
        Some(_) => (Fit::Same, None),
    };
    Ok(Fitted { fit, says })
}

/// The three numbers of a version tag, and whether it is a pre-release.
/// None: no version tag. A pre-release part is dot-separated words of ASCII
/// letters, digits and `-`, a number among them with no leading zero, as
/// semantic versioning has it; a build part is not taken.
fn tag_parts(tag: &str) -> Option<(&str, bool)> {
    let rest = tag.strip_prefix('v')?;
    let (numbers, pre) = match rest.split_once('-') {
        Some((n, p)) => (n, Some(p)),
        None => (rest, None),
    };
    manifest::numbers(numbers, 3)?;
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !(w.len() > 1 && w.starts_with('0') && w.bytes().all(|b| b.is_ascii_digit()))
    };
    pre.is_none_or(|p| p.split('.').all(word))
        .then_some((numbers, pre.is_some()))
}

/// The longest version tag, in bytes.
const TAG_MAX: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_shows_each_character_and_has_an_end() {
        assert_eq!(line("name: a word, \"quoted\""), "name: a word, \"quoted\"");
        assert_eq!(
            line("a\u{1b}\n\u{202e}\u{200b}b"),
            "a\\u{1b}\\n\\u{202e}\\u{200b}b"
        );
        let long = line(&"y".repeat(5000));
        assert_eq!(long.chars().count(), LINE_MAX + 1);
        assert!(long.ends_with('…'));
    }
}
