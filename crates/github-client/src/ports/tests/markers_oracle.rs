//! The marker reader held to a CommonMark and GFM parser, comrak, as the
//! oracle of where GitHub shows a marker, as tehas's reader is held to it
//! (tehas's console/github/tests/markers_oracle.rs at da5c55804). comrak,
//! pinned to 0.28.0 by the workspace, is a dev-dependency of this crate;
//! nothing of it outside its tests uses it.
//!
//! The classes, from comrak's tree, for each marker in a body:
//! - `live`: its words are an HTML block or inline HTML at the text's
//!   level or in a list item, which GitHub keeps as hidden HTML;
//! - `code`: inside a code block or a code span;
//! - `quote`: inside a block quote, at any depth;
//! - `text`: shown as words (comrak read no HTML there): an escaped
//!   `<!--`, a link's or an image's destination or title;
//! - `none`: nowhere in the tree (a table dropped it with its row's extra
//!   cells, a link reference definition took it).
//!
//! Each marker is asked about alone: its body with every other marker made
//! no marker of the same shape, so one marker's answer never hides
//! another's. The reader must never read a marker that is `code`, `quote`
//! or `text` (the unsafe way: no difference allowed); a `none` marker is
//! skipped. It must read every `live` marker, except in the known safe
//! departures, listed by body in [`SAFE`].
//!
//! The corpus, `samples/markers-oracle.tsv`, is tehas's recorded corpus
//! (console/github/tests/samples/markers-oracle.tsv at da5c55804), byte for
//! byte: each body with the classes comrak gave, `M` standing for a finish
//! marker of blueprint 7. tehas's record mode rewrites it there; here it is
//! copied, never written, so the two repositories hold one corpus. The
//! marker `M` stands for is written by this adapter's words, and a test
//! holds it to the corpus's header.
//!
//! Industry's own markers read on the same rule: the millwright's own
//! question and om's fingerprint are put in place of `M` in every body,
//! and each must read exactly where the finish marker reads. The hold is
//! read by industry 1.0's first-line rule instead, on purpose
//! (`marker_text::project_line`), and has tests of its own.

use comrak::nodes::{AstNode, NodeValue};
use comrak::{Arena, Options, parse_document};
use tehas_ports::{BlueprintNo, FinishMarker, FinishResult, MarkName, Marker, MarkerKey};

use super::super::marker_text::{ASKED, ASKED_FIELD, OM, OM_FINGERPRINT, read};
use super::super::marker_write::render;
use super::super::words::marker_text;

/// The comrak the corpus was recorded with, as its header names it.
const ORACLE: &str =
    "comrak 0.28.0, default features off, GFM table, strikethrough, autolink and tasklist on";

/// The corpus, tehas's file.
const CORPUS: &str = include_str!("samples/markers-oracle.tsv");

/// Bodies where the reader does not read a marker GitHub shows as hidden
/// HTML: the safe way, each named for why. tehas's list, the same bodies.
const SAFE: &[(&str, &str)] = &[
    (
        "x <a b=\"`\"> M `",
        "a backtick in an HTML tag's attribute and one after the marker: the reader pairs no runs, so the marker between is no marker",
    ),
    (
        "| a | b |\\n|---|---|\\n| `x | M` |",
        "a table's cells split the row before its code spans pair: the reader reads the row as one line",
    ),
    (
        "- [a]: http://x\\n  x\\n\\n\\n    M",
        "an item's paragraph that opens as a link reference definition is taken for definitions alone, so the second blank line closes the item, and the indented line is taken for code",
    ),
];

/// How many of the corpus's first bodies are the factory's and 1.x's
/// shapes, each of which must read (tehas's `CHOSEN[..17]`).
const FACTORY_SHAPES: usize = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Live,
    Code,
    Quote,
    Text,
    None,
}

impl Class {
    fn of(word: &str) -> Class {
        match word {
            "live" => Class::Live,
            "code" => Class::Code,
            "quote" => Class::Quote,
            "text" => Class::Text,
            "none" => Class::None,
            other => panic!("no class {other}"),
        }
    }
}

