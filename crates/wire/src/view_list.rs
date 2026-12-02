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

/// Where a view sits, and its place among the views of that kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// Where a view's content comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// and `unreadable` for a list whose kept text hides, as the
    /// sentinel's `unreadable` is for a file that does not read. The kind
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

/// What the poll wrote, as the status command reads it. A body that is
/// not the array of entries it promises is neither a failure nor silent:
/// the list becomes the one [`unreadable`] entry. Only the bytes of a
/// file that was there come here; an absent file is not this, it is the
/// caller's empty list.
pub fn from_bytes(body: &[u8]) -> Vec<Entry> {
    serde_json::from_slice(body).unwrap_or_else(|_| vec![unreadable()])
}

#[cfg(test)]
mod tests {
    use super::{
        Audience, Entry, Place, PlaceKind, Source, SourceKind, UNREADABLE_PART, from_bytes,
    };

    fn entry() -> Entry {
        Entry {
            part: "obeya".to_owned(),
            views: vec![super::View {
                id: "room".to_owned(),
                title: "Room".to_owned(),
                place: Place {
                    kind: PlaceKind::FactoryTab,
                    order: 10,
                },
                source: Source {
                    kind: SourceKind::Surface,
                    path: "/obeya/{factory}/room".to_owned(),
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
            br#"{"part": "obeya"}"#.as_slice(),
            br#"[{"part": "obeya", "views": []}, "a word"]"#.as_slice(),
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
}
