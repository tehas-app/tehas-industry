//! Obeya's part of a factory's host bridge (tehas-obeya's spec
//! `2026-11-18-obeya.md`, "The bridge fragment"; this repository's
//! `docs/specs/2026-11-08-host-bridge.md`): the fragment Obeya answers at
//! `GET /bridge/<factory>.json`, asked at its fixed address on the host's
//! bridge, and how the workshop merges the last good one into its own
//! answer.
//!
//! Pure: the workshop's poll reads the fragment, and this decides what of it
//! goes to the dashboard. Fail closed: a fragment that is old, for another
//! factory or not of this shape leaves industry's answer as it is, and an
//! element that breaks a rule is dropped alone, as tehas drops it.

use std::collections::BTreeMap;
use std::time::Duration;

use factory_api::ISSUE_MAX;
use serde_json::{Value, json};

/// The fragment's own version, not tehas's `bridge`.
pub const VERSION: u64 = 1;
/// The id of Obeya's menu item, the one item it may add.
pub const ITEM: &str = settings::view::annex::NAME;
/// Where a ticket note's link goes: the workshop answers it with a 303 to
/// the ticket's page in the shell, since tehas takes a note link only as a path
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

/// A fragment as the poll read it, and when, in seconds since the epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub at: i64,
    pub fragment: Value,
}

/// What of a kept fragment industry reads, typed (IND-G4a, tehas-obeya#329):
/// only the fields [`merge`] pulls out, as plain Rust types. The loose
/// [`Kept::fragment`] stays the wire: [`merge`] still answers the dashboard
/// from it, byte for byte, and this answers the same fields beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The factory the fragment names. [`Kept::typed`] answers it only for
    /// the factory it was asked for, as [`merge`] takes a fragment only for
    /// its own.
    pub factory: String,
    /// Obeya's menu item, when the fragment has a well-shaped one: the
    /// first, as [`merge`] takes the first.
    pub menu: Option<MenuItem>,
    /// The ticket notes industry may pass on, in the fragment's order. A
    /// broken note is dropped alone, as [`merge`] drops it.
    pub notes: Vec<Note>,
}

/// Obeya's menu item, as industry reads it. The reader takes an item only
/// when its `id`, `label` and `url` are exactly [`ITEM`], [`LABEL`] and
/// `<obeya>/f/<factory>/`, so of those it holds nothing: only `open`
/// carries a value on, and [`merge_as`] passes it on only when the
/// vendored tehas's host bridge contract knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub open: Option<String>,
}

/// A ticket note, as industry reads it: the issue and one of the two texts
/// tehas-obeya's spec names. A note's own link is not read, and free text
/// is never taken, so neither has a form here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub issue: u64,
    pub text: NoteText,
}

/// One of the two note texts [`NOTE_TEXTS`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteText {
    /// The first of [`NOTE_TEXTS`].
    Question,
    /// The second of [`NOTE_TEXTS`].
    Stopped,
}

impl NoteText {
    /// The exact text the bridge answers with.
    pub fn as_str(self) -> &'static str {
        match self {
            NoteText::Question => NOTE_TEXTS[0],
            NoteText::Stopped => NOTE_TEXTS[1],
        }
    }
}

impl Kept {
    /// The typed form of this fragment: what [`merge`] reads of it, as
    /// plain Rust types. [`None`] for a fragment [`merge`] leaves the
    /// answer alone for: not of [`VERSION`], or not for `factory`. A broken
    /// element is dropped alone here as [`merge`] drops it alone, so the
    /// typed form answers what the loose read took. Obeya's item answers
    /// its `open` only when the vendored tehas's contract knows it, as
    /// [`merge`] passes it on; [`Kept::typed_as`] is against other values.
    /// Freshness stays the caller's own check against [`Kept::at`]:
    /// [`merge`] also leaves a stale kept alone, this form does not see it.
    pub fn typed(&self, obeya: &str, factory: &str) -> Option<Taken> {
        self.typed_as(obeya, factory, vendored_opens())
    }

