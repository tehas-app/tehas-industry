//! Two parts that name a remote, each on its own below.
//!
//! The two address readers: a git remote to its `RepoName`, and an issue
//! or pull request page to its `RepoName` and `Item`. Neither knows a
//! host: each reads against the host its caller names and refuses every
//! other. Each is strict: what it does not take is None, never a guess.
//!
//! The objects of the runner commands, `tehas remote`, in the shapes of
//! `api/remote-*.schema.json`: what a caller that runs an attempt outside
//! the factory reads and writes. The feature `remote-runner` is still being
//! built: these are the shapes, and nothing in tehas makes or reads them
//! yet. Each shape is frozen at 2.1.0 and only added to after it.
//!
//! An attempt is named by its cycle id, `<blueprint>-<attempt>`, and an
//! offer by its blueprint. Times are RFC 3339 in whole seconds and UTC, as
//! every factory surface prints them. The objects name no industry and no
//! annex, and a node and a runner only by the caller's names.

use std::fmt;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use crate::events::{rfc3339, CycleId};
use crate::{At, BlueprintNo, ChangeNo, Item, RepoName, TicketKey};

/// The repository a git remote on `host` names, or None.
///
/// Whitespace around the remote is trimmed. It takes `https://<host>/`,
/// `git@<host>:` and `ssh://git@<host>/`, and, when `ssh_host` names a
/// second host for ssh, `ssh://git@<ssh_host>/` and
/// `ssh://git@<ssh_host>:443/`, each followed by `owner/name`, then one
/// trailing `/` and one `.git` taken off. It refuses any other scheme,
/// host or port, a user or password in an `https` remote, the host in
/// another case, a path of more than owner and name, and an owner or name
/// outside `RepoName`'s rule. The case of owner and name is kept. A
/// `host` or `ssh_host` that is not a lower case host name (dot separated
/// labels, each 1 to 63 of ASCII lower case letters, digits and inner `-`)
/// reads nothing.
pub fn remote_repo(remote: &str, host: &str, ssh_host: Option<&str>) -> Option<RepoName> {
    if !host_ok(host) || !ssh_host.is_none_or(host_ok) {
        return None;
    }
    let remote = remote.trim();
    let rest = remote
        .strip_prefix("https://")
        .or_else(|| remote.strip_prefix("ssh://git@"))
        .and_then(|r| r.strip_prefix(host)?.strip_prefix('/'))
        .or_else(|| {
            remote
                .strip_prefix("git@")?
                .strip_prefix(host)?
                .strip_prefix(':')
        })
        .or_else(|| {
            let r = remote.strip_prefix("ssh://git@")?.strip_prefix(ssh_host?)?;
            r.strip_prefix(":443/").or_else(|| r.strip_prefix('/'))
        })?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    RepoName::new(rest).ok()
}

/// The repository and item an issue or pull request page on `host` names,
/// or None.
///
/// It takes `https://<host>/owner/name/issues/N`, an issue as
/// `Item::Ticket` of `TicketKey::Number`, and
/// `https://<host>/owner/name/pull/N`, a pull request as `Item::Change`.
/// An anchor (`#...`) after the number is set aside when it is not empty
/// and holds only ASCII letters, digits, `_` and `-`. N is digits with no
/// leading zero, from 1 to `u64::MAX`. It refuses anything around the
/// address, a trailing `/`, a query, any other anchor, more path after the
/// number, another kind of page, scheme, host or port, and an owner or
/// name outside `RepoName`'s rule. A caller that wants a pull request
/// alone matches the kind itself. A `host` that is not a lower case host name reads nothing.
pub fn item_link(url: &str, host: &str) -> Option<(RepoName, Item)> {
    if !host_ok(host) {
        return None;
    }
    let rest = url
        .strip_prefix("https://")?
        .strip_prefix(host)?
        .strip_prefix('/')?;
    let path = match rest.split_once('#') {
        Some((path, anchor)) if anchor_ok(anchor) => path,
        Some(_) => return None,
        None => rest,
    };
    let mut parts = path.split('/');
    let (Some(owner), Some(name), Some(kind), Some(number), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    let repo = RepoName::new(format!("{owner}/{name}")).ok()?;
    let number = item_number(number)?;
    let item = match kind {
        "issues" => Item::Ticket(TicketKey::Number(number)),
        "pull" => Item::Change(ChangeNo::from(number)),
        _ => return None,
    };
    Some((repo, item))
}

/// A host name as a caller names it: dot separated labels, each 1 to 63
/// lower case ASCII letters, digits and `-`, a `-` neither first nor last.
fn host_ok(host: &str) -> bool {
    host.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// An anchor a page may carry: not empty, ASCII letters, digits, `_` and
/// `-`.
fn anchor_ok(anchor: &str) -> bool {
    !anchor.is_empty()
        && anchor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// An item's number as a page writes it: ASCII digits, no leading zero,
/// not zero, at most `u64::MAX`.
fn item_number(s: &str) -> Option<NonZeroU64> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<NonZeroU64>().ok()
}

/// What `tehas remote offers --json` prints: the room for attempts run
/// outside the factory and the attempts it offers now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteOffers {
    /// The object's version, 1.
    pub api: u32,
    /// How many attempts may be offered or out at once, and how many are.
    pub room: RemoteRoom,
    /// The attempts offered now, oldest first. Empty when placement is
    /// `local`.
    pub offers: Vec<RemoteOffer>,
}

new!(
    RemoteOffers {
        api: u32,
        room: RemoteRoom
    },
    offers
);

/// The room of `offers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteRoom {
    /// `TEHAS_REMOTE_ROOM`: the most attempts offered or out at once, 0
    /// when placement is `local`.
    pub remote_room: u64,
    /// The attempts taken and not yet ended.
    pub out: u64,
}

