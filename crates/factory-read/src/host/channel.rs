//! The factory's commands that set its read interface up, asked over the
//! command channel. What a factory prints is bounded in bytes and in time and
//! read into this crate's types; nothing else of it is kept, and none of its
//! words is in an error.

use std::fmt;
use std::time::Duration;

use factory_api::factory::Backend;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout, timeout_at};

use super::{Fault, Mark};
use crate::answers::{Body, Unread};
use crate::commands::{
    CertMade, CertPin, CertShow, CertSwitched, KeyId, KeyList, KeyMade, KeyName, KeysRemoved,
};
use crate::record::Reader;

/// How long one command may take. The host's own way to run one ends sooner.
const TIME: Duration = Duration::from_secs(60);
/// More than any of these commands prints: 64 keys, or two certificates.
const MOST: usize = 64 << 10;

/// Why a command gave no answer. A command that made a key may have printed it
/// in any place, so nothing that was printed is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unasked {
    /// The command was not run.
    NotRun,
    /// It ended with this status, or by a signal.
    Ended(Option<i32>),
    Slow,
    TooLarge,
    /// What it printed is no answer of the command.
    NotUnderstood,
}

impl fmt::Display for Unasked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unasked::NotRun => f.write_str("could not be run"),
            Unasked::Ended(Some(status)) => write!(f, "ended with {status}"),
            Unasked::Ended(None) => f.write_str("was ended by a signal"),
            Unasked::Slow => f.write_str("took too long"),
            Unasked::TooLarge => f.write_str("printed too much"),
            Unasked::NotUnderstood => f.write_str("printed what was not understood"),
        }
    }
}

impl std::error::Error for Unasked {}

impl From<Unread> for Unasked {
    fn from(e: Unread) -> Self {
        match e {
            Unread::TooLarge { .. } => Unasked::TooLarge,
            Unread::NotOurs | Unread::Damaged { .. } => Unasked::NotUnderstood,
        }
    }
}

/// The name that a reader's keys have at the factory, with the mark of the host
/// that made them. Industry removes the keys of its own mark that it does not
/// hold, and no others: a second host leaves the first one's alone.
pub(super) fn key_name(mark: &Mark, reader: Reader) -> String {
    format!("{}{}", mark.names(), reader.word())
}

/// What a reader's key may read.
fn rights(reader: Reader) -> &'static str {
    match reader {
        Reader::Watch => "status,events",
        Reader::Console => "status,runs,logs",
        Reader::Session => "status,events,runs",
    }
}

/// How long the removal of all keys at one factory may take. A list and the
/// three or six keys that a host has there are done in seconds, and one command
/// that does not answer is ended after 20 of them. But the list is the factory's
/// own, and may name as many keys as fit in it.
const REMOVAL: Duration = Duration::from_secs(2 * 60);
/// The same for all factories of a host. An upgrade gives the whole way back 30
/// minutes, and no number of slow factories is to use them up.
pub const REMOVALS: Duration = Duration::from_secs(10 * 60);
/// How many factories are asked at once.
const AT_ONCE: usize = 8;

/// Removes the keys of this host's `mark` at each of `factories`, where industry
/// gives its reads over HTTPS up. Nobody is asked to make new ones, so it needs
/// neither the record nor the place of the keys. A closed store is left alone.
/// Those whose keys were not all removed come back; none holds up another.
pub async fn remove_keys<B: Backend>(
    backend: &B,
    factories: &[String],
    mark: &Mark,
) -> Vec<(String, Fault)> {
    let end = Instant::now() + REMOVALS;
    let turns = Semaphore::new(AT_ONCE);
    let all = factories.iter().map(|factory| async {
        let channel = Channel {
            backend,
            factory,
            mark,
        };
        let its_turn = async {
            let _turn = turns.acquire().await;
            timeout(REMOVAL, channel.remove_all()).await
        };
        let removed = match timeout_at(end, its_turn).await {
            Ok(Ok(removed)) => removed,
            Ok(Err(_)) | Err(_) => Err(Fault::TooLong),
        };
        removed.err().map(|fault| (factory.clone(), fault))
    });
    join_all(all).await.into_iter().flatten().collect()
}

/// The commands of one factory.
///
/// They belong with the other commands of `tehas`, as methods of
/// `factory_api::factory::Factory`, and go there when the read interface is no
/// longer being built: a public name there is in the frozen list of names.
/// Until then this is the one other place that runs a backend itself.
pub(super) struct Channel<'a, B> {
    pub(super) backend: &'a B,
    pub(super) factory: &'a str,
    pub(super) mark: &'a Mark,
}