    /// [`Kept::typed`] against a tehas whose host bridge takes the menu
    /// `open` values `opens`, as [`merge_as`] is.
    pub fn typed_as(&self, obeya: &str, factory: &str, opens: &[String]) -> Option<Taken> {
        let f = &self.fragment;
        if f["fragment"].as_u64() != Some(VERSION) || f["factory"].as_str() != Some(factory) {
            return None;
        }
        let url = format!("{obeya}/f/{factory}/");
        let menu = f["menu"].as_array().into_iter().flatten().find_map(|m| {
            let ok = !obeya.is_empty()
                && m["id"].as_str() == Some(ITEM)
                && m["label"].as_str() == Some(LABEL)
                && m["url"].as_str() == Some(url.as_str());
            ok.then(|| MenuItem {
                open: m["open"]
                    .as_str()
                    .filter(|o| opens.iter().any(|k| k == o))
                    .map(str::to_owned),
            })
        });
        let notes = f["ticketNotes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| {
                let issue = n["issue"]
                    .as_u64()
                    .filter(|i| (1..=ISSUE_MAX).contains(i))?;
                let text = match n["text"].as_str() {
                    Some(t) if t == NOTE_TEXTS[0] => NoteText::Question,
                    Some(t) if t == NOTE_TEXTS[1] => NoteText::Stopped,
                    _ => return None,
                };
                Some(Note { issue, text })
            })
            .collect();
        Some(Taken {
            factory: factory.to_owned(),
            menu,
            notes,
        })
    }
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
/// ticket. `obeya` is `[annex.obeya] url`. No fragment, or
/// one older than [`MAX_AGE`] or not for `factory`: `answer` as it is.
pub fn merge(answer: Value, kept: Option<&Kept>, obeya: &str, factory: &str, now: i64) -> Value {
    merge_as(answer, kept, obeya, factory, now, vendored_opens())
}

/// The vendored tehas contract's host bridge schema
/// (`vendor/tehas/api/host-bridge.schema.json`).
const BRIDGE_SCHEMA: &str = include_str!("../../../vendor/tehas/api/host-bridge.schema.json");

/// The values a menu item's `open` may take in the host bridge `schema`:
/// the enum of `menu.items.properties.open`. Empty while tehas's contract
/// has no such field, and for a schema that does not read: then `open` is
/// never passed on.
pub fn opens(schema: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(schema) else {
        return Vec::new();
    };
    v["properties"]["menu"]["items"]["properties"]["open"]["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o.as_str().map(str::to_owned))
        .collect()
}

/// [`opens`] of the vendored tehas, read once.
fn vendored_opens() -> &'static [String] {
    static OPENS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    OPENS.get_or_init(|| opens(BRIDGE_SCHEMA))
}

/// [`merge`] against a tehas whose host bridge takes the menu `open`
/// values `opens`: Obeya's item keeps its `open` only when it is one of
/// them.
pub fn merge_as(
    mut answer: Value,
    kept: Option<&Kept>,
    obeya: &str,
    factory: &str,
    now: i64,
    opens: &[String],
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
        .find_map(|m| item(m, obeya, factory, opens))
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
/// this way. Its `open` is passed on only when it is one of `opens`, the
/// values the vendored tehas contract knows: industry sends a field only
/// once tehas's contract and samples have it (tehas-obeya's
/// `docs/architecture.md`, section 3). An `open` tehas does not know is
/// left out and the item kept, so the dashboard opens it its own way.
fn item(m: &Value, obeya: &str, factory: &str, opens: &[String]) -> Option<Value> {
    let url = format!("{obeya}/f/{factory}/");
    let ok = !obeya.is_empty()
        && m["id"].as_str() == Some(ITEM)
        && m["label"].as_str() == Some(LABEL)
        && m["url"].as_str() == Some(url.as_str());
    let open = m["open"].as_str().filter(|o| opens.iter().any(|k| k == o));
    ok.then(|| match open {
        Some(o) => json!({"id": ITEM, "label": LABEL, "url": url, "open": o}),
        None => json!({"id": ITEM, "label": LABEL, "url": url}),
    })
}

/// A ticket note's issue and text, when `n` is one: an issue of 1 to
/// [`ISSUE_MAX`] and one of [`NOTE_TEXTS`]. Any link Obeya gives is not read.
fn note(n: &Value) -> Option<(u64, &'static str)> {
    let issue = n["issue"]
        .as_u64()
        .filter(|i| (1..=ISSUE_MAX).contains(i))?;
    let text = n["text"].as_str()?;
    let text = NOTE_TEXTS.into_iter().find(|t| *t == text)?;
    Some((issue, text))
}
