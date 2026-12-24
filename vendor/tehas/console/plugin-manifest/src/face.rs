//! What a caller outside this repository asks of a manifest: plain values,
//! each text of the manifest already safe to print. No network, no files.
//!
//! [`Ask::grantable`] speaks for the release this crate comes from. A
//! factory on an older release may grant less: ask that factory, or refuse.
//!
//! This module is the one a caller outside this repository builds on. Its
//! types may grow: a [`Fit`] the caller does not know is to be refused.

use std::collections::BTreeSet;

use crate::grant::check;
use crate::manifest::{self, Manifest};
use crate::review::{self, does, Said};
use crate::shown::{printed, shown};
use crate::{ask_v2, grants, held, is_name, Cap, Grants};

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
        Ok(m) if why.is_empty() => return Ok(face(&m)),
        Ok(_) => {}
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
    }
}

/// `words` as the factory's own reader of a grants line takes them. Err:
/// the word it refuses, and why.
fn grant_line(words: &[&str]) -> Result<Grants, String> {
    let line = [&["0".repeat(40).as_str()], words].concat().join(" ");
    grants(&line)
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
