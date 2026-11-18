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

// tehas's limits on the bridge (host/docs/api.md, "The host bridge").
const MENU_MAX: usize = 4;
const LABEL_MAX: usize = 24;
const URL_MAX: usize = 512;
const NOTES_MAX: usize = 200;
const NOTES_PER_TICKET: usize = 3;
const TEXT_MAX: usize = 60;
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
/// each linked to [`NOTE_LINK`]. `obeya` is `[obeya] url`. No fragment, or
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

/// Obeya's menu item, when `m` is one: id [`ITEM`], a label of one line of
/// at most 24 characters, and an address on Obeya's own origin under the
/// factory's `/f/<factory>`. Its `open` is not passed on until the vendored
/// tehas has the field: industry sends a field only once tehas's contract
/// and samples have it (tehas-obeya's `docs/architecture.md`, section 3).
fn item(m: &Value, obeya: &str, factory: &str) -> Option<Value> {
    if m["id"].as_str() != Some(ITEM) {
        return None;
    }
    let label = m["label"].as_str()?;
    let label_ok = !label.is_empty()
        && label.chars().count() <= LABEL_MAX
        && label.trim() == label
        && !label.chars().any(char::is_control);
    let url = m["url"].as_str()?;
    let under = url
        .strip_prefix(obeya)
        .and_then(|rest| rest.strip_prefix("/f/"))
        .and_then(|rest| rest.strip_prefix(factory))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']));
    let url_ok = under
        && !obeya.is_empty()
        && url.chars().count() <= URL_MAX
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    (label_ok && url_ok).then(|| json!({"id": ITEM, "label": label, "url": url}))
}

/// A ticket note's issue and text, when `n` is one: an issue of 1 to
/// 999999999, and a text of one line of 1 to 60 characters once control
/// characters are spaces and the ends trimmed, as tehas reads it. Any link
/// Obeya gives is not read.
fn note(n: &Value) -> Option<(u64, String)> {
    let issue = n["issue"]
        .as_u64()
        .filter(|i| (1..=ISSUE_MAX).contains(i))?;
    let text: String = n["text"]
        .as_str()?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= TEXT_MAX).then(|| (issue, text.to_owned()))
}
