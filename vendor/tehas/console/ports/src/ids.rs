//! What names a thing: keys, numbers, references, opaque tokens, `Rev`,
//! `Item`, `WebLink`, `GitRemote`, `RepoName`, `At`.

use std::fmt;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

/// A text that a checked type refused when it was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotValid {
    /// The type that refused it.
    pub what: &'static str,
}

impl fmt::Display for NotValid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a valid {}", self.what)
    }
}

impl std::error::Error for NotValid {}

/// A text newtype that holds whatever it is given: stored and compared only.
macro_rules! opaque {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wraps the text as it is.
            pub fn new(text: impl Into<String>) -> Self {
                Self(text.into())
            }

            /// The text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
pub(crate) use opaque;

/// A text newtype checked when made, and again when read back.
macro_rules! checked {
    ($(#[$doc:meta])* $name:ident, $what:literal, $ok:path) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// The text, if it keeps the rule.
            pub fn new(text: impl Into<String>) -> Result<Self, $crate::NotValid> {
                let text = text.into();
                if $ok(&text) {
                    Ok(Self(text))
                } else {
                    Err($crate::NotValid { what: $what })
                }
            }

            /// The text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = $crate::NotValid;
            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::new(text)
            }
        }

        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.0
            }
        }
    };
}

pub(crate) use checked;

/// A number newtype that is never zero.
macro_rules! number {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(NonZeroU64);

        impl $name {
            /// The number, or None for 0.
            pub fn new(n: u64) -> Option<Self> {
                NonZeroU64::new(n).map(Self)
            }

            /// The number.
            pub fn get(self) -> u64 {
                self.0.get()
            }
        }

        impl From<NonZeroU64> for $name {
            fn from(n: NonZeroU64) -> Self {
                Self(n)
            }
        }
    };
}

/// A ticket on the tickets supplier. On a code host's own tracker its
/// number; on a separate tracker its key, kept whole and never split.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TicketKey {
    /// The ticket's number.
    Number(NonZeroU64),
    /// The ticket's key.
    Key(KeyText),
}

impl TicketKey {
    /// The blueprint that is this ticket, where ticket and blueprint are one
    /// item: the blueprint of the same number for a `Number`, None for a
    /// `Key`. This leans on "one ticket, one key": a code-host adapter
    /// writes a ticket of its own tracker as a `Number`, and a separate
    /// tracker's tickets are `Key`s, never one item with a blueprint.
    pub fn same_item(&self) -> Option<BlueprintNo> {
        match self {
            TicketKey::Number(n) => Some(BlueprintNo::from(*n)),
            TicketKey::Key(_) => None,
        }
    }
}

checked!(
    /// A ticket's key. Checked when made: 1 to 128 of ASCII letters, digits,
    /// `.`, `_`, `:`, `/` and `-`, the rule of `key(n)` in the vendored
    /// table. Never parsed.
    KeyText,
    "ticket key",
    key_text_ok
);

fn key_text_ok(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
}

number!(
    /// A blueprint's number on the code host. Never assumed equal to a
    /// ticket's.
    BlueprintNo
);

number!(
    /// A change's number on the code host. Never assumed in the same number
    /// space as a blueprint's.
    ChangeNo
);

number!(
    /// A run of the code host's automation: the site's own number for it,
    /// in a number space of its own.
    RunId
);

/// What a number names where tickets, blueprints and changes share one
/// number space (a code host's own tracker). A caller asks; it never guesses.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Item {
    /// The number is a ticket's.
    Ticket(TicketKey),
    /// The number is a change's.
    Change(ChangeNo),
}

/// An item in another project or on another site: named, never followed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ref<T> {
    /// An item of this project.
    Here(T),
    /// An item of another project, by its names.
    Elsewhere {
        /// The other project.
        project: ProjectName,
        /// The item there.
        item: ItemName,
    },
}

/// The item name of a ticket the site counts and does not name: its handle
/// may not see it. Its project's name says as little, and is never what tells
/// one. Each such reference stands for a ticket of its own, so two that are
/// equal are two tickets; none has a title, a link or a cite.
pub const UNSEEN_ITEM: &str = "unknown";

impl<T> Ref<T> {
    /// Whether it stands for a ticket the handle may not see
    /// ([`UNSEEN_ITEM`]).
    pub fn is_unseen(&self) -> bool {
        matches!(self, Ref::Elsewhere { item, .. } if item.as_str() == UNSEEN_ITEM)
    }
}

