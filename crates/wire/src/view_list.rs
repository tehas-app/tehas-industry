//! The typed shape of the parts' view lists, said once for the two that
//! name it: the workshop's list poll, which writes what it keeps to
//! [`FILE`], and `industry status --json`, which prints the same entries
//! as its `view_lists` ([`crate::status::View`]). The name, the path and
//! the shape have one owner here, so the writer and the reader cannot
//! part; the freshness of an entry is the reader's own check against its
//! `at`, as a fragment's age is the fragment reader's.
//!
//! A part's own list document (the shape a part publishes, held to
//! `api/view-list.schema.json`) is read into these types by
//! `crates/workshop/src/view_list.rs`; reading a body is the poll's, the
//! shape is here.

use serde::{Deserialize, Serialize};

/// The poll's file in the state directory: what the workshop keeps of the
/// parts' view lists, as a JSON array of [`Entry`]. Named once, for the
/// poll that writes it and the status command that reads it.
pub const FILE: &str = "view-lists.json";

/// One view a part offers. An unknown field is not the shape: the
/// workshop's reader leaves such a view out and says it, the rest kept,
/// as the closed schema holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// Names the view within its part's list.
    pub id: String,
    /// The label the shell shows for the view.
    pub title: String,
    /// Where the view sits.
    pub place: Place,
    /// Where the view's content comes from.
    pub source: Source,
    /// Who may see the view. The source checks again, as rule 5 of the
    /// spec says.
    #[serde(rename = "for")]
    pub audience: Audience,
}

/// Where a view sits, and its place among the views of that kind. The
/// shape is closed here too, as [`View`]'s is: the schema names no other
/// field of a place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub kind: PlaceKind,
    /// Smaller first.
    pub order: u64,
}

/// The places the shell knows. A view of a kind outside this set is left
/// out and said, never guessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceKind {
    /// The shell's menu.
    Menu,
    /// A tab of a factory.
    FactoryTab,
    /// A ticket.
    Ticket,
    /// The landing page.
    Landing,
}

/// Where a view's content comes from. Closed as [`Place`]'s is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub kind: SourceKind,
    /// For a surface where on the part's API the stream is, for a plugin
    /// where its files are. `{factory}` stands for the factory's name.
    pub path: String,
}

/// The kinds of source a part's list names (section 7.1 of the spec).
/// The schema's set also holds `core`, which a part's list does not name:
/// the workshop's reader leaves such a view out and says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    /// An A2UI v1.0 stream from the part's API, drawn by the shell's
    /// renderer and catalog.
    Surface,
    /// A plugin's framed view on its own origin, under plugin standard v3
    /// section 9.
    Plugin,
}

/// Who may see a view. One value per view; the source checks again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Audience {
    /// Everyone signed in.
    SignedIn,
    /// Those who may read the factory's repository.
    RepositoryReaders,
    /// The instance's admins.
    Admins,
}

/// One part as the workshop's list poll keeps it, in [`FILE`] and in the
/// status view's `view_lists`. Every field is written, null where it is
/// not known, so a reader can tell a field not known from a part entry
/// written before the field was. The shape is closed here too: a body
/// with a field it does not name is not the file, and reads as the one
/// [`unreadable`] entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The part's name as people name it. The sentinel that says the
    /// whole file did not read names its writer instead.
    pub part: String,
    /// The part's views as its last good read gave them. A list that is
    /// refused, and a file that does not read, say no views with their
    /// fault: a reader never sees views the poll knew were gone.
    pub views: Vec<View>,
    /// The second of the part's last good read, seconds since the epoch;
    /// None while the part has answered no list that read. How long an
    /// entry stays good is the reader's check against this, as a kept
    /// fragment's `at` is its reader's.
    #[serde(deserialize_with = "crate::present")]
    pub at: Option<i64>,
    /// The kind of the part's last failed ask, while it lasts: `timeout`,
    /// `refused`, `status <n>`, `broken body`, `cannot ask`, `no door`,
    /// `not served`, `version <n>`, `malformed`, `too large`, `aged out`,
    /// and `unreadable` for a list whose kept text hides or an annex
    /// with no readable registered url, as the sentinel's `unreadable`
    /// is for a file that does not read. The kind
    /// only, never a body. None while the asks answer.
    #[serde(deserialize_with = "crate::present")]
    pub fault: Option<String>,
}