new!(RemoteRoom {
    remote_room: u64,
    out: u64
});

/// An attempt the factory offers, named by its blueprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteOffer {
    /// The blueprint the attempt would work.
    pub blueprint: BlueprintNo,
    /// A cycle or a test run.
    pub kind: RemoteKind,
    /// The CPU it needs, in thousandths of a core.
    pub cpu_milli: u64,
    /// The memory it needs, in bytes.
    pub mem_bytes: u64,
    /// The platform its image is built for, as `linux/amd64`.
    pub platform: String,
    /// The image it runs in.
    pub image: RemoteImage,
    /// When it was first offered.
    #[serde(with = "rfc3339")]
    pub offered_at: At,
}

new!(RemoteOffer {
    blueprint: BlueprintNo,
    kind: RemoteKind,
    cpu_milli: u64,
    mem_bytes: u64,
    platform: String,
    image: RemoteImage,
    offered_at: At,
});

/// What an attempt is. May grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum RemoteKind {
    /// A cycle of a blueprint.
    Cycle,
    /// A test run.
    Test,
    /// A kind this copy does not know.
    #[serde(other)]
    Unknown,
}

/// An image, by its registry and its digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteImage {
    /// The registry and repository it is pulled from.
    pub registry: String,
    /// `sha256:` and 64 lower-case hex digits.
    pub digest: String,
}

new!(RemoteImage {
    registry: String,
    digest: String
});

/// What `tehas remote take --json` prints: the attempt the caller now
/// holds, recorded `requested` before it is printed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteAttempt {
    /// The object's version, 1.
    pub api: u32,
    /// The id of the factory's state store, 32 lower-case hex digits, as
    /// `tehas api --json` prints it.
    pub store: String,
    /// The attempt's cycle id, unique within the store.
    pub cycle: CycleId,
    /// A cycle or a test run.
    pub kind: RemoteKind,
    /// The CPU it needs, in thousandths of a core.
    pub cpu_milli: u64,
    /// The memory it needs, in bytes.
    pub mem_bytes: u64,
    /// The platform its image is built for.
    pub platform: String,
    /// The image it runs in.
    pub image: RemoteImage,
    /// The command to run in the image, one word per item.
    pub command: Vec<String>,
    /// The bounds it runs under.
    pub limits: RemoteLimits,
    /// The hosts it may reach, each `host` or `host:port`.
    pub egress_hosts: Vec<String>,
    /// The workspace `tehas remote download` prints.
    pub workspace: RemoteWorkspace,
    /// The models it may call, by name, never with a key.
    pub models: Vec<String>,
    /// When the factory recorded it taken.
    #[serde(with = "rfc3339")]
    pub placed_at: At,
}

new!(
    RemoteAttempt {
        api: u32,
        store: String,
        cycle: CycleId,
        kind: RemoteKind,
        cpu_milli: u64,
        mem_bytes: u64,
        platform: String,
        image: RemoteImage,
        limits: RemoteLimits,
        workspace: RemoteWorkspace,
        placed_at: At,
    },
    command,
    egress_hosts,
    models
);

/// The bounds of an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteLimits {
    /// The longest it may run.
    pub work_timeout_ms: u64,
    /// The longest it may go without progress.
    pub work_stall_ms: u64,
    /// How much longer than `work_timeout_ms` it may take to end by itself
    /// before it is stopped. The same time is given after a stop signal.
    pub work_grace_ms: u64,
    /// The most scratch space it may use.
    pub scratch_max_bytes: u64,
}

new!(RemoteLimits {
    work_timeout_ms: u64,
    work_stall_ms: u64,
    work_grace_ms: u64,
    scratch_max_bytes: u64,
});

/// The workspace of an attempt, a git bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteWorkspace {
    /// The sha256 of the bundle, 64 lower-case hex digits.
    pub sha256: String,
    /// Its size.
    pub bytes: u64,
}

