//! Obeya's part of a factory's host bridge (tehas-obeya's spec
//! `2026-11-18-obeya.md`, "The bridge fragment"; this repository's
//! `docs/specs/2026-11-08-host-bridge.md`): the fragment Obeya answers at
//! `GET <[obeya] url>/bridge/<factory>.json`, and how the workshop merges the
//! last good one into its own answer.
//!
//! Pure: the workshop's poll reads the fragment, and this decides what of it
//! goes to the dashboard. Fail closed: a fragment that is old, for another
//! factory or not of this shape leaves industry's answer as it is, and an
//! element that breaks a rule is dropped alone, as tehas drops it.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

/// The fragment's own version, not tehas's `bridge`.
pub const VERSION: u64 = 1;
/// The id of Obeya's menu item, the one item it may add.
pub const ITEM: &str = "obeya";
/// Where a ticket note's link goes: the workshop answers it with a 303 to
/// the ticket's chat in Obeya, since tehas takes a note link only as a path
/// under `/host/` or an `https://` address.
pub const NOTE_LINK: &str = "/host/obeya/ticket/";
/// How often the workshop asks Obeya for each factory's fragment.
pub const POLL: Duration = Duration::from_secs(30);
/// How long one ask may take. A slower Obeya is left out.
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// The most of a fragment that is read.
pub const BODY_MAX: usize = 64 * 1024;
/// How old, in seconds, a kept fragment may be, and how far its `time` may
/// be from the workshop's clock when it was read.
pub const MAX_AGE: i64 = 120;

/// The menu item's one label.
pub const LABEL: &str = "Obeya";
/// The only note texts taken, the ones tehas-obeya's spec names for a
/// ticket's state. The bridge is public, so industry does not pass on free
/// text it cannot check: a note Obeya adds later needs a change here too.
pub const NOTE_TEXTS: [&str; 2] = [
    "A question waits for an answer",
    "Stopped, waiting for a person",
];

// tehas's limits on the bridge (host/docs/api.md, "The host bridge").
const MENU_MAX: usize = 4;
const NOTES_MAX: usize = 200;
const NOTES_PER_TICKET: usize = 3;
const ISSUE_MAX: u64 = 999_999_999;

/// A fragment as the poll read it, and when, in seconds since the epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub at: i64,
    pub fragment: Value,
}

/// The fragment in `body`, read at `at`, when it is one for `factory`:
/// JSON, of [`VERSION`], naming `factory`, with a `time` no more than
/// [`MAX_AGE`] from `at` either way. None for anything else.
pub fn read(body: &[u8], factory: &str, at: i64) -> Option<Kept> {
    if body.len() > BODY_MAX {
        return None;
    }
    let fragment: Value = serde_json::from_slice(body).ok()?;
    let time = chrono::DateTime::parse_from_rfc3339(fragment["time"].as_str()?).ok()?;
    let fresh = (time.timestamp() - at).abs() <= MAX_AGE;
    (fragment["fragment"].as_u64() == Some(VERSION)
        && fragment["factory"].as_str() == Some(factory)
        && fresh)
        .then_some(Kept { at, fragment })
}

/// `answer`, industry's bridge answer for `factory`, with what of `kept` may
/// go to the dashboard at `now`: Obeya's menu item after industry's while
/// there are fewer than four, and its ticket notes after industry's own,
/// each linked to [`NOTE_LINK`], one of [`NOTE_TEXTS`] and at most three a
/// ticket. `obeya` is `[obeya] url`. No fragment, or
/// one older than [`MAX_AGE`] or not for `factory`: `answer` as it is.
pub fn merge(
    mut answer: Value,
    kept: Option<&Kept>,
    obeya: &str,
    factory: &str,
    now: i64,
) -> Value {
    let Some(k) = kept else {
        return answer;
    };
    let f = &k.fragment;
    if !(0..=MAX_AGE).contains(&(now - k.at))
        || f["fragment"].as_u64() != Some(VERSION)
        || f["factory"].as_str() != Some(factory)
    {
        return answer;
    }
    if let Some(item) = f["menu"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|m| item(m, obeya, factory))
    {
        let menu = answer["menu"].as_array().map_or(0, Vec::len);
        let taken = answer["menu"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m["id"] == ITEM);
        if menu < MENU_MAX && !taken {
            match answer["menu"].as_array_mut() {
                Some(m) => m.push(item),
                None => answer["menu"] = json!([item]),
            }
        }
    }
    let mut notes: Vec<Value> = answer["ticketNotes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut per: BTreeMap<u64, usize> = BTreeMap::new();
    for n in &notes {
        if let Some(i) = n["issue"].as_u64() {
            *per.entry(i).or_default() += 1;
        }
    }
    let before = notes.len();
    for n in f["ticketNotes"].as_array().into_iter().flatten() {
        if notes.len() >= NOTES_MAX {
            break;
        }
        let Some((issue, text)) = note(n) else {
            continue;
        };
        let count = per.entry(issue).or_default();
        if *count >= NOTES_PER_TICKET {
            continue;
        }
        *count += 1;
        notes.push(json!({"issue": issue, "text": text, "link": format!("{NOTE_LINK}{issue}")}));
    }
    if notes.len() > before {
        answer["ticketNotes"] = json!(notes);
    }
    answer
}

/// Obeya's menu item, when `m` is one: id [`ITEM`], the label [`LABEL`],
/// and the address `<obeya>/f/<factory>/` exactly. Nothing else is taken,
/// so a chat's address or a person's words cannot reach the public bridge
/// this way. Its `open` is not passed on until the vendored tehas has the
/// field: industry sends a field only once tehas's contract and samples
/// have it (tehas-obeya's `docs/architecture.md`, section 3).
fn item(m: &Value, obeya: &str, factory: &str) -> Option<Value> {
    let url = format!("{obeya}/f/{factory}/");
    let ok = !obeya.is_empty()
        && m["id"].as_str() == Some(ITEM)
        && m["label"].as_str() == Some(LABEL)
        && m["url"].as_str() == Some(url.as_str());
    ok.then(|| json!({"id": ITEM, "label": LABEL, "url": url}))
}

/// A ticket note's issue and text, when `n` is one: an issue of 1 to
/// 999999999 and one of [`NOTE_TEXTS`]. Any link Obeya gives is not read.
fn note(n: &Value) -> Option<(u64, &'static str)> {
    let issue = n["issue"]
        .as_u64()
        .filter(|i| (1..=ISSUE_MAX).contains(i))?;
    let text = n["text"].as_str()?;
    let text = NOTE_TEXTS.into_iter().find(|t| *t == text)?;
    Some((issue, text))
}
