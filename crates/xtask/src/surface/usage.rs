//! The commands and flags a usage text names. Only its synopsis counts:
//! the lines before the first blank one, where each command starts with the
//! program's name and a line that does not continues the one before.

use std::collections::{BTreeMap, BTreeSet};

/// Each command the synopsis of `text` names for `program`, with its flags.
/// A command is the program and its verbs, as `industry factory create`;
/// `drain|stop` names two, and `unlock ... | status ...` a second form of the
/// command before it. Every leading part of a command is a command too
/// (`industry factory`).
pub fn commands(program: &str, text: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut entries: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        let line = line.strip_prefix("usage:").map_or(line, str::trim);
        if line.split_whitespace().next() == Some(program) {
            entries.push(line.to_owned());
        } else if let Some(last) = entries.last_mut() {
            last.push(' ');
            last.push_str(line);
        }
    }
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in entries {
        let tokens: Vec<&str> = entry.split_whitespace().skip(1).collect();
        for (verbs, rest) in forms(&tokens) {
            let flags: BTreeSet<String> = rest.iter().flat_map(|t| flags_in(t)).collect();
            for words in expand(&verbs) {
                for n in 1..words.len() {
                    out.entry(format!("{program} {}", words[..n].join(" ")))
                        .or_default();
                }
                out.entry(format!("{program} {}", words.join(" ")))
                    .or_default()
                    .extend(flags.iter().cloned());
            }
        }
    }
    out
}

fn is_verb(token: &str) -> bool {
    token.split('|').all(|w| {
        w.starts_with(|c: char| c.is_ascii_lowercase())
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// The forms of one entry: its verbs, then the tokens after them. A `|` at
/// the top level followed by a verb starts another form, whose verbs are
/// the first form's with the last one replaced.
fn forms<'a>(tokens: &[&'a str]) -> Vec<(Vec<&'a str>, Vec<&'a str>)> {
    let verbs: Vec<&str> = tokens.iter().copied().take_while(|t| is_verb(t)).collect();
    let mut out = vec![(verbs.clone(), Vec::new())];
    let mut depth = 0i32;
    let mut i = verbs.len();
    while i < tokens.len() {
        let t = tokens[i];
        if depth == 0 && t == "|" && tokens.get(i + 1).is_some_and(|n| is_verb(n)) {
            let mut v = verbs[..verbs.len().saturating_sub(1)].to_vec();
            v.push(tokens[i + 1]);
            out.push((v, Vec::new()));
            i += 2;
            continue;
        }
        depth += t.matches('[').count() as i32 - t.matches(']').count() as i32;
        if let Some(form) = out.last_mut() {
            form.1.push(t);
        }
        i += 1;
    }
    out
}

/// Each command `verbs` names, `a|b` taken one word at a time.
fn expand(verbs: &[&str]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![Vec::new()];
    for v in verbs {
        out = out
            .into_iter()
            .flat_map(|done| {
                v.split('|').map(move |w| {
                    let mut d = done.clone();
                    d.push(w.to_owned());
                    d
                })
            })
            .collect();
    }
    out.retain(|w| !w.is_empty());
    out
}

/// The `--flag`s in one token, such as `[--json` or `--app-id`.
pub fn flags_in(token: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = token;
    while let Some(at) = rest.find("--") {
        let after = &rest[at + 2..];
        let len = after
            .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .unwrap_or(after.len());
        if len > 0 && after.starts_with(|c: char| c.is_ascii_lowercase()) {
            out.push(format!("--{}", &after[..len]));
        }
        rest = &after[len..];
    }
    out
}
