//! Cycle scoring rubrics (spec `docs/specs/2026-11-09-cycle-scoring.md`,
//! "Rubrics"): the file format, its parser and checks, and which rubrics
//! apply to a factory.
//!
//! A rubric is a markdown file with one criterion. Its header, between two
//! `---` lines, holds the name, a one-line description, optional traits, the
//! pass line and the labels with their scores. Its body says what to assess
//! (`**Rubric**`) and what the reason names (`**Reason**`):
//!
//! ```markdown
//! ---
//! name: Redundant tests
//! description: "Whether the cycle wrote the tests the project asks for."
//! traits: ["lang=rust"]   # optional: only factories with every word
//! pass: 0.8               # a score at or above it passes
//! labels:
//!   - value: "as_asked"
//!     description: "..."
//!     score: 1
//!   - value: "some_redundant"
//!     description: "..."
//!     score: 0.8
//! ---
//! **Rubric**
//!
//! What to assess.
//!
//! **Reason**
//!
//! What the reason names.
//! ```
//!
//! The header is a small, fixed subset of YAML, read by hand so that
//! anything outside it is refused rather than guessed at: `key: value`
//! lines, double-quoted or plain scalars, a one-line `[...]` list for
//! `traits`, the `labels` list, and `#` comments.
//!
//! Loading fails closed (AGENTS.md rule 2): one malformed file refuses the
//! whole set, so no cycle is scored against a part of the rubrics.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

/// One answer a model may give, and what it scores.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub value: String,
    pub description: String,
    pub score: f64,
}

/// One parsed and checked rubric.
#[derive(Clone, Debug, PartialEq)]
pub struct Rubric {
    pub name: String,
    pub description: String,
    /// Trait words a factory must all hold for the rubric to apply. Empty
    /// applies to every factory.
    pub traits: Vec<String>,
    /// A score at or above it passes. Always one of the label scores.
    pub pass: f64,
    pub labels: Vec<Label>,
    /// The markdown after the header, trimmed.
    pub body: String,
}

impl Rubric {
    /// The score of a label, or `None` for a label the rubric does not have.
    pub fn score(&self, label: &str) -> Option<f64> {
        self.labels
            .iter()
            .find(|l| l.value == label)
            .map(|l| l.score)
    }

    pub fn passes(&self, score: f64) -> bool {
        score >= self.pass
    }

    /// Whether every trait word of the rubric is among the factory's.
    pub fn applies_to(&self, factory_traits: &[String]) -> bool {
        self.traits.iter().all(|t| factory_traits.contains(t))
    }
}

/// Why a rubric or a set was refused. `file` names the rubric file when
/// one is to blame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub file: Option<String>,
    pub reason: String,
}

impl Error {
    fn new(reason: impl Into<String>) -> Error {
        Error {
            file: None,
            reason: reason.into(),
        }
    }

    fn in_file(file: &str, reason: impl Into<String>) -> Error {
        Error {
            file: Some(file.to_string()),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{file}: {}", self.reason),
            None => f.write_str(&self.reason),
        }
    }
}

impl std::error::Error for Error {}

/// The `shape` values of the millwright's trait vocabulary. The same list
/// as `mw_trait_shapes` in `skills/millwright/scripts/mw-env.sh`; a test
/// keeps the two in step.
pub const SHAPES: &[&str] = &[
    "hello",
    "api",
    "monolith",
    "fullstack",
    "cli",
    "library",
    "platform",
];

/// Whether a word is `key=value` from the millwright's trait vocabulary
/// (`skills/millwright/traits/README.md`), by the same rules as
/// `mw_trait_ok` in `mw-env.sh`.
pub fn trait_ok(word: &str) -> bool {
    let Some((key, value)) = word.split_once('=') else {
        return false;
    };
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let lower_digit = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    match key {
        "lang" => {
            first.is_ascii_lowercase()
                && chars.all(|c| lower_digit(c) || matches!(c, '+' | '#' | '_' | '-'))
        }
        "shape" => SHAPES.contains(&value),
        "tests" => lower_digit(first) && chars.all(|c| lower_digit(c) || matches!(c, '_' | '-')),
        "gate" => matches!(value, "short" | "long"),
        "ui" => matches!(value, "yes" | "no"),
        _ => false,
    }
}

/// Reads a factory's `MW_TRAITS`: space-separated words, each from the
/// vocabulary.
pub fn parse_traits(mw_traits: &str) -> Result<Vec<String>, Error> {
    mw_traits
        .split_whitespace()
        .map(|w| {
            if trait_ok(w) {
                Ok(w.to_string())
            } else {
                Err(Error::new(format!("trait {w:?} is not in the vocabulary")))
            }
        })
        .collect()
}