/// The part the sentinel names: the file is the workshop's own record,
/// so an entry saying it did not read says whose it is. Readers compare
/// an entry against [`unreadable`], which carries the name.
pub(crate) const UNREADABLE_PART: &str = "workshop";

/// The entry that says the whole file did not read: no views, no good
/// read, and the fault by its kind. Made here, the one owner of the
/// shape, so every way the file can fail to say what it holds says the
/// same thing.
pub fn unreadable() -> Entry {
    Entry {
        part: UNREADABLE_PART.to_owned(),
        views: Vec::new(),
        at: None,
        fault: Some("unreadable".to_owned()),
    }
}

/// Whether the part answered the poll's last ask, as `e` says it, for
/// `industry status`'s list of annexes (#2272): `Some(true)` when the
/// last ask read a list or the part answered something the poll refused
/// (`status <n>`, `not served`, `version <n>`, `malformed`, `too large`),
/// `Some(false)` when no answer came (`timeout`, `refused`, `broken
/// body`) or the door in front of the part answered for it with a
/// gateway status (`status 502`, `status 503`, `status 504`: the part is
/// down or gone), and None when the entry cannot say: no good read and no
/// fault yet, the ask never made (`cannot ask`, `no door`, `unreadable`),
/// a kept list just `aged out`, or a kind this copy does not know. The
/// workshop's list poll writes these words; a test there ties each way
/// its ask ends to this reading, so the two cannot part unseen.
pub fn reached(e: &Entry) -> Option<bool> {
    let Some(fault) = e.fault.as_deref() else {
        return e.at.map(|_| true);
    };
    match fault {
        "not served" | "malformed" | "too large" => Some(true),
        "timeout" | "refused" | "broken body" => Some(false),
        // The poll asks through the bridge's door, so a gateway status
        // is the door answering for a part that did not.
        "status 502" | "status 503" | "status 504" => Some(false),
        _ if number_after(fault, "status ") || number_after(fault, "version ") => Some(true),
        _ => None,
    }
}