new!(RemoteWorkspace {
    sha256: String,
    bytes: u64
});

/// What `tehas remote token --json` prints: a new token for the attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteToken {
    /// The object's version, 1.
    pub api: u32,
    /// The token.
    pub token: TokenText,
    /// When it expires.
    #[serde(with = "rfc3339")]
    pub expires_at: At,
    /// How long it has left, counted from when it was made.
    pub expires_in_ms: u64,
}

new!(RemoteToken {
    api: u32,
    token: TokenText,
    expires_at: At,
    expires_in_ms: u64,
});

/// A token's text: written and read, and never shown by `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TokenText(String);

impl TokenText {
    /// Wraps the text as it is.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TokenText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenText(..)")
    }
}

/// What a caller gives `tehas remote check-in` on its standard input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteCheckIn {
    /// Where the attempt is.
    pub state: RemoteRunState,
    /// The node it runs on, by the caller's name.
    pub node: String,
    /// The runner that runs it on the node, by the caller's name.
    pub runner: String,
    /// Its progress lines since the last check-in: at most 64 lines of at
    /// most 1024 characters each, 65536 characters in all.
    pub progress: Vec<String>,
}

new!(
    RemoteCheckIn {
        state: RemoteRunState,
        node: String,
        runner: String,
    },
    progress
);

/// Where an attempt is, as its caller reports it. May grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum RemoteRunState {
    /// Taken, and not yet starting.
    Requested,
    /// Starting on its node.
    Starting,
    /// Running.
    Running,
    /// Being stopped.
    Cancelling,
    /// A state this copy does not know.
    #[serde(other)]
    Unknown,
}

/// What `tehas remote check-in --json` prints: whether the caller goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteHold {
    /// The object's version, 1.
    pub api: u32,
    /// Go on, or stop the attempt.
    pub hold: Hold,
    /// Why it stops, or None.
    pub reason: Option<String>,
}

new!(
    RemoteHold {
        api: u32,
        hold: Hold
    },
    reason
);

/// The answer of a check-in. Exhaustive: a caller does one or the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hold {
    /// The factory still holds the attempt.
    Continue,
    /// The factory cancels it, or no longer holds it.
    Stop,
}

/// What a caller gives `tehas remote result` on its standard input, once
/// the runner confirmed that no task of the attempt remains. `D` is the
/// result document the runner wrote, the one a local cycle reads: this
/// object adds no shape of its own to it, so the reader types it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteResult<D> {
    /// The status the attempt's command ended with.
    pub exit_status: u8,
    /// How it ended.
    pub facts: RemoteFacts,
    /// The node it ran on.
    pub node: String,
    /// The runner that ran it on the node, by the caller's name.
    pub runner: String,
    /// The runner's result document.
    pub document: D,
}

impl<D> RemoteResult<D> {
    /// A `RemoteResult` of the fields given.
    pub fn new(
        exit_status: u8,
        facts: RemoteFacts,
        node: String,
        runner: String,
        document: D,
    ) -> Self {
        Self {
            exit_status,
            facts,
            node,
            runner,
            document,
        }
    }
}

/// How an attempt ended, as its runner saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteFacts {
    /// It reached its time limit.
    pub timed: bool,
    /// It stalled.
    pub stalled: bool,
    /// It ran out of memory.
    pub oom: bool,
    /// It was killed.
    pub killed: bool,
    /// It never started.
    pub nostart: bool,
    /// The runner's own exit status, or None when it gave none.
    pub runner_exit: Option<u8>,
}

/// What `tehas remote result --json` and `tehas remote stopped --json`
/// print: the attempt's final state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct RemoteState {
    /// The object's version, 1.
    pub api: u32,
    /// The attempt's cycle id.
    pub cycle: CycleId,
    /// How it ended.
    pub state: RemoteEnd,
    /// The time before which the blueprint's next attempt does not start,
    /// or None when the end needs no fence.
    #[serde(with = "rfc3339::option")]
    pub fence_until: Option<At>,
    /// The attempt's tokens revoked at its end.
    pub tokens_revoked: u64,
    /// Its tokens not revoked: the fence waits for the last of them to
    /// expire.
    pub tokens_unrevoked: u64,
}

new!(
    RemoteState {
        api: u32,
        cycle: CycleId,
        state: RemoteEnd,
    },
    fence_until,
    tokens_revoked,
    tokens_unrevoked
);

/// The final state of an attempt. `stopped --outcome` takes every word
/// but `finished`, which only a result gives. May grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum RemoteEnd {
    /// Its result was taken.
    Finished,
    /// The runner refused it.
    Refused,
    /// It failed on the runner.
    Failed,
    /// Its caller lost it, or its check-ins stopped.
    Lost,
    /// It was cancelled.
    Cancelled,
    /// A final state this copy does not know.
    #[serde(other)]
    Unknown,
}