/// Parses and checks one rubric file's text.
pub fn parse(text: &str) -> Result<Rubric, Error> {
    let (header, body) = split(text)?;
    let fields = header_fields(header)?;
    let mut name = None;
    let mut description = None;
    let mut traits = None;
    let mut pass = None;
    let mut labels = None;
    for (key, value) in fields {
        let seen = match key.as_str() {
            "name" => name.replace(text_value(&key, value)?).is_some(),
            "description" => description.replace(text_value(&key, value)?).is_some(),
            "traits" => traits.replace(trait_list(value)?).is_some(),
            "pass" => pass.replace(score_value(&key, value)?).is_some(),
            "labels" => labels.replace(label_list(value)?).is_some(),
            _ => return Err(Error::new(format!("unknown key {key:?}"))),
        };
        if seen {
            return Err(Error::new(format!("key {key:?} given twice")));
        }
    }
    let missing = |k: &str| Error::new(format!("key {k:?} is missing"));
    let rubric = Rubric {
        name: name.ok_or_else(|| missing("name"))?,
        description: description.ok_or_else(|| missing("description"))?,
        traits: traits.unwrap_or_default(),
        pass: pass.ok_or_else(|| missing("pass"))?,
        labels: labels.ok_or_else(|| missing("labels"))?,
        body: body.to_string(),
    };
    if !rubric.labels.iter().any(|l| l.score == rubric.pass) {
        return Err(Error::new(format!(
            "pass {} is not the score of any label",
            rubric.pass
        )));
    }
    for heading in ["**Rubric**", "**Reason**"] {
        if !rubric.body.lines().any(|l| l.trim() == heading) {
            return Err(Error::new(format!("the body has no {heading} section")));
        }
    }
    Ok(rubric)
}

/// A checked set of rubrics, each with the file it came from, in file
/// order.
#[derive(Clone, Debug, PartialEq)]
pub struct RubricSet {
    rubrics: Vec<(String, Rubric)>,
}

impl RubricSet {
    /// Checks a set: at least one rubric, and no two of the same name with
    /// the same traits, since those would tie for every factory they apply
    /// to.
    pub fn new(rubrics: Vec<(String, Rubric)>) -> Result<RubricSet, Error> {
        if rubrics.is_empty() {
            return Err(Error::new("no rubrics"));
        }
        for (i, (file, a)) in rubrics.iter().enumerate() {
            for (other, b) in &rubrics[..i] {
                let set = |r: &Rubric| r.traits.iter().cloned().collect::<BTreeSet<_>>();
                if a.name == b.name && set(a) == set(b) {
                    return Err(Error::in_file(
                        file,
                        format!(
                            "rubric {:?} has the same traits as {other}, so the two tie",
                            a.name
                        ),
                    ));
                }
            }
        }
        Ok(RubricSet { rubrics })
    }

    /// Every rubric with its file.
    pub fn rubrics(&self) -> &[(String, Rubric)] {
        &self.rubrics
    }

    /// The rubrics that apply to a factory with these traits: per name, the
    /// one whose traits the factory holds with the most words. Two of the
    /// same name with the most words tie, and a tie refuses the set for
    /// that factory.
    pub fn select(&self, factory_traits: &[String]) -> Result<Vec<&Rubric>, Error> {
        let applies: Vec<&(String, Rubric)> = self
            .rubrics
            .iter()
            .filter(|(_, r)| r.applies_to(factory_traits))
            .collect();
        let mut chosen: Vec<&Rubric> = Vec::new();
        for (_, r) in &applies {
            if chosen.iter().any(|c| c.name == r.name) {
                continue;
            }
            let same: Vec<&(String, Rubric)> = applies
                .iter()
                .copied()
                .filter(|(_, o)| o.name == r.name)
                .collect();
            let most = same.iter().map(|(_, o)| o.traits.len()).max().unwrap_or(0);
            let best: Vec<&(String, Rubric)> = same
                .into_iter()
                .filter(|(_, o)| o.traits.len() == most)
                .collect();
            if let [(a, _), (b, _), ..] = best.as_slice() {
                return Err(Error::in_file(
                    b,
                    format!(
                        "rubric {:?} ties with {a} for traits {:?}",
                        r.name,
                        factory_traits.join(" ")
                    ),
                ));
            }
            chosen.push(&best[0].1);
        }
        Ok(chosen)
    }
}