impl<B: Backend> Channel<'_, B> {
    pub(super) async fn show(&self) -> Result<CertShow, Unasked> {
        let args = ["read-cert", "show", "--json"];
        self.ask(&args, |body| body.cert_show()).await
    }

    pub(super) async fn make_cert(&self) -> Result<CertMade, Unasked> {
        let args = ["read-cert", "make", "--json"];
        self.ask(&args, |body| body.cert_made()).await
    }

    pub(super) async fn switch(&self, to: &CertPin) -> Result<CertSwitched, Unasked> {
        let args = ["read-cert", "switch", "--to", to.as_str(), "--json"];
        self.ask(&args, |body| body.cert_switched()).await
    }

    pub(super) async fn keys(&self) -> Result<KeyList, Unasked> {
        let args = ["read-key", "list", "--json"];
        self.ask(&args, |body| body.key_list()).await
    }

    pub(super) async fn make_key(&self, reader: Reader) -> Result<KeyMade, Unasked> {
        let (name, rights) = (key_name(self.mark, reader), rights(reader));
        let args = [
            "read-key",
            "make",
            "--name",
            name.as_str(),
            "--rights",
            rights,
            "--json",
        ];
        self.ask(&args, |body| body.key_made()).await
    }

    pub(super) async fn remove_key(&self, id: &KeyId) -> Result<KeysRemoved, Unasked> {
        let args = ["read-key", "remove", id.as_str(), "--json"];
        self.ask(&args, |body| body.keys_removed()).await
    }

    /// Removes each key of this host's.
    async fn remove_all(&self) -> Result<(), Fault> {
        let list = self.keys().await?;
        match list.closed {
            Some(closed) => Err(Fault::StoreClosed(closed.word)),
            None => self.remove_own(&list).await,
        }
    }

    /// Removes each key of `ids`, which the factory listed. A fault of one stops none
    /// behind it, and the first is given at the end. An id that is not there is removed:
    /// of one that the answer does not name the list is asked once more.
    pub(super) async fn take_out(&self, ids: &[(Reader, &KeyId)]) -> Result<(), Fault> {
        let (mut first, mut unsaid) = (None, Vec::new());
        for (reader, id) in ids {
            match self.remove_key(id).await {
                Ok(gone) if gone.removed.iter().any(|k| k.id.as_ref() == Some(*id)) => {}
                Ok(_) => unsaid.push((*reader, *id)),
                Err(why) => {
                    first.get_or_insert(Fault::from(why));
                }
            }
        }
        if !unsaid.is_empty() {
            let stands = match self.keys().await {
                Ok(list) => {
                    let has = |id: &KeyId| list.standing().any(|k| k.id.as_ref() == Some(id));
                    let left = unsaid.into_iter().find(|(_, id)| has(id));
                    left.map(|(reader, _)| Fault::KeyNotRemoved(reader))
                }
                Err(why) => Some(why.into()),
            };
            first = first.or(stands);
        }
        first.map_or(Ok(()), Err)
    }

    /// Removes each key in `list` of this host's.
    pub(super) async fn remove_own(&self, list: &KeyList) -> Result<(), Fault> {
        let own = Reader::ALL.into_iter().flat_map(|reader| {
            let name = KeyName::new(&key_name(self.mark, reader));
            let own = list.standing().filter(move |k| k.name == name);
            own.filter_map(move |k| Some((reader, k.id.as_ref()?)))
        });
        self.take_out(&own.collect::<Vec<_>>()).await
    }

    /// `tehas read confirm`, which has no answer but its exit status.
    pub(super) async fn confirm(&self) -> Result<(), Unasked> {
        self.run(&["read", "confirm"]).await.map(|_| ())
    }

    async fn ask<T>(
        &self,
        args: &[&str],
        read: impl FnOnce(Body<'_>) -> Result<T, Unread>,
    ) -> Result<T, Unasked> {
        let printed = self.run(args).await?;
        Ok(read(Body::new(&printed, MOST)?)?)
    }

    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, Unasked> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let ran = timeout(TIME, self.backend.run(self.factory, &args)).await;
        let out = ran
            .map_err(|_| Unasked::Slow)?
            .map_err(|_| Unasked::NotRun)?;
        match out.ok() {
            true => Ok(out.stdout),
            false => Err(Unasked::Ended(out.status)),
        }
    }
}