fn no7() -> Option<BlueprintNo> {
    BlueprintNo::new(7)
}

/// A marker the corpus's `M` may stand for: its words, the word comrak
/// and the reader look for, the same word of no marker (one letter
/// changed, so the text keeps its shape), and whether a read found it.
pub(super) struct Shape {
    pub(super) text: String,
    word: String,
    other: String,
    found: fn(&Marker) -> bool,
}

impl Shape {
    fn new(text: String, found: fn(&Marker) -> bool) -> Shape {
        // The word after the comment's opening, to the next space.
        let open = text.find(' ').expect("a comment opening") + 1;
        let len = text[open..].find(' ').expect("a word");
        let word = text[open..open + len].to_owned();
        // The letter before the word's first `:` or `-` made a `z`.
        let cut = word.find([':', '-']).expect("a prefix");
        let other = format!("{}z{}", &word[..cut - 1], &word[cut..]);
        assert_ne!(word, other);
        Shape {
            text,
            word,
            other,
            found,
        }
    }

    /// One body per marker of `body`, in their order: the marker, and
    /// every other made no marker of the same shape, which keeps the
    /// blocks.
    fn alone(&self, body: &str) -> Vec<String> {
        body.match_indices(&self.word)
            .map(|(i, _)| {
                let mut one = body.replace(&self.word, &self.other);
                one.replace_range(i..i + self.word.len(), &self.word);
                one
            })
            .collect()
    }

    /// Whether the reader reads each marker of `body`, each read alone.
    pub(super) fn reader(&self, body: &str) -> Vec<bool> {
        self.alone(body)
            .iter()
            .map(|one| read(one, no7()).markers.iter().any(self.found))
            .collect()
    }

    /// A corpus body, `M` written as this shape.
    pub(super) fn body(&self, escaped: &str) -> String {
        unescape(escaped, &self.text)
    }
}

/// The finish marker the corpus's `M` stands for, in this adapter's words.
pub(super) fn finish() -> Shape {
    let m = Marker::Finish(FinishMarker::new(
        BlueprintNo::new(7).unwrap(),
        FinishResult::Opened,
    ));
    Shape::new(marker_text(&m), |m| matches!(m, Marker::Finish(_)))
}

fn project(name: &str, field: &str, value: &str) -> Marker {
    Marker::Project {
        name: MarkName::new(name).unwrap(),
        key: Some(MarkerKey::new(format!("{field}={value}")).unwrap()),
        fields: vec![(field.to_owned(), value.to_owned())],
    }
}

/// The millwright's own question, as 1.0 wrote it.
fn asked() -> Shape {
    let text = render(&project(ASKED, ASKED_FIELD, "no-park")).unwrap();
    Shape::new(
        text,
        |m| matches!(m, Marker::Project { name, .. } if name.as_str() == ASKED),
    )
}

/// om's fingerprint, as 1.0 wrote it.
fn om() -> Shape {
    let text = render(&project(OM, OM_FINGERPRINT, "55e9e1dd33558317")).unwrap();
    Shape::new(
        text,
        |m| matches!(m, Marker::Project { name, .. } if name.as_str() == OM),
    )
}

/// The classes comrak gives the markers of `body`, in their order.
pub(super) fn oracle(body: &str, word: &str) -> Vec<Class> {
    // GFM's tagfilter is left off: it changes how HTML is written out, not
    // the tree.
    let mut o = Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    let arena = Arena::new();
    let root = parse_document(&arena, body, &o);
    let mut out = Vec::new();
    walk(root, false, word, &mut out);
    out
}

