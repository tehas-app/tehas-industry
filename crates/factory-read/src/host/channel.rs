//! The factory's commands that set its read interface up, asked over the
//! command channel. What a factory prints is bounded in bytes and in time and
//! read into this crate's types; nothing else of it is kept, and none of its
//! words is in an error.

use std::fmt;
use std::io::ErrorKind;
use std::time::Duration;

use factory_api::factory::{ApiOutcome, Backend, Factory};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};
use tokio::time::{Instant, timeout, timeout_at};

use super::{Fault, Mark};
use crate::answers::{Body, Unread};
use crate::commands::{
    CertMade, CertPin, CertShow, CertSwitched, KeyId, KeyList, KeyMade, KeyName, KeysRemoved,
    UnlistedWord,
};
use crate::record::Reader;

/// How long one command may take. The host's own way to run one ends sooner.
pub const TIME: Duration = Duration::from_secs(60);
/// More than any of these commands prints: 64 keys, or two certificates.
const MOST: usize = 64 << 10;

/// The commands of the factory that are asked here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Command {
    CertShow,
    CertMake,
    CertSwitch,
    KeyList,
    KeyMake,
    KeyRemove,
    Confirm,
}

impl Command {
    /// Its words after `tehas`.
    fn words(self) -> &'static str {
        match self {
            Command::CertShow => "read-cert show",
            Command::CertMake => "read-cert make",
            Command::CertSwitch => "read-cert switch",
            Command::KeyList => "read-key list",
            Command::KeyMake => "read-key make",
            Command::KeyRemove => "read-key remove",
            Command::Confirm => "read confirm",
        }
    }
}

/// Why a command gave no answer. A command that made a key may have printed it
/// in any place, so nothing that was printed is told.
///
/// What a status means stands here alone ([`Unasked::of`]), as the factory's contract
/// has it. The step out of each is the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unasked {
    /// The command was not run.
    NotRun,
    /// It ended with this status, which the host's own way to a machine gives too, and
    /// the machine answered nothing after it either.
    Off(i32),
    /// Another command held the lock of the read interface's folder for too long.
    /// Nothing was written, and the same command may pass later.
    Busy,
    /// A setting or the factory's home is not there.
    Unset,
    /// The factory itself says that this command failed or was refused: its machine
    /// runs. What is wrong there is for a person.
    Refused(Command),
    /// It ended with another status, or by a signal.
    Ended(Option<i32>),
    Slow,
    TooLarge,
    /// What it printed is no answer of the command.
    NotUnderstood,
}

/// Failed or refused, by the factory. The host gives it for a machine that is off too.
const FAILED: i32 = 1;
/// The release does not know the command, or a word of it.
const USAGE: i32 = 64;
/// Another command holds the lock.
const BUSY: i32 = 75;
/// A setting that is missing, or no home.
const SETTINGS: i32 = 78;
/// The host's own way to a machine failed. No command of the factory ends so.
const NO_WAY: i32 = 255;

/// What a shell, and the host's own way to a machine, make of a signal: 128 and its
/// number. A machine that stops ends its commands so.
const SIGNALS: std::ops::RangeInclusive<i32> = 129..=192;

/// Whether `status` leaves open if the factory's machine runs.
fn is_doubtful(status: Option<i32>) -> bool {
    matches!(status, Some(FAILED | NO_WAY))
}

impl Unasked {
    /// What `command` means by `status`, which is not 0. `is_up` says whether the
    /// machine answered another question after it, and counts for the statuses alone
    /// that leave this open.
    fn of(command: Command, status: Option<i32>, is_up: bool) -> Unasked {
        match status {
            Some(status @ (FAILED | NO_WAY)) if !is_up => Unasked::Off(status),
            Some(FAILED) => Unasked::Refused(command),
            Some(BUSY) => Unasked::Busy,
            Some(SETTINGS) => Unasked::Unset,
            Some(status) if SIGNALS.contains(&status) => Unasked::Ended(None),
            status => Unasked::Ended(status),
        }
    }