opaque!(
    /// A project as its site names it, for display. A caller never parses it.
    ProjectName
);
opaque!(
    /// An item as its site names it, for display. A caller never parses it.
    ItemName
);
opaque!(
    /// A project's own id on its site, made by the adapter: it stays when
    /// the project is renamed or moved, and a project made again under the
    /// same name has another. Setup records it, and a pinned write handle
    /// compares it before it writes. Stored and compared only.
    ProjectId
);

opaque!(
    /// A comment's id, made by the adapter and read back. Stored and
    /// compared only.
    CommentId
);
opaque!(
    /// A release target's id, made by the adapter. Stored and compared only.
    TargetId
);
opaque!(
    /// A release's id, made by the adapter. Stored and compared only.
    ReleaseId
);
opaque!(
    /// A mark's own id on the site, made by the adapter: it stays when the
    /// mark is renamed, so a caller pins a mark by it. Stored and compared
    /// only.
    MarkId
);
opaque!(
    /// An event's own id on the site, made by the adapter. Stored and
    /// compared only.
    EventId
);
opaque!(
    /// An attachment's id, made by the adapter. Stored and compared only.
    AttachmentId
);
opaque!(
    /// What an item looked like when read; a conditional write names it.
    Revision
);
opaque!(
    /// Where a delta read stopped.
    Cursor
);

checked!(
    /// A work order's id, given by an industry and carried by the factory:
    /// the factory never makes one and never resolves one. Checked when
    /// made: the canonical text of a version 7 UUID, lowercase, with the
    /// RFC 4122 variant: digits and lowercase hex in the 8-4-4-4-12 groups,
    /// a `7` for the version and one of `8`, `9`, `a`, `b` for the variant.
    /// Nothing mints one: only a parse, from an industry, makes a value.
    WorkOrderId,
    "work order id",
    work_order_id_ok
);

fn work_order_id_ok(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    let dash = |i: usize| b[i] == b'-';
    if !(dash(8) && dash(13) && dash(18) && dash(23)) {
        return false;
    }
    let hex = |i: usize| matches!(b[i], b'0'..=b'9' | b'a'..=b'f');
    (0..36).filter(|i| !matches!(i, 8 | 13 | 18 | 23)).all(hex)
        && b[14] == b'7'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
}

checked!(
    /// An item's own id on a site, made by the adapter and read back: the
    /// adapter promises it survives a move of the item. Stored and
    /// compared only. Checked when made: 1 to 256 characters, the text of
    /// the longest id a site of ours gives with room.
    StableId,
    "stable id",
    stable_id_ok
);

fn stable_id_ok(s: &str) -> bool {
    (1..=256).contains(&s.chars().count())
}

checked!(
    /// A commit. Checked when made: hex, 7 to 64 characters.
    CommitId,
    "commit id",
    commit_ok
);

fn commit_ok(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

checked!(
    /// A branch. Checked when made: git's rules for a ref name.
    Branch,
    "branch",
    ref_name_ok
);
checked!(
    /// A tag. Checked when made: git's rules for a ref name.
    TagName,
    "tag",
    ref_name_ok
);

/// Git's rules for a ref name, and no leading `-`, as git asks of a branch.
fn ref_name_ok(s: &str) -> bool {
    let bad_byte = |b: u8| {
        b < 0x20 || b == 0x7f || matches!(b, b' ' | b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\')
    };
    !s.is_empty()
        && s != "@"
        && !s.starts_with(['/', '-'])
        && !s.ends_with(['/', '.'])
        && !s.contains("..")
        && !s.contains("//")
        && !s.contains("@{")
        && !s.bytes().any(bad_byte)
        && s.split('/')
            .all(|part| !part.starts_with('.') && !part.ends_with(".lock"))
}

checked!(
    /// A file of the product, relative, no `..`, no leading `/`.
    RepoPath,
    "product path",
    repo_path_ok
);

fn repo_path_ok(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('/') && s.split('/').all(|part| part != "..")
}

checked!(
    /// A name a project gives its own mark, or a site gives a type of
    /// ticket. Checked when made: ASCII letters, digits, `-`, `_`, `:`,
    /// `.`, `/` and spaces, 1 to 50. A write of one outside the rule cannot be
    /// made. Reading a site's list of marks never fails on a name: the read
    /// leaves a name that breaks the rule out of the list and returns it, for
    /// the adapter to report through its notices, as it reports a variant it
    /// does not know.
    MarkName,
    "mark name",
    mark_name_ok
);

/// A site's list of mark names, read: the names that keep the rule, in the
/// list's order, and the names left out, each once, for a notice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkNames {
    /// The names that keep the rule, in the order the site gave them.
    pub kept: Vec<MarkName>,
    /// The names left out because they break the rule, as the site gave them.
    pub left_out: Vec<String>,
}

impl MarkName {
    /// A site's list of names, read without failing: each name that keeps
    /// the rule is kept, and each that breaks it is left out and returned.
    pub fn read_list<S: Into<String>>(names: impl IntoIterator<Item = S>) -> MarkNames {
        let mut read = MarkNames::default();
        for name in names {
            let name = name.into();
            match MarkName::new(name.clone()) {
                Ok(kept) => read.kept.push(kept),
                Err(_) if !read.left_out.contains(&name) => read.left_out.push(name),
                Err(_) => {}
            }
        }
        read
    }
}

fn mark_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 50
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.' | b'/' | b' ')
        })
}