fn walk<'a>(n: &'a AstNode<'a>, quoted: bool, word: &str, out: &mut Vec<Class>) {
    let value = &n.data.borrow().value;
    let quoted = quoted || matches!(value, NodeValue::BlockQuote);
    let (literal, class) = match value {
        // A fence's info words are the code block's too.
        NodeValue::CodeBlock(c) => (Some(format!("{} {}", c.info, c.literal)), Class::Code),
        NodeValue::Code(c) => (Some(c.literal.clone()), Class::Code),
        NodeValue::HtmlBlock(h) => (Some(h.literal.clone()), Class::Live),
        NodeValue::HtmlInline(t) => (Some(t.clone()), Class::Live),
        NodeValue::Text(t) => (Some(t.clone()), Class::Text),
        // A marker in a link's or an image's address or title is shown, or
        // lost, but never hidden HTML.
        NodeValue::Link(l) | NodeValue::Image(l) => {
            (Some(format!("{} {}", l.url, l.title)), Class::Text)
        }
        _ => (None, Class::Text),
    };
    if let Some(l) = literal {
        let class = if quoted { Class::Quote } else { class };
        out.extend(l.matches(word).map(|_| class));
    }
    for c in n.children() {
        walk(c, quoted, word, out);
    }
}

/// The class comrak gives each marker of `body`, each asked alone.
fn classes(shape: &Shape, body: &str) -> Vec<Class> {
    shape
        .alone(body)
        .iter()
        .map(|one| match oracle(one, &shape.word).as_slice() {
            [] => Class::None,
            // A link reference definition's destination is copied into
            // each link that uses it: the least hidden copy counts.
            more => *more.iter().find(|c| **c != Class::Live).unwrap_or(&more[0]),
        })
        .collect()
}

/// A marker the reader reads where GitHub shows no hidden HTML.
fn unsafe_read(live: bool, class: Class) -> bool {
    live && !matches!(class, Class::Live | Class::None)
}

/// A body as the corpus file writes it: `M` the marker, and `\\`, `\n`,
/// `\r`, `\t`, ` ` and `﻿` escaped. A backslash before any other
/// character stands for itself.
pub(super) fn unescape(s: &str, m: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == 'M' {
            out.push_str(m);
            continue;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.clone().next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = chars.clone().skip(1).take(4).collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                chars.nth(3);
            }
            _ => {
                out.push('\\');
                continue;
            }
        }
        chars.next();
    }
    out
}

/// The recorded corpus: each body as the file writes it, and the classes
/// comrak gave it.
pub(super) fn recorded() -> Vec<(&'static str, Vec<Class>)> {
    CORPUS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (classes, body) = l.split_once('\t').unwrap();
            let classes = classes
                .split(',')
                .filter(|c| !c.is_empty())
                .map(Class::of)
                .collect();
            (body, classes)
        })
        .collect()
}