    /// Whether it may pass by itself, so that no person has to act on it yet.
    pub fn may_pass(self) -> bool {
        match self {
            Unasked::NotRun
            | Unasked::Off(_)
            | Unasked::Busy
            | Unasked::Slow
            | Unasked::Ended(None | Some(NO_WAY)) => true,
            Unasked::Unset
            | Unasked::Refused(_)
            | Unasked::Ended(Some(_))
            | Unasked::TooLarge
            | Unasked::NotUnderstood => false,
        }
    }

    /// Whether the factory's release does not know the command.
    pub fn is_unknown_there(self) -> bool {
        self == Unasked::Ended(Some(USAGE))
    }
}

impl fmt::Display for Unasked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unasked::NotRun => f.write_str("could not be run"),
            Unasked::Off(status) => {
                write!(f, "ended with {status}, and its machine gives no answer")
            }
            Unasked::Busy => {
                write!(f, "ended with {BUSY}, as another command was at work there")
            }
            Unasked::Unset => write!(
                f,
                "ended with {SETTINGS}, as a setting or the factory's home is not there"
            ),
            Unasked::Refused(command) => write!(
                f,
                "{} ended with {FAILED}: {}",
                command.words(),
                match command {
                    Command::CertShow => "its certificate is broken or cannot be read",
                    Command::KeyList => "its list of keys is broken or cannot be written",
                    Command::Confirm => "it refused, and what is wrong was not found from here",
                    Command::CertMake
                    | Command::CertSwitch
                    | Command::KeyMake
                    | Command::KeyRemove => "it could not do that",
                }
            ),
            Unasked::Ended(Some(USAGE)) => {
                write!(f, "ended with {USAGE}, as its release does not know it")
            }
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

/// How long the removal of all keys at one factory may take: a look at the list, asked
/// twice where the first is doubtful, the question whether the machine runs, which is
/// asked once, and the three keys that a host has there, each at the longest that the
/// host's own way gives it. It is done in seconds mostly.
///
/// Two things are not counted. The list is the factory's own and may name as many keys as
/// fit in it; and a removal whose answer does not name the key has the list asked once
/// more. A factory that takes the longest at each of these too is cut off, and that does no
/// harm: they are told as left, and named until the factory's list shows them gone.
pub const REMOVAL: Duration = Duration::from_secs(200);
/// The same for all factories of a host. An upgrade gives the whole way back 30
/// minutes, and no number of slow factories is to use them up.
pub const REMOVALS: Duration = Duration::from_secs(10 * 60);
/// How many factories are asked at once.
const AT_ONCE: usize = 8;
/// The most factories that one industry is made for.
const FACTORIES: usize = 20;

const _: () = {
    let rounds = FACTORIES.div_ceil(AT_ONCE) as u64;
    let all = rounds * REMOVAL.as_secs();
    assert!(all <= REMOVALS.as_secs(), "each factory has its turn");
};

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
        let channel = Channel::new(backend, factory, mark);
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

/// The commands of one factory, for one thing that is done there.
///
/// They belong with the other commands of `tehas`, as methods of
/// `factory_api::factory::Factory`, and go there when the read interface is no
/// longer being built: a public name there is in the frozen list of names.
/// Until then this is the one other place that runs a backend itself.
pub(super) struct Channel<'a, B> {
    pub(super) backend: &'a B,
    pub(super) factory: &'a str,
    pub(super) mark: &'a Mark,
    /// Whether its machine runs, once that was asked. It is asked once: what is done at
    /// one factory is over in minutes, and each question may take as long as a command.
    is_up: OnceCell<bool>,
}