/// Loads every `*.md` file of a directory but `README.md` as a rubric, in
/// file name order. Any file that does not parse, or a set that does not
/// check, refuses the whole directory.
pub fn load_dir(dir: &Path) -> Result<RubricSet, Error> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(Error::new(format!(
                "{}: a file name that is not UTF-8",
                dir.display()
            )));
        };
        if name.ends_with(".md") && name != "README.md" {
            files.push(name.to_string());
        }
    }
    files.sort();
    let mut rubrics = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(dir.join(&file))
            .map_err(|e| Error::in_file(&file, format!("cannot read: {e}")))?;
        let rubric = parse(&text).map_err(|e| Error::in_file(&file, e.reason))?;
        rubrics.push((file, rubric));
    }
    RubricSet::new(rubrics)
}

/// Splits the text into the header between the first two `---` lines and
/// the trimmed body after them.
fn split(text: &str) -> Result<(&str, &str), Error> {
    if text.contains('\r') {
        return Err(Error::new("carriage returns are not allowed"));
    }
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| Error::new("the file does not start with a --- line"))?;
    let end = if rest.starts_with("---\n") {
        0
    } else {
        rest.find("\n---\n")
            .map(|i| i + 1)
            .ok_or_else(|| Error::new("the header has no closing --- line"))?
    };
    let body = rest[end + 4..].trim();
    if body.is_empty() {
        return Err(Error::new("the body is empty"));
    }
    Ok((&rest[..end], body))
}

/// A header value before it is read as a field: a scalar on the key's line,
/// or the indented lines under a key with nothing after its colon.
enum Value<'a> {
    Inline(&'a str),
    Block(Vec<&'a str>),
}

/// The header's top-level `key: value` pairs in order.
fn header_fields(header: &str) -> Result<Vec<(String, Value<'_>)>, Error> {
    let mut fields: Vec<(String, Value)> = Vec::new();
    for line in header.lines() {
        if is_blank(line) {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            match fields.last_mut() {
                Some((_, Value::Block(lines))) => lines.push(line),
                _ => return Err(Error::new(format!("unexpected indented line {line:?}"))),
            }
            continue;
        }
        let (key, rest) = key_value(line)?;
        let value = if is_blank(rest) {
            Value::Block(Vec::new())
        } else {
            Value::Inline(rest)
        };
        fields.push((key.to_string(), value));
    }
    Ok(fields)
}

fn is_blank(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

/// Splits `key: rest` where the key is lower-case letters.
fn key_value(line: &str) -> Result<(&str, &str), Error> {
    let bad = || Error::new(format!("not a key: value line: {line:?}"));
    let (key, rest) = line.split_once(':').ok_or_else(bad)?;
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_lowercase()) {
        return Err(bad());
    }
    if !rest.is_empty() && !rest.starts_with(' ') {
        return Err(bad());
    }
    Ok((key, rest.trim_start()))
}

fn inline<'a>(key: &str, value: Value<'a>) -> Result<&'a str, Error> {
    match value {
        Value::Inline(s) => Ok(s),
        Value::Block(_) => Err(Error::new(format!("key {key:?} has no value"))),
    }
}

/// A non-empty scalar.
fn text_value(key: &str, value: Value) -> Result<String, Error> {
    let s = scalar(inline(key, value)?)?;
    if s.trim().is_empty() {
        return Err(Error::new(format!("key {key:?} is empty")));
    }
    Ok(s)
}

/// A number from 0 to 1.
fn score_value(key: &str, value: Value) -> Result<f64, Error> {
    let s = scalar(inline(key, value)?)?;
    let n: f64 = s
        .parse()
        .map_err(|_| Error::new(format!("{key} {s:?} is not a number")))?;
    if !(0.0..=1.0).contains(&n) {
        return Err(Error::new(format!("{key} {s} is not from 0 to 1")));
    }
    Ok(n)
}