#[test]
fn the_corpus_is_tehas_s_with_this_adapter_s_finish_marker() {
    let m = finish();
    let header: String = CORPUS
        .lines()
        .take_while(|l| l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(header.contains(ORACLE), "{header}");
    assert!(
        header.contains(&format!("M for {} and", m.text)),
        "{header}"
    );
    let all = recorded();
    assert_eq!(all.len(), 12_776);
    assert_eq!(all.iter().map(|(_, c)| c.len()).sum::<usize>(), 12_779);
}

#[test]
fn the_recorded_corpus_is_the_oracle_s_answer() {
    let m = finish();
    for (escaped, want) in recorded() {
        let body = m.body(escaped);
        assert_eq!(classes(&m, &body), want, "{escaped:?}");
    }
}

/// Each marker's answer, for every shape, over the whole corpus. A marker
/// the reader reads where comrak says code, a quote or words is unsafe.
fn unsafe_in(shape: &Shape) -> Vec<String> {
    let mut out = Vec::new();
    for (escaped, classes) in recorded() {
        let read = shape.reader(&shape.body(escaped));
        assert_eq!(read.len(), classes.len(), "{escaped:?}");
        for (i, (live, class)) in read.iter().zip(&classes).enumerate() {
            if unsafe_read(*live, *class) {
                out.push(format!("{escaped:?} marker {i}: {class:?}"));
            }
        }
    }
    out
}

#[test]
fn the_reader_never_reads_a_marker_github_shows_as_code_a_quote_or_words() {
    let unsafe_ = unsafe_in(&finish());
    assert!(
        unsafe_.is_empty(),
        "{} read where GitHub shows no hidden marker:\n{}",
        unsafe_.len(),
        unsafe_.join("\n")
    );
}

#[test]
fn the_reader_reads_every_marker_github_hides_but_the_known_safe_departures() {
    let m = finish();
    let mut missed = Vec::new();
    for (escaped, classes) in recorded() {
        let read = m.reader(&m.body(escaped));
        let safe = SAFE.iter().any(|(b, _)| *b == escaped);
        for (i, (live, class)) in read.iter().zip(&classes).enumerate() {
            if !*live && *class == Class::Live && !safe {
                missed.push(format!("{escaped:?} marker {i}"));
            }
        }
    }
    assert!(
        missed.is_empty(),
        "{} not read where GitHub hides a marker:\n{}",
        missed.len(),
        missed.join("\n")
    );
    // Each safe departure is still one, and is in the corpus.
    for (b, why) in SAFE {
        assert!(recorded().iter().any(|(e, _)| e == b), "{b:?} not recorded");
        let body = m.body(b);
        assert!(
            m.reader(&body)
                .iter()
                .zip(classes(&m, &body))
                .any(|(l, c)| !l && c == Class::Live),
            "{b:?} ({why}) is no departure now"
        );
    }
}

#[test]
fn every_factory_shape_reads() {
    let m = finish();
    for (escaped, classes) in &recorded()[..FACTORY_SHAPES] {
        let body = m.body(escaped);
        assert!(
            classes.iter().all(|c| *c == Class::Live),
            "{escaped:?} is no factory shape"
        );
        assert!(m.reader(&body).iter().all(|l| *l), "{escaped:?}");
    }
}

/// The millwright's own question and om's fingerprint read exactly where
/// the finish marker reads, marker by marker, over the whole corpus: the
/// one rule for every marker but the hold.
#[test]
fn industrys_own_markers_read_where_the_finish_marker_reads() {
    let f = finish();
    for shape in [asked(), om()] {
        let mut differ = Vec::new();
        for (escaped, _) in recorded() {
            let want = f.reader(&f.body(escaped));
            let got = shape.reader(&shape.body(escaped));
            if got != want {
                differ.push(format!("{escaped:?}: {got:?}, not {want:?}"));
            }
        }
        assert!(
            differ.is_empty(),
            "{} read otherwise than the finish marker:\n{}",
            shape.text,
            differ.join("\n")
        );
    }
}

/// The fragments the random bodies are built from: markers, containers,
/// tabs and spaces, fences, HTML of each kind, table rows, backticks,
/// backslashes, links and their destinations, headings, breaks and line
/// ends. tehas's list, the same fragments in the same order.
const FRAGMENTS: &[&str] = &[
    "M",
    "M",
    "M",
    "> ",
    ">",
    ">>",
    "> > ",
    "- ",
    "* ",
    "+ ",
    "-",
    "1. ",
    "1.",
    "2) ",
    "10) ",
    "99999. ",
    "- - ",
    "> - ",
    "\t",
    "\t",
    "\t\t",
    " ",
    "  ",
    "   ",
    "    ",
    "     ",
    "        ",
    "\u{feff}",
    "```",
    "````",
    "~~~",
    "~~~~",
    "``` x",
    "```rust",
    "~~~ `x`",
    "<div>",
    "</div>",
    "<pre>",
    "</pre>",
    "<script>",
    "</script>",
    "<style>",
    "</style>",
    "<textarea>",
    "</textarea>",
    "<?",
    "?>",
    "<!X",
    "<![CDATA[",
    "]]>",
    "<!-- x",
    "<!--",
    "-->",
    "--!>",
    "<a href=\"x\">",
    "</a>",
    "<b>",
    "<x-y>",
    "</x-y>",
    "<table>",
    "</table>",
    "<p>",
    "| a | b |",
    "|---|---|",
    "| c |",
    "|:-:|",
    "a | b",
    "-|-",
    ":-",
    "p\n",
    "`",
    "``",
    "\\`",
    "\\\\`",
    "\\",
    "\\\\",
    "\\<",
    "&lt;",
    "&#60;",
    "x",
    "text",
    "word ",
    "# ",
    "## ",
    "===",
    "---",
    "***",
    "___",
    "[a]: http://x",
    "[a]:",
    "[x](",
    "](http://x)",
    "](",
    ")",
    " \"t\"",
    " 't'",
    "<http://a>",
    "![i](",
    "\n",
    "\n",
    "\n",
    "\n\n",
    "\r",
    "\r",
    "\r\n",
    "\r\n\r\n",
    "\n\t",
    "\n    ",
    "\n>",
];

/// The random section's seeds, and how many bodies each makes: tehas's,
/// the same bodies at each run, compared live with comrak and not
/// recorded. A run may ask for other seeds with `INDUSTRY_ORACLE_SEEDS`
/// (comma separated) and `INDUSTRY_ORACLE_COUNT`; the gate sets neither.
const SEEDS: &[u64] = &[
    0x7e4a_5c0d_e2b1_9f37,
    1,
    2,
    3,
    0x51ed_2701,
    0x9e37_79b9_7f4a_7c15,
    0xc0ff_ee00_d15e_a5e5,
    0x0123_4567_89ab_cdef,
];
const PER_SEED: usize = 2_500;

/// Bodies of 2 to 25 fragments drawn by a linear congruential generator
/// from `seed`, each with a marker in it.
fn random_bodies(shape: &Shape, seed: u64, count: usize) -> Vec<String> {
    let mut state = seed;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize
    };
    (0..count)
        .map(|_| {
            let n = 2 + next() % 24;
            let mut body: String = (0..n)
                .map(|_| FRAGMENTS[next() % FRAGMENTS.len()])
                .collect::<String>()
                .replace('M', &shape.text);
            if !body.contains(&shape.word) {
                body.push_str(&shape.text);
            }
            body
        })
        .collect()
}