checked!(
    /// A file of a release, as the release names it. Checked when made: not
    /// empty, no `/` or `\`, not `.` or `..`, no control character.
    FileName,
    "release file name",
    file_name_ok
);

fn file_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Where to read a file of the product.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rev {
    /// At a commit.
    Commit(CommitId),
    /// At a branch's head.
    Branch(Branch),
    /// At a tag.
    Tag(TagName),
}

checked!(
    /// A link a person opens. Returned for display, and taken in one place
    /// only: a commit status's link, which the site shows and never
    /// follows. Checked when made: `https`, no user or password part, no
    /// space or control character, at most 8,192 characters, room for a
    /// new-ticket link with its text filled in. The adapter passes it through
    /// as text and never calls it.
    WebLink,
    "web link",
    web_link_ok
);

/// The most characters a `WebLink` holds.
pub const WEB_LINK_MAX: usize = 8192;

fn web_link_ok(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    s.chars().count() <= WEB_LINK_MAX
        && !host.is_empty()
        && !host.contains('@')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

checked!(
    /// A git remote, `https` or `ssh`, returned for git alone, never taken by
    /// a port. Checked when made: `https://`, `ssh://`, or the short ssh form
    /// `user@host:path`.
    GitRemote,
    "git remote",
    git_remote_ok
);

fn git_remote_ok(s: &str) -> bool {
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("ssh://"))
    {
        return !rest.is_empty();
    }
    // The short form: user@host:path, with no scheme.
    match s.split_once(':') {
        Some((user_host, path)) => {
            !path.is_empty()
                && !user_host.contains('/')
                && user_host
                    .split_once('@')
                    .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty())
        }
        None => false,
    }
}

checked!(
    /// A repository as its code host names it, `owner/name`. Checked when
    /// made: two parts, each 1 or more of ASCII letters, digits, `-`, `_`
    /// and `.`, and neither `.` nor `..`. The case is kept.
    RepoName,
    "repository name",
    repo_name_ok
);

impl RepoName {
    /// The owner, before the `/`.
    pub fn owner(&self) -> &str {
        self.0.split_once('/').map_or("", |(owner, _)| owner)
    }

    /// The name, after the `/`.
    pub fn name(&self) -> &str {
        self.0.split_once('/').map_or("", |(_, name)| name)
    }
}

fn repo_name_ok(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    s.split_once('/')
        .is_some_and(|(owner, name)| part(owner) && part(name))
}

/// Seconds since the epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct At(i64);

impl At {
    /// The time, `secs` seconds after the epoch.
    pub fn new(secs: i64) -> Self {
        Self(secs)
    }

    /// Seconds since the epoch.
    pub fn secs(self) -> i64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unseen_ticket_is_told_by_its_item_alone() {
        let of = |project: &str, item: &str| Ref::<TicketKey>::Elsewhere {
            project: ProjectName::new(project),
            item: ItemName::new(item),
        };
        assert!(of("unknown/unknown", "unknown").is_unseen());
        assert!(of("acme/other", "unknown").is_unseen());
        assert!(!of("unknown/unknown", "9").is_unseen());
        let here = TicketKey::Key(KeyText::new("unknown").unwrap());
        assert!(!Ref::Here(here).is_unseen());
    }