/// One scalar with any trailing comment cut: a double-quoted string with
/// `\"` and `\\` escapes, or plain text that does not start with a YAML
/// indicator this reader does not handle.
fn scalar(s: &str) -> Result<String, Error> {
    let s = s.trim();
    if let Some(quoted) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = quoted.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    let rest = quoted[i + 1..].trim_start();
                    if !rest.is_empty() && !rest.starts_with('#') {
                        return Err(Error::new(format!("text after a quoted value: {s:?}")));
                    }
                    return Ok(out);
                }
                '\\' => match chars.next() {
                    Some((_, e @ ('"' | '\\'))) => out.push(e),
                    _ => {
                        return Err(Error::new(format!(
                            "an escape other than \\\" or \\\\: {s:?}"
                        )));
                    }
                },
                c => out.push(c),
            }
        }
        return Err(Error::new(format!("an unclosed quote: {s:?}")));
    }
    let plain = match s.find(" #") {
        Some(i) => s[..i].trim_end(),
        None => s,
    };
    if plain.is_empty()
        || plain == "-"
        || plain.starts_with("- ")
        || plain.starts_with([
            '\'', '[', ']', '{', '}', '&', '*', '!', '|', '>', '%', '@', '`', '#',
        ])
    {
        return Err(Error::new(format!(
            "a value this reader does not take: {s:?}"
        )));
    }
    if plain.contains(": ") {
        return Err(Error::new(format!(
            "a plain value with \": \" in it: {s:?}"
        )));
    }
    Ok(plain.to_string())
}

/// `traits: ["lang=rust", "ui=yes"]`: unique words from the vocabulary.
fn trait_list(value: Value) -> Result<Vec<String>, Error> {
    let s = inline("traits", value)?.trim();
    let bad = || Error::new(format!("traits must be a one-line [...] list: {s:?}"));
    let inner = s.strip_prefix('[').ok_or_else(bad)?;
    let close = inner.rfind(']').ok_or_else(bad)?;
    let after = inner[close + 1..].trim_start();
    if !after.is_empty() && !after.starts_with('#') {
        return Err(bad());
    }
    let inner = inner[..close].trim();
    if inner.is_empty() {
        return Err(Error::new("traits is an empty list: leave it out instead"));
    }
    let mut words = Vec::new();
    for item in inner.split(',') {
        let word = scalar(item)?;
        if !trait_ok(&word) {
            return Err(Error::new(format!(
                "trait {word:?} is not in the vocabulary"
            )));
        }
        if words.contains(&word) {
            return Err(Error::new(format!("trait {word:?} given twice")));
        }
        words.push(word);
    }
    Ok(words)
}

/// The `labels` block: items of `value`, `description` and `score`, the
/// fields of an item indented two past its dash.
fn label_list(value: Value) -> Result<Vec<Label>, Error> {
    let Value::Block(lines) = value else {
        return Err(Error::new("labels must be a list under the key"));
    };
    let mut items: Vec<Vec<(String, &str)>> = Vec::new();
    let mut dash = None;
    for line in lines.into_iter().filter(|l| !is_blank(l)) {
        if line.contains('\t') {
            return Err(Error::new("tabs are not allowed in labels"));
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim_start();
        let field = if let Some(rest) = trimmed.strip_prefix("- ") {
            if *dash.get_or_insert(indent) != indent {
                return Err(Error::new(format!("a label item out of line: {line:?}")));
            }
            items.push(Vec::new());
            rest
        } else {
            if dash.map(|d| d + 2) != Some(indent) {
                return Err(Error::new(format!("a label field out of line: {line:?}")));
            }
            trimmed
        };
        let (key, rest) = key_value(field)?;
        let item = items
            .last_mut()
            .ok_or_else(|| Error::new("a label field before any item"))?;
        if item.iter().any(|(k, _)| k == key) {
            return Err(Error::new(format!("label key {key:?} given twice")));
        }
        item.push((key.to_string(), rest));
    }
    if items.len() < 2 {
        return Err(Error::new("a rubric needs at least two labels"));
    }
    let mut labels: Vec<Label> = Vec::new();
    for item in items {
        let mut value = None;
        let mut description = None;
        let mut score = None;
        for (key, rest) in item {
            match key.as_str() {
                "value" => value = Some(text_value(&key, Value::Inline(rest))?),
                "description" => description = Some(text_value(&key, Value::Inline(rest))?),
                "score" => score = Some(score_value(&key, Value::Inline(rest))?),
                _ => return Err(Error::new(format!("unknown label key {key:?}"))),
            }
        }
        let value = value.ok_or_else(|| Error::new("a label has no value"))?;
        let mut chars = value.chars();
        let snake = chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !snake {
            return Err(Error::new(format!(
                "label {value:?} is not lower case letters, digits and _"
            )));
        }
        if labels.iter().any(|l| l.value == value) {
            return Err(Error::new(format!("label {value:?} given twice")));
        }
        let description =
            description.ok_or_else(|| Error::new(format!("label {value:?} has no description")))?;
        let score = score.ok_or_else(|| Error::new(format!("label {value:?} has no score")))?;
        labels.push(Label {
            value,
            description,
            score,
        });
    }
    Ok(labels)
}