#[test]
fn the_reader_never_reads_a_marker_github_shows_as_code_a_quote_or_words_in_random_bodies() {
    let seeds: Vec<u64> = match std::env::var("INDUSTRY_ORACLE_SEEDS") {
        Ok(s) => s.split(',').map(|s| s.trim().parse().unwrap()).collect(),
        Err(_) => SEEDS.to_vec(),
    };
    let count = std::env::var("INDUSTRY_ORACLE_COUNT").map_or(PER_SEED, |s| s.parse().unwrap());
    let m = finish();
    let mut unsafe_ = Vec::new();
    let (mut asked, mut dropped) = (0, 0);
    for seed in &seeds {
        for body in random_bodies(&m, *seed, count) {
            for (one, (live, class)) in m
                .alone(&body)
                .iter()
                .zip(m.reader(&body).into_iter().zip(classes(&m, &body)))
            {
                asked += 1;
                dropped += usize::from(class == Class::None);
                if unsafe_read(live, class) {
                    unsafe_.push(format!("seed {seed}: {one:?}: {class:?}"));
                }
            }
        }
    }
    unsafe_.sort();
    unsafe_.dedup();
    assert!(
        unsafe_.is_empty(),
        "{} of {asked} markers ({dropped} nowhere) in {count} random bodies from each of the seeds {seeds:?} read where GitHub shows no hidden marker:\n{}",
        unsafe_.len(),
        unsafe_.join("\n")
    );
}

#[test]
fn a_marker_inside_a_larger_comment_is_hidden_html_to_both() {
    let m = finish();
    let body = m.body("<!--\\nM\\n-->");
    assert_eq!(classes(&m, &body), [Class::Live]);
    assert_eq!(m.reader(&body), [true]);
}
