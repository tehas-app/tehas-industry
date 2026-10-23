//! The `KEY=value` files industry's secrets are kept in: what `create`
//! merges into a factory's tokens and what the gateway reads its own from.

use std::collections::BTreeMap;

/// The name a `KEY=value` line sets, with or without `export`.
pub fn sets(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, _) = line.split_once('=')?;
    let name = name.trim();
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(name)
}

/// The value of one line that sets a name, without the pair of quotes
/// around it.
fn value(line: &str) -> Option<String> {
    let (_, v) = line.split_once('=')?;
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return Some(inner.to_owned());
        }
    }
    Some(v.to_owned())
}

/// The value the last line setting `name` gives, without quotes.
pub fn value_of(text: &str, name: &str) -> Option<String> {
    text.lines()
        .filter(|l| sets(l) == Some(name))
        .filter_map(value)
        .next_back()
}

/// Every name the text sets, with the value its last line gives.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| Some((sets(l)?.to_owned(), value(l)?)))
        .collect()
}