impl<'a, B: Backend> Channel<'a, B> {
    pub(super) fn new(backend: &'a B, factory: &'a str, mark: &'a Mark) -> Channel<'a, B> {
        Channel {
            backend,
            factory,
            mark,
            is_up: OnceCell::new(),
        }
    }

    pub(super) async fn show(&self) -> Result<CertShow, Unasked> {
        let args = ["read-cert", "show", "--json"];
        self.ask(Command::CertShow, &args, |body| body.cert_show())
            .await
    }

    pub(super) async fn make_cert(&self) -> Result<CertMade, Unasked> {
        let args = ["read-cert", "make", "--json"];
        self.ask(Command::CertMake, &args, |body| body.cert_made())
            .await
    }

    pub(super) async fn switch(&self, to: &CertPin) -> Result<CertSwitched, Unasked> {
        let args = ["read-cert", "switch", "--to", to.as_str(), "--json"];
        self.ask(Command::CertSwitch, &args, |body| body.cert_switched())
            .await
    }

    pub(super) async fn keys(&self) -> Result<KeyList, Unasked> {
        let args = ["read-key", "list", "--json"];
        self.ask(Command::KeyList, &args, |body| body.key_list())
            .await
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
        self.ask(Command::KeyMake, &args, |body| body.key_made())
            .await
    }

    pub(super) async fn remove_key(&self, id: &KeyId) -> Result<KeysRemoved, Unasked> {
        let args = ["read-key", "remove", id.as_str(), "--json"];
        self.ask(Command::KeyRemove, &args, |body| body.keys_removed())
            .await
    }

    /// The keys, where the store of them is there and open. One that was lost lists no
    /// key, and its log has them still: the factory takes that for closed too, and its
    /// read server ends.
    pub(super) async fn open_store(&self) -> Result<KeyList, Fault> {
        let list = self.keys().await?;
        match (list.closed, list.unlisted) {
            (Some(closed), _) => Err(Fault::StoreClosed(closed.word)),
            (None, Some(lost)) if lost.word == UnlistedWord::ListLost => {
                Err(Fault::Unlisted(lost.word))
            }
            _ => Ok(list),
        }
    }

    /// Removes each key of this host's.
    async fn remove_all(&self) -> Result<(), Fault> {
        let list = self.open_store().await?;
        self.remove_own(&list).await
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
                    first.get_or_insert(Fault::KeyMayStay(*reader, why));
                }
            }
        }
        if !unsaid.is_empty() {
            // A store that is lost by now lists no key, and says nothing of any.
            let stands = match self.open_store().await {
                Ok(list) => {
                    let has = |id: &KeyId| list.standing().any(|k| k.id.as_ref() == Some(id));
                    let left = unsaid.into_iter().find(|(_, id)| has(id));
                    left.map(|(reader, _)| Fault::KeyNotRemoved(reader))
                }
                Err(why) => Some(why),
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
        let ran = self.run(Command::Confirm, &["read", "confirm"]).await;
        ran.map(|_| ())
    }

    async fn ask<T>(
        &self,
        command: Command,
        args: &[&str],
        read: impl FnOnce(Body<'_>) -> Result<T, Unread>,
    ) -> Result<T, Unasked> {
        let printed = match self.run(command, args).await {
            // The machine may have started between the command and the question. Both are
            // looks alone, so they are asked once more before anything is called broken.
            Err(Unasked::Refused(Command::CertShow | Command::KeyList)) => {
                self.run(command, args).await?
            }
            done => done?,
        };
        Ok(read(Body::new(&printed, MOST)?)?)
    }

    async fn run(&self, command: Command, args: &[&str]) -> Result<Vec<u8>, Unasked> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let ran = timeout(TIME, self.backend.run(self.factory, &args)).await;
        let out = ran
            .map_err(|_| Unasked::Slow)?
            .map_err(|e| match e.kind() {
                ErrorKind::TimedOut => Unasked::Slow,
                ErrorKind::FileTooLarge => Unasked::TooLarge,
                _ => Unasked::NotRun,
            })?;
        if out.ok() {
            return Ok(out.stdout);
        }
        // Asked in doubt alone, and never on the ordinary path.
        let is_up = is_doubtful(out.status) && *self.is_up.get_or_init(|| self.answers()).await;
        Err(Unasked::of(command, out.status, is_up))
    }

    /// Whether the factory's machine runs: its cheapest command answers.
    async fn answers(&self) -> bool {
        let factory = Factory::new(self.backend, self.factory);
        let api = timeout(TIME, factory.api_outcome()).await;
        matches!(api, Ok(ApiOutcome::Named(_)))
    }
}