    #[test]
    fn a_numbered_ticket_is_the_blueprint_of_its_number() {
        let n = NonZeroU64::new(7).unwrap();
        assert_eq!(TicketKey::Number(n).same_item(), BlueprintNo::new(7));
        let key = TicketKey::Key(KeyText::new("7").unwrap());
        assert_eq!(key.same_item(), None);
    }

    #[test]
    fn key_text_is_1_to_128_of_the_tables_key_set() {
        assert!(KeyText::new("ABC-12").is_ok());
        assert!(KeyText::new("123").is_ok());
        assert!(KeyText::new("org/repo:12").is_ok());
        for p in [".", "_", ":", "/", "-"] {
            assert!(KeyText::new(format!("a{p}b")).is_ok(), "{p}");
            assert!(KeyText::new(p).is_ok(), "{p}");
        }
        assert!(KeyText::new("a".repeat(128)).is_ok());
        assert_eq!(
            KeyText::new("a".repeat(129)),
            Err(NotValid { what: "ticket key" })
        );
        for bad in ["", "AB 12", "AB#12", "a>b", "-->", "a,b", "\u{e4}", "a\tb"] {
            assert!(KeyText::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn numbers_are_never_zero() {
        assert_eq!(BlueprintNo::new(0), None);
        assert_eq!(BlueprintNo::new(7).map(BlueprintNo::get), Some(7));
        assert_eq!(ChangeNo::new(0), None);
    }

    #[test]
    fn a_commit_is_7_to_64_hex() {
        assert!(CommitId::new("abc1234").is_ok());
        assert!(CommitId::new("ABC1234").is_ok());
        assert!(CommitId::new("f".repeat(64)).is_ok());
        assert!(CommitId::new("abc123").is_err());
        assert!(CommitId::new("f".repeat(65)).is_err());
        assert!(CommitId::new("abc123g").is_err());
    }

    #[test]
    fn a_ref_name_keeps_gits_rules() {
        for good in ["main", "fix/typo", "v2.0.0", "a-b_c", "t4.1a"] {
            assert!(Branch::new(good).is_ok(), "{good}");
            assert!(TagName::new(good).is_ok(), "{good}");
        }
        for bad in [
            "", "@", "/main", "main/", "main.", "a..b", "a//b", "a@{b", "a b", "a~b", "a^b", "a:b",
            "a?b", "a*b", "a[b", "a\\b", "a\tb", ".hidden", "a/.b", "a.lock", "a/b.lock", "-x",
        ] {
            assert!(Branch::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_product_path_is_relative_with_no_dot_dot() {
        assert!(RepoPath::new("src/lib.rs").is_ok());
        assert!(RepoPath::new("a..b/c").is_ok());
        assert!(RepoPath::new("").is_err());
        assert!(RepoPath::new("/etc/passwd").is_err());
        assert!(RepoPath::new("a/../b").is_err());
        assert!(RepoPath::new("..").is_err());
    }

    #[test]
    fn a_mark_name_is_up_to_50_of_its_set() {
        assert!(MarkName::new("area: docs").is_ok());
        assert!(MarkName::new("v1.2-later").is_ok());
        assert!(MarkName::new("a".repeat(50)).is_ok());
        assert!(MarkName::new("a".repeat(51)).is_err());
        assert!(MarkName::new("").is_err());
        for bad in ["a#b", "a,b", "a\\b", "a\tb", "\u{e4}", "a>b"] {
            assert!(MarkName::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_mark_name_may_hold_underscores_and_slashes() {
        for good in ["dependabot_style", "area/ui", "kind/bug", "a_b/c"] {
            assert!(MarkName::new(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn reading_a_list_of_mark_names_never_fails_and_leaves_out_a_bad_name() {
        let read = MarkName::read_list([
            "area: docs",
            "a#b",
            "v1.2-later",
            "",
            "a#b",
            &"a".repeat(51),
        ]);
        let kept: Vec<&str> = read.kept.iter().map(MarkName::as_str).collect();
        assert_eq!(kept, ["area: docs", "v1.2-later"]);
        assert_eq!(
            read.left_out,
            ["a#b".to_string(), String::new(), "a".repeat(51)]
        );
        assert_eq!(
            MarkName::read_list(Vec::<String>::new()),
            MarkNames::default()
        );
    }

    #[test]
    fn a_release_file_name_is_one_name() {
        assert!(FileName::new("tehas-2.0.0.tar.gz").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", "a\nb"] {
            assert!(FileName::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_web_link_is_https_with_no_user_and_at_most_8192() {
        assert!(WebLink::new("https://example.test/a?b=c#d").is_ok());
        assert!(WebLink::new(format!("https://example.test/{}", "a".repeat(6000))).is_ok());
        let long = format!("https://example.test/{}", "a".repeat(8192 - 21));
        assert_eq!(long.len(), WEB_LINK_MAX);
        assert!(WebLink::new(long.clone()).is_ok());
        assert!(WebLink::new(format!("{long}a")).is_err());
        for bad in [
            "http://example.test/",
            "https://",
            "https:///path",
            "https://user@example.test/",
            "https://user:pass@example.test/",
            "https://example.test/a b",
            "ftp://example.test/",
            "example.test",
        ] {
            assert!(WebLink::new(bad).is_err(), "{bad:?}");
        }
        assert!(WebLink::new("https://example.test/a@b").is_ok());
    }

    #[test]
    fn a_git_remote_is_https_or_ssh() {
        for good in [
            "https://example.test/o/p.git",
            "ssh://git@example.test/o/p.git",
            "git@example.test:o/p.git",
        ] {
            assert!(GitRemote::new(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "http://example.test/o/p",
            "file:///o/p",
            "example.test:o/p",
            "/o/p",
        ] {
            assert!(GitRemote::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn opaque_ids_keep_their_text() {
        assert_eq!(Revision::new("r1").as_str(), "r1");
        assert_eq!(At::new(-5).secs(), -5);
    }

    #[test]
    fn a_work_order_id_round_trips_as_canonical_text() {
        for good in [
            "018f3e2c-7a41-7d2a-9b6f-3c1d2e4f5a6b",
            "00000000-0000-7000-8000-000000000000",
            "ffffffff-ffff-7fff-bfff-ffffffffffff",
        ] {
            let id = WorkOrderId::new(good).expect(good);
            assert_eq!(id.as_str(), good);
            assert_eq!(String::from(id), good);
        }
    }

    #[test]
    fn a_work_order_id_refuses_every_version_but_7_and_variant_but_rfc_4122() {
        for bad in [
            // Other versions.
            "018f3e2c-7a41-4d2a-9b6f-3c1d2e4f5a6b",
            "018f3e2c-7a41-6d2a-9b6f-3c1d2e4f5a6b",
            "018f3e2c-7a41-1d2a-9b6f-3c1d2e4f5a6b",
            "00000000-0000-0000-0000-000000000000",
            // Other variants.
            "018f3e2c-7a41-7d2a-0b6f-3c1d2e4f5a6b",
            "018f3e2c-7a41-7d2a-fb6f-3c1d2e4f5a6b",
            // Not the canonical lowercase text.
            "018F3E2C-7A41-7D2A-9B6F-3C1D2E4F5A6B",
            "018f3e2c7a417d2a9b6f3c1d2e4f5a6b",
            "018f3e2c-7a41-7d2a-9b6f-3c1d2e4f5a6",
            "018f3e2c-7a41-7d2a-9b6f-3c1d2e4f5a6bb",
            "{018f3e2c-7a41-7d2a-9b6f-3c1d2e4f5a6b}",
            "",
            "g18f3e2c-7a41-7d2a-9b6f-3c1d2e4f5a6b",
        ] {
            assert_eq!(
                WorkOrderId::new(bad),
                Err(NotValid {
                    what: "work order id"
                }),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_stable_id_is_1_to_256_of_text() {
        assert!(StableId::new("I_kwDOV9wUYc8AAAABi_XKUg").is_ok());
        assert!(StableId::new("1").is_ok());
        assert!(StableId::new("a".repeat(256)).is_ok());
        assert_eq!(StableId::new(""), Err(NotValid { what: "stable id" }));
        assert_eq!(
            StableId::new("a".repeat(257)),
            Err(NotValid { what: "stable id" })
        );
        // Characters, not bytes: 256 two-byte characters are 512 bytes.
        assert!(StableId::new("é".repeat(256)).is_ok());
        assert_eq!(
            StableId::new("é".repeat(257)),
            Err(NotValid { what: "stable id" })
        );
    }
}