/// Whether `fault` is `word` followed by a number and nothing else.
fn number_after(fault: &str, word: &str) -> bool {
    fault
        .strip_prefix(word)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `ch` must not sit in kept text: a control character (the C0
/// and C1 controls) or a Unicode format character (category Cf), plus
/// the line and paragraph separators, which are printable but break a
/// line wherever the text is printed. The one owner of the check, run
/// where text is kept (the workshop's read of a part's list) and where
/// kept text is read back ([`from_bytes`] on the host), and by the
/// poll's log of a left-out view, which escapes what this says.
pub fn hides_char(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{2028}' | '\u{2029}')
        || unicode_general_category::get_general_category(ch)
            == unicode_general_category::GeneralCategory::Format
}

/// Whether `text` holds a character [`hides_char`] refuses.
pub fn hides(text: &str) -> bool {
    text.chars().any(hides_char)
}

/// What the poll wrote, as the status command reads it. A body that is
/// not the array of entries it promises is neither a failure nor silent:
/// the list becomes the one [`unreadable`] entry. So does kept text that
/// hides: the file is written inside a container, and the container is
/// not trusted at this edge, so the host re-checks what the writer's own
/// check should have refused rather than print what it holds. Only the
/// bytes of a file that was there come here; an absent file is not this,
/// it is the caller's empty list.
pub fn from_bytes(body: &[u8]) -> Vec<Entry> {
    let Ok(entries) = serde_json::from_slice::<Vec<Entry>>(body) else {
        return vec![unreadable()];
    };
    if entries.iter().any(|e| {
        hides(&e.part)
            || e.fault.as_deref().is_some_and(hides)
            || e.views
                .iter()
                .any(|v| hides(&v.id) || hides(&v.title) || hides(&v.source.path))
    }) {
        return vec![unreadable()];
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::{
        Audience, Entry, Place, PlaceKind, Source, SourceKind, UNREADABLE_PART, from_bytes, hides,
        hides_char, reached, unreadable,
    };

    /// A third party's part, as any list document names one: wire names
    /// no annex of the registry, which settings' annex module owns.
    fn entry() -> Entry {
        Entry {
            part: "kanban".to_owned(),
            views: vec![super::View {
                id: "room".to_owned(),
                title: "Room".to_owned(),
                place: Place {
                    kind: PlaceKind::FactoryTab,
                    order: 10,
                },
                source: Source {
                    kind: SourceKind::Surface,
                    path: "/kanban/{factory}/room".to_owned(),
                },
                audience: Audience::RepositoryReaders,
            }],
            at: Some(1_700_000_000),
            fault: None,
        }
    }

    /// Every field goes out and comes back as it went: a reader can tell
    /// a field not known from one written before the field was.
    #[test]
    fn an_entry_writes_every_field() {
        let v = serde_json::to_value(entry()).expect("an entry is JSON");
        for field in ["part", "views", "at", "fault"] {
            assert!(v.get(field).is_some(), "{field} was left out");
        }
        assert!(
            v["views"][0].get("for").is_some(),
            "the audience was renamed away"
        );
        assert_eq!(
            serde_json::from_value::<Entry>(v).expect("the entry reads back"),
            entry()
        );
    }

    /// A body that is not the promised array says so once, and a bad item
    /// among good ones says the whole file did not read: the reader is
    /// never left guessing which parts the array held.
    #[test]
    fn a_body_that_is_not_the_array_says_unreadable() {
        let good = serde_json::to_vec(&vec![entry()]).expect("entries are JSON");
        assert_eq!(from_bytes(&good), vec![entry()]);
        assert_eq!(from_bytes(b"[]"), Vec::<Entry>::new());
        for bad in [
            b"not json".as_slice(),
            b"{".as_slice(),
            br#"{"part": "kanban"}"#.as_slice(),
            br#"[{"part": "kanban", "views": []}, "a word"]"#.as_slice(),
        ] {
            let entries = from_bytes(bad);
            assert_eq!(
                entries.len(),
                1,
                "the fault entry was not alone: {entries:?}"
            );
            assert_eq!(entries[0].part, UNREADABLE_PART);
            assert_eq!(entries[0].fault.as_deref(), Some("unreadable"));
            assert!(entries[0].views.is_empty(), "a fault entry carries views");
            assert_eq!(entries[0].at, None);
        }
    }

    /// The host re-checks what the writer kept: text that hides in the
    /// part, the fault or a view's id, title or source path says the file
    /// did not read, the same entry a body that is not the array says.
    #[test]
    fn kept_text_that_hides_says_unreadable() {
        let mut e = entry();
        e.part = "k\u{1b}anban".to_owned(); // ESC: no output channel shows it
        assert_eq!(
            from_bytes(&serde_json::to_vec(&[e]).unwrap()),
            vec![unreadable()],
            "a part name with ESC read as it is"
        );
        let mut e = entry();
        e.fault = Some("refus\u{202e}ed".to_owned()); // RLE: a bidi control
        assert_eq!(
            from_bytes(&serde_json::to_vec(&[e]).unwrap()),
            vec![unreadable()],
            "a fault with a bidi control read as it is"
        );
        let hidden = |field: &str, ch: char| {
            let mut e = entry();
            match field {
                "id" => e.views[0].id = format!("v{ch}"),
                "title" => e.views[0].title = format!("T{ch}"),
                _ => e.views[0].source.path = format!("/p/{ch}"),
            }
            assert_eq!(
                from_bytes(&serde_json::to_vec(&[e]).unwrap()),
                vec![unreadable()],
                "a view {field} with U+{:04X} read as it is",
                ch as u32
            );
        };
        for ch in [
            '\u{85}',    // C1
            '\n',        // C0
            '\u{200e}',  // LRM
            '\u{200f}',  // RLM
            '\u{61c}',   // Arabic letter mark
            '\u{605}',   // Arabic number mark above, missing from the hand list
            '\u{180e}',  // Mongolian vowel separator
            '\u{110bd}', // Brahmi number joiner
            '\u{1bca0}', // Shorthand format overlay
            '\u{1d17a}', // Musical fret
        ] {
            for field in ["id", "title", "path"] {
                hidden(field, ch);
            }
        }
    }

    /// The check is the category, not a hand list: one sample from each
    /// block the old list missed answers with hides and hides_char, and
    /// ordinary text answers without them.
    #[test]
    fn the_check_is_the_format_category() {
        for ch in [
            '\u{605}',
            '\u{110bd}',
            '\u{110cd}',
            '\u{13430}',
            '\u{1bca0}',
            '\u{1d17a}',
            '\u{e0001}',
            '\u{e0020}',
            '\u{e007f}',
            '\u{6dd}',
            '\u{70f}',
            '\u{890}',
            '\u{8e2}',
            '\u{2028}',
            '\u{2029}',
            '\u{ad}',
        ] {
            assert!(hides_char(ch), "U+{:04X} hides nothing", ch as u32);
        }
        for ch in ['a', '9', '-', 'ä', '日', ' ', '.', '/'] {
            assert!(!hides_char(ch), "U+{:04X} hides", ch as u32);
        }
        assert!(!hides("Room 12 /acme/{factory}"));
        assert!(hides("Room\u{200b} 12")); // ZWSP prints as a space
    }

    /// The closed shape holds to its depth: a field the schema does not
    /// name inside a place or a source is not the file either, the whole
    /// list saying it did not read.
    #[test]
    fn a_field_inside_a_place_or_a_source_says_unreadable() {
        let mut v = serde_json::to_value(vec![entry()]).unwrap();
        v[0]["views"][0]["place"]["orderx"] = 1.into();
        assert_eq!(
            from_bytes(&serde_json::to_vec(&v).unwrap()),
            vec![unreadable()],
            "a place with an unnamed field read as it is"
        );
        let mut v = serde_json::to_value(vec![entry()]).unwrap();
        v[0]["views"][0]["source"]["kindx"] = "surface".into();
        assert_eq!(
            from_bytes(&serde_json::to_vec(&v).unwrap()),
            vec![unreadable()],
            "a source with an unnamed field read as it is"
        );
    }
    /// The poll's words read as whether the part answered (#2272): a good
    /// read and every answer the poll refused say it did, the asks that
    /// got no answer and a gateway status (the door answered for a part
    /// that did not) say it did not, and the rest say not known, a word
    /// this copy does not know among them, rather than a guess.
    #[test]
    fn the_fault_says_whether_the_part_answered() {
        let with = |at: Option<i64>, fault: Option<&str>| Entry {
            at,
            fault: fault.map(str::to_owned),
            ..entry()
        };
        assert_eq!(reached(&with(Some(1), None)), Some(true), "a good read");
        assert_eq!(reached(&with(None, None)), None, "nothing asked yet");
        for answered in [
            "status 500",
            "status 501",
            "status 505",
            "status 404",
            "not served",
            "version 2",
            "malformed",
            "too large",
        ] {
            assert_eq!(
                reached(&with(None, Some(answered))),
                Some(true),
                "{answered}"
            );
            assert_eq!(
                reached(&with(Some(1), Some(answered))),
                Some(true),
                "{answered}"
            );
        }
        for silent in [
            "timeout",
            "refused",
            "broken body",
            "status 502",
            "status 503",
            "status 504",
        ] {
            assert_eq!(
                reached(&with(Some(1), Some(silent))),
                Some(false),
                "{silent}"
            );
        }
        for unknown in [
            "cannot ask",
            "no door",
            "unreadable",
            "aged out",
            "status",
            "status ",
            "status 5x",
            "version",
            "a new word",
        ] {
            assert_eq!(reached(&with(Some(1), Some(unknown))), None, "{unknown}");
        }
    }
}
